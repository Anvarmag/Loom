//! The inside of each kind of block, as its box class of the Swift editor sizes it. A paragraph's height here is
//! its text's: the stack adds its insets.

use std::collections::HashMap;

use loom_runtime::{controls::Point, model::Frame};

use super::{Content, Measure, Metrics, Node, Part, Text};
use crate::{
    Block, BlockId, BlockPlacement, ButtonAlignment, Group, GroupKind, Kind, Media, MediaKind, Paragraph, Run,
    positions::length,
};

pub(super) struct Builder<'a, M> {
    pub metrics: &'a Metrics,
    pub measure: &'a mut M,
    pub menu: bool,
    pub media_heights: &'a HashMap<BlockId, f64>,
    /// The same top-level block as it was laid out before, for the scroll of its tables.
    pub before: Option<&'a Node>,
}

pub(super) fn paragraph_part(
    paragraph: &Paragraph,
    extra_indent: f64,
    cell: Option<(crate::Alignment, bool)>,
) -> Part<'_> {
    let cell_alignment = cell.map(|(alignment, _)| alignment);
    let bold = cell.is_some_and(|(_, bold)| bold);
    Part::Paragraph { paragraph, extra_indent, cell_alignment, bold }
}

/// The text a folded quote shows: every text of its blocks, on one line.
fn preview(blocks: &[Block], into: &mut Vec<Run>) {
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            space(into);
        }
        match &block.kind {
            Kind::Paragraph(paragraph) => line(&paragraph.runs, into),
            Kind::Code { runs, .. } | Kind::PullQuote { runs, .. } => line(runs, into),
            Kind::Quote { children, .. } => preview(children, into),
            Kind::Details { title, children, .. } => {
                line(title, into);
                if !children.is_empty() {
                    space(into);
                    preview(children, into);
                }
            }
            Kind::Table(table) => {
                for (index, cell) in table.rows.iter().flat_map(|row| &row.cells).enumerate() {
                    if index > 0 {
                        space(into);
                    }
                    preview(&cell.blocks, into);
                }
            }
            Kind::Buttons { .. } | Kind::Media(_) | Kind::Group(_) => {}
        }
    }
}

fn space(into: &mut Vec<Run>) {
    into.push(Run { text: " ".into(), number: 0 });
}

fn line(runs: &[Run], into: &mut Vec<Run>) {
    into.extend(runs.iter().map(|run| Run { text: run.text.replace('\n', " "), number: run.number }));
}

impl<M: Measure> Builder<'_, M> {
    /// The height of a text, and of one line of its font when it is empty.
    fn extent(&mut self, id: &BlockId, part: Part<'_>, width: f64, length: usize) -> f64 {
        let text = Text { id, part };
        let height = self.measure.height(text, width);
        if length == 0 { height.max(self.measure.line_height(text)) } else { height }
    }

    /// The blocks of the document, of a quote or of a cell, from a corner, with the height they take.
    pub(super) fn stack(
        &mut self,
        blocks: &[Block],
        base: usize,
        origin: Point,
        width: f64,
        cell: Option<(crate::Alignment, bool)>,
    ) -> (Vec<Node>, f64) {
        let mut nodes: Vec<Node> = blocks
            .iter()
            .map(|block| match (&block.kind, cell) {
                (Kind::Paragraph(paragraph), Some(_)) => self.paragraph(block, paragraph, width, 0., cell),
                _ => self.block(block, width, 0),
            })
            .collect();
        let heights: Vec<f64> = nodes.iter().map(|node| node.frame.height).collect();
        let metrics = self.metrics;
        let spacing = if cell.is_some() { &metrics.spacing } else { &metrics.nested_spacing };
        let placed = BlockPlacement::stack(blocks, base, origin, width, spacing, heights.into_iter());
        let mut bottom = origin.y;
        for (node, place) in nodes.iter_mut().zip(placed.into_iter().flatten()) {
            node.start = place.start;
            if let Content::Paragraph { text_y, .. } = &mut node.content {
                *text_y = place.content_y - place.frame.y;
            }
            node.frame = place.frame;
            bottom = place.frame.y + place.frame.height;
        }
        (nodes, bottom - origin.y)
    }

    fn paragraph(
        &mut self,
        block: &Block,
        paragraph: &Paragraph,
        width: f64,
        extra_indent: f64,
        cell: Option<(crate::Alignment, bool)>,
    ) -> Node {
        let part = paragraph_part(paragraph, extra_indent, cell);
        let height = self.extent(&block.id, part, width.max(1.), length(&paragraph.runs));
        node(block, width, height, Content::Paragraph { text_y: 0., extra_indent, cell })
    }

    pub(super) fn block(&mut self, block: &Block, width: f64, ordinal: u32) -> Node {
        let width = width.max(1.);
        let metrics = self.metrics;
        let inset = metrics.vertical_inset;
        let (height, content) = match &block.kind {
            Kind::Paragraph(paragraph) => {
                let indent = match paragraph.list {
                    Some(list) if ordinal > 1 => self.measure.marker_indent(ordinal, list.level, paragraph.style),
                    _ => 0.,
                };
                return self.paragraph(block, paragraph, width, indent, None);
            }
            Kind::Code { language, runs } => {
                let inner = (width - metrics.code_leading - metrics.code_trailing).max(1.);
                let named = language.as_deref().unwrap_or_default();
                let text = Text { id: &block.id, part: Part::CodeLanguage(named) };
                let mut first = self.measure.height(text, inner);
                if named.is_empty() {
                    first = first.max(self.measure.line_height(text).ceil());
                }
                let extent = first + metrics.code_language;
                let code = self.extent(&block.id, Part::Code(runs), inner, length(runs));
                let language = Point { x: metrics.code_leading, y: inset };
                let text = Point { x: language.x, y: language.y + extent };
                (extent + code + inset * 2., Content::Code { language, text, width: inner })
            }
            Kind::PullQuote { runs, author } => return self.pull_quote(block, runs, author, width),
            Kind::Quote { children, collapsed: true } => {
                let trailing = metrics.quote_trailing + metrics.expand_glyph_size + metrics.expand_glyph_gap;
                let inner = (width - metrics.quote_leading - trailing).max(1.);
                let mut joined = Vec::new();
                preview(children, &mut joined);
                let text = Text { id: &block.id, part: Part::Preview(&joined) };
                let most = self.measure.line_height(text) * metrics.quote_lines;
                let preview_height = self.measure.height(text, inner).min(most);
                let content = Content::Folded { preview: joined, preview_height, width: inner };
                (inset + preview_height + inset, content)
            }
            Kind::Quote { children, .. } => {
                let inner = (width - metrics.quote_leading - metrics.quote_trailing).max(1.);
                let origin = Point { x: metrics.quote_leading, y: inset };
                let (children, content_height) = self.stack(children, 0, origin, inner, None);
                (inset + content_height + inset, Content::Quote { content_height, children })
            }
            Kind::Table(table) => {
                let (height, table) = self.table(block, table, width);
                (height, Content::Table(Box::new(table)))
            }
            Kind::Buttons { buttons, alignment } => self.buttons(buttons, *alignment, width),
            Kind::Media(media) => return self.media(block, media, width),
            Kind::Group(group) => return self.group(block, group, width),
            Kind::Details { .. } => (0., Content::Hidden),
        };
        node(block, width, height, content)
    }

    fn pull_quote(&mut self, block: &Block, runs: &[Run], author: &[Run], width: f64) -> Node {
        let metrics = self.metrics;
        let side = metrics.pull_quote_side;
        let inner = (width - side - side).max(1.);
        let id = &block.id;
        let quote = self.extent(id, Part::PullQuote(runs), inner, length(runs));
        let quote_height = metrics.pull_quote_edge + quote + metrics.pull_quote_edge;
        let origin = Point { x: side, y: metrics.pull_quote_edge };
        let (mut height, mut below, mut pill_width) = (quote_height, None, 0.);
        if length(runs) > 0 || length(author) > 0 {
            let line = self.extent(id, Part::Author(author), inner, length(author));
            height += metrics.pull_quote_author + line;
            below = Some(Point { x: origin.x, y: origin.y + quote + metrics.pull_quote_author });
            let named = if length(author) > 0 {
                self.measure.widest_line(Text { id, part: Part::Author(author) }, inner)
            } else {
                self.measure.author_hint_width()
            };
            pill_width = self.measure.widest_line(Text { id, part: Part::PullQuote(runs) }, inner).max(named);
        }
        let content = Content::PullQuote { text: origin, author: below, quote_height, pill_width, width: inner };
        node(block, width, height, content)
    }

    fn buttons(&mut self, numbers: &[u32], alignment: ButtonAlignment, width: f64) -> (f64, Content) {
        let metrics = self.metrics;
        let row = metrics.buttons;
        let side = metrics.button_menu_side;
        let reserve = if self.menu { side + row.spacing } else { 0. };
        let measure = std::cell::RefCell::new(&mut *self.measure);
        let packed = row.pack(
            numbers.len(),
            alignment,
            (width - reserve).max(0.),
            false,
            |index| measure.borrow_mut().button_style(numbers[index]),
            |index, available, padding| measure.borrow_mut().button(numbers[index], available, padding),
        );
        let menu = self.menu.then(|| {
            let last = packed.frames.last().map_or(0., |frame| frame.y);
            Frame { x: (width - side).max(0.), y: last + (row.height - side) / 2., width: side, height: side }
        });
        (packed.total_height.max(row.height), Content::Buttons { pills: packed.frames, menu })
    }

    fn captioned(&mut self, block: &Block, caption: &[Run], width: f64, mut area: Frame) -> Node {
        let metrics = self.metrics;
        let text = Text { id: &block.id, part: Part::Caption(caption) };
        let line = self.measure.height(text, width).max(self.measure.line_height(text));
        area.y = metrics.media_inset;
        let above = metrics.media_inset + area.height + metrics.caption_gap;
        let height = above + line + metrics.media_inset;
        node(block, width, height, Content::Media { area, caption: Point { x: 0., y: above }, width })
    }

    fn media(&mut self, block: &Block, media: &Media, width: f64) -> Node {
        let metrics = self.metrics;
        let shown = self.media_heights.get(&block.id).copied().or(media.height);
        let height = shown.unwrap_or(metrics.media_placeholder).min(metrics.max_media_height);
        let bleeds = matches!(media.kind, MediaKind::Image | MediaKind::Video);
        let margin = if bleeds { metrics.page_margin } else { 0. };
        let area = Frame { x: -margin, y: 0., width: width + margin * 2., height };
        self.captioned(block, &media.caption, width, area)
    }

    fn group(&mut self, block: &Block, group: &Group, width: f64) -> Node {
        let metrics = self.metrics;
        let margin = metrics.page_margin;
        let shown = match group.kind {
            GroupKind::Collage if group.media_ids.is_empty() => None,
            GroupKind::Collage => self.measure.mosaic_bottom(&group.media_ids, (width + margin * 2.).max(1.)),
            GroupKind::Slideshow => self.media_heights.get(&block.id).copied(),
        };
        let height = shown.unwrap_or(metrics.group_placeholder).min(metrics.max_media_height);
        let area = Frame { x: -margin, y: 0., width: width + margin * 2., height };
        self.captioned(block, &group.caption, width, area)
    }
}

fn node(block: &Block, width: f64, height: f64, content: Content) -> Node {
    let frame = Frame { x: 0., y: 0., width, height };
    Node { id: block.id.clone(), start: 0, size: block.node_size(), frame, content }
}
