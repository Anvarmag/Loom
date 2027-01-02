//! The documents of `tests/layout.txt` and the text engine the Swift layout was recorded with: every text is
//! only a length, and every character of a kind of text is as wide as any other.

use std::str::SplitAsciiWhitespace;

use loom_editor_blocks::{
    Alignment, Block, BlockId, ButtonAlignment, Cell, Document, Group, GroupKind, Kind, List, Marker, Media, MediaKind,
    Paragraph, ParagraphFormat, Row, Run, Style, Table, VerticalAlignment,
    button_row::{ButtonRow, Fit, Style as ButtonStyle},
    layout::{Measure, Metrics, Part, Text},
    length,
};
use loom_runtime::controls::Point;

const AUTHOR: usize = 12;
const BOLD_EXTRA: f64 = 0.75;

#[derive(Clone, Default)]
pub struct Fake {
    pub chars: Vec<f64>,
    pub lines: Vec<f64>,
    /// Label length, action and link flag of every button, by its number.
    pub buttons: Vec<(usize, usize, bool)>,
    pub calls: Vec<String>,
}

impl Fake {
    fn shape(&self, text: Text<'_>) -> (usize, usize, f64, f64) {
        let (kind, count, indent, extra) = match text.part {
            Part::Paragraph { paragraph, extra_indent, bold, .. } => (
                paragraph.style as usize,
                length(&paragraph.runs),
                paragraph.format.head_indent + extra_indent,
                if bold { BOLD_EXTRA } else { 0. },
            ),
            Part::CodeLanguage(name) => (10, name.encode_utf16().count(), 0., 0.),
            Part::Code(runs) => (9, length(runs), 0., 0.),
            Part::Preview(runs) => (11, length(runs), 0., 0.),
            Part::PullQuote(runs) => (8, length(runs), 0., 0.),
            Part::Author(runs) => (AUTHOR, length(runs), 0., 0.),
            Part::Caption(runs) => (7, length(runs), 0., 0.),
        };
        (kind, count, indent, self.chars[kind] + extra)
    }

    fn per_line(&self, text: Text<'_>, width: f64) -> (usize, usize, usize) {
        let (kind, count, indent, char_width) = self.shape(text);
        (kind, count, (((width - indent) / char_width).floor() as i64).max(1) as usize)
    }
}

impl Measure for Fake {
    fn height(&mut self, text: Text<'_>, width: f64) -> f64 {
        self.calls.push(text.id.0.clone());
        let (kind, count, per_line) = self.per_line(text, width);
        count.div_ceil(per_line) as f64 * self.lines[kind]
    }

    fn line_height(&mut self, text: Text<'_>) -> f64 {
        self.lines[self.shape(text).0]
    }

    fn widest_line(&mut self, text: Text<'_>, width: f64) -> f64 {
        let (kind, count, per_line) = self.per_line(text, width);
        count.min(per_line) as f64 * self.chars[kind]
    }

    fn closest_offset(&mut self, text: Text<'_>, width: f64, point: Point) -> usize {
        let (kind, count, per_line) = self.per_line(text, width);
        if count == 0 {
            return 0;
        }
        let lines = count.div_ceil(per_line) as i64;
        let line = ((point.y / self.lines[kind]).floor() as i64).min(lines - 1).max(0) as usize;
        let column = ((point.x / self.chars[kind]).round() as i64).min(per_line as i64).max(0) as usize;
        count.min(line * per_line + column)
    }

    fn author_hint_width(&mut self) -> f64 {
        "Add author".len() as f64 * self.chars[AUTHOR]
    }

    fn marker_indent(&mut self, ordinal: u32, level: u32, style: Style) -> f64 {
        let digits = ordinal.to_string().len();
        let label = match level % 3 {
            0 => digits,
            1 => {
                std::iter::successors(Some(ordinal), |n| Some(n.saturating_sub(1) / 26)).take_while(|n| *n > 0).count()
            }
            _ => {
                let roman = |digit: u32| [0, 1, 2, 3, 2, 1, 2, 3, 4, 2][digit as usize];
                (ordinal / 1000 + roman(ordinal % 1000 / 100) + roman(ordinal % 100 / 10) + roman(ordinal % 10))
                    as usize
            }
        } + 1;
        label.saturating_sub(2) as f64 * self.chars[style as usize]
    }

    fn button_style(&mut self, number: u32) -> ButtonStyle {
        let (_, action, is_link) = self.buttons[number as usize];
        ButtonStyle { is_link, badge_reserve: [28., 0., 28., 28., 30., 28., 30., 0.][action] }
    }

    fn button(&mut self, number: u32, width: f64, padding: f64) -> Fit<()> {
        let wanted = self.buttons[number as usize].0 as f64 * 7.25 + 2. * padding;
        Fit { attachment: (), width: wanted.min(width), truncated: wanted > width }
    }

    fn mosaic_bottom(&mut self, media_ids: &[String], width: f64) -> Option<f64> {
        (0..media_ids.len()).map(|tile| (tile / 2) as f64 * width / 4. + width / 4.).reduce(f64::max)
    }
}

pub fn number(word: &str) -> f64 {
    word.parse().expect("a number")
}

pub fn metrics(named: &str, root: &str, nested: &str) -> Metrics {
    let value = |name: &str| {
        let found = named.split(' ').filter_map(|pair| pair.split_once('=')).find(|(key, _)| *key == name);
        number(found.expect(name).1)
    };
    let matrix = |line: &str| {
        let mut values = line.split(' ').map(number);
        std::array::from_fn(|_| std::array::from_fn(|_| values.next().expect("49 gaps")))
    };
    Metrics {
        spacing: matrix(root),
        nested_spacing: matrix(nested),
        page_margin: value("pageMargin"),
        vertical_inset: 8.,
        max_media_height: value("maxMediaHeight"),
        media_placeholder: value("mediaPlaceholder"),
        group_placeholder: value("groupPlaceholder"),
        media_inset: value("mediaInset"),
        caption_gap: value("captionGap"),
        buttons: ButtonRow {
            height: value("buttonHeight"),
            spacing: value("buttonSpacing"),
            limit: value("buttonLimit") as usize,
            padding: value("buttonPadding"),
            minimum_padding: value("buttonMinimumPadding"),
        },
        button_menu_side: value("buttonMenuSide"),
        quote_leading: value("quoteLeading"),
        quote_trailing: value("quoteTrailing"),
        quote_lines: value("quoteLines"),
        expand_glyph_size: 16.,
        expand_glyph_gap: 6.,
        code_leading: value("codeLeading"),
        code_trailing: value("codeTrailing"),
        code_language: value("codeLanguage"),
        pull_quote_side: value("pullQuoteSide"),
        pull_quote_edge: value("pullQuoteEdge"),
        pull_quote_author: value("pullQuoteAuthor"),
        cell_padding: 6.,
        table_bottom: 20.,
    }
}

struct Reader<'a, 'b> {
    words: SplitAsciiWhitespace<'a>,
    ids: usize,
    fake: &'b mut Fake,
}

pub fn runs(count: usize) -> Vec<Run> {
    if count == 0 { vec![] } else { vec![Run { text: "x".repeat(count), number: 0 }] }
}

impl Reader<'_, '_> {
    fn next(&mut self) -> i64 {
        self.words.next().expect("a word").parse().expect("a whole number")
    }

    fn count(&mut self) -> usize {
        self.next() as usize
    }

    fn id(&mut self) -> BlockId {
        self.ids += 1;
        BlockId(format!("b{}", self.ids))
    }

    fn blocks(&mut self, count: usize) -> Vec<Block> {
        (0..count).map(|_| self.block()).collect()
    }

    fn block(&mut self) -> Block {
        let tag = self.words.next().expect("a block");
        let id = self.id();
        let kind = match tag {
            "p" => {
                let styles = [
                    Style::Heading1,
                    Style::Heading2,
                    Style::Heading3,
                    Style::Heading4,
                    Style::Heading5,
                    Style::Heading6,
                    Style::Body,
                    Style::Caption,
                    Style::PullQuote,
                ];
                let style = styles[self.count()];
                let marker = self.next();
                let level = self.next() as u32;
                let list = usize::try_from(marker).ok().map(|marker| List {
                    marker: [Marker::Bullet, Marker::Ordered, Marker::Checklist][marker],
                    level,
                    checked: None,
                });
                let runs = runs(self.count());
                let alignment = alignment(self.count());
                let format = ParagraphFormat { alignment, ..ParagraphFormat::default() };
                Kind::Paragraph(Paragraph { style, format, list, runs })
            }
            "c" => {
                let language = usize::try_from(self.next()).ok().map(|length| "y".repeat(length));
                Kind::Code { language, runs: runs(self.count()) }
            }
            "u" => Kind::PullQuote { runs: runs(self.count()), author: runs(self.count()) },
            "q" => {
                let collapsed = self.count() == 1;
                let count = self.count();
                Kind::Quote { children: self.blocks(count), collapsed }
            }
            "t" => Kind::Table(self.table()),
            "b" => {
                let alignment =
                    [ButtonAlignment::Justify, ButtonAlignment::Left, ButtonAlignment::Center, ButtonAlignment::Right]
                        [self.count()];
                let count = self.count();
                let buttons = (0..count)
                    .map(|_| {
                        let button = (self.count(), self.count(), self.count() == 1);
                        self.fake.buttons.push(button);
                        self.fake.buttons.len() as u32 - 1
                    })
                    .collect();
                Kind::Buttons { buttons, alignment }
            }
            "m" => {
                let kinds = [MediaKind::File, MediaKind::Audio, MediaKind::Map, MediaKind::Image, MediaKind::Video];
                let kind = kinds[self.count()];
                let caption = runs(self.count());
                let height = self.next();
                let height = (height >= 0).then_some(height as f64);
                let media_id = "m".into();
                Kind::Media(Media { kind, media_id, display_width: None, height, caption, spoiler: false })
            }
            "g" => {
                let kind = [GroupKind::Collage, GroupKind::Slideshow][self.count()];
                let media_ids = vec!["m".to_string(); self.count()];
                let caption = runs(self.count());
                self.next();
                Kind::Group(Group { kind, media_ids, caption, spoilers: Vec::new() })
            }
            other => panic!("no block {other}"),
        };
        Block { id, kind }
    }

    fn table(&mut self) -> Table {
        let compact = self.count() == 1;
        let bordered = self.count() == 1;
        let columns = self.count();
        let column_widths = (0..columns).map(|_| self.next() as f64).collect();
        let rows = (0..self.count())
            .map(|row| {
                let id = self.id();
                let minimum = self.next();
                let cells = (0..self.count())
                    .map(|_| {
                        let id = self.id();
                        let alignment = alignment(self.count());
                        let vertical = [VerticalAlignment::Top, VerticalAlignment::Middle, VerticalAlignment::Bottom]
                            [self.count()];
                        let count = self.count();
                        Cell {
                            id,
                            blocks: self.blocks(count),
                            background: None,
                            alignment,
                            vertical_alignment: vertical,
                            header: row == 0,
                            column_span: 1,
                            row_span: 1,
                        }
                    })
                    .collect();
                Row { id, height: (minimum > 0).then_some(minimum as f64), cells }
            })
            .collect();
        Table { column_widths, rows, compact, bordered }
    }
}

fn alignment(index: usize) -> Alignment {
    [Alignment::Natural, Alignment::Left, Alignment::Center, Alignment::Right, Alignment::Justified][index]
}

pub fn document(line: &str, fake: &mut Fake) -> Document {
    let mut reader = Reader { words: line.split_ascii_whitespace(), ids: 0, fake };
    let count = reader.count();
    Document { blocks: reader.blocks(count), ..Document::default() }
}
