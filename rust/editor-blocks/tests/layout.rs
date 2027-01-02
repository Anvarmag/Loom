//! Where the blocks are, compared with the Swift box classes. `layout.txt` holds documents and what the Swift
//! editor answered for them with the text engine of `layout_fake`.

mod layout_fake;

use layout_fake::{Fake, document, metrics, number};
use loom_editor_blocks::{
    Block, BlockId, Document, Kind, TableSelection,
    layout::{Content, Layout, Metrics, Placed},
};
use loom_runtime::{controls::Point, model::Frame};

const RECORDED: &str = include_str!("layout.txt");

struct Setup {
    metrics: Metrics,
    fake: Fake,
}

fn lines_of(tag: &str) -> impl Iterator<Item = &'static str> {
    RECORDED.lines().filter_map(move |line| {
        let rest = line.strip_prefix(tag)?;
        (rest.is_empty() || rest.starts_with(' ')).then(|| rest.trim_start())
    })
}

fn setup() -> Setup {
    let first = |tag| lines_of(tag).next().expect(tag);
    let numbers = |tag| first(tag).split(' ').map(number).collect();
    let fake = Fake { chars: numbers("chars"), lines: numbers("lines"), ..Fake::default() };
    Setup { metrics: metrics(first("metrics"), first("root"), first("nested")), fake }
}

#[derive(Default)]
struct Answers(Vec<f64>);

impl Answers {
    fn add<const N: usize>(&mut self, values: [f64; N]) {
        self.0.extend(values);
    }

    fn whole<const N: usize>(&mut self, values: [usize; N]) {
        self.0.extend(values.map(|value| value as f64));
    }

    fn missing(&mut self, count: usize) {
        self.0.extend(std::iter::repeat_n(-1., count));
    }

    fn frame(&mut self, frame: Frame) {
        self.add([frame.x, frame.y, frame.width, frame.height]);
    }

    fn check(&self, recorded: &str, what: &str, doc: usize) {
        let expected: Vec<f64> = recorded.split_ascii_whitespace().map(number).collect();
        for (index, (ours, theirs)) in self.0.iter().zip(&expected).enumerate() {
            assert!((ours - theirs).abs() <= 1e-9, "document {doc}, {what}, value {index}: {ours} for {theirs}");
        }
        assert_eq!(self.0.len(), expected.len(), "document {doc}, {what}");
    }
}

fn region(answers: &mut Answers, block: &Block, field: usize, at: Placed<'_>, corner: Point) {
    let mut found = Vec::new();
    let document = Document { blocks: vec![block.clone()], ..Document::default() };
    for region in document.regions() {
        found.push((at.start + region.start - 1, region.length));
    }
    let (start, length) = found[field];
    answers.whole([start, length]);
    answers.add([at.frame.x + corner.x, at.frame.y + corner.y]);
}

fn geometry(answers: &mut Answers, document: &Document, placed: Placed<'_>) {
    let at = |x: f64, y: f64| Point { x, y };
    let block = document.block(&placed.node.id).expect("a block of the document");
    answers.frame(placed.frame);
    answers.whole([placed.start, placed.node.size]);
    match &placed.node.content {
        Content::Buttons { pills, menu } => {
            answers.whole([pills.len()]);
            pills.iter().for_each(|pill| answers.frame(*pill));
            answers.frame(menu.unwrap_or(Frame { x: 0., y: 0., width: 0., height: 0. }));
        }
        Content::Table(table) => {
            table.columns().widths().iter().for_each(|width| answers.add([*width]));
            table.rows.iter().for_each(|height| answers.add([*height]));
            answers.add([table.columns().scroll_x()]);
            answers.whole([usize::from(table.columns().overflows())]);
        }
        Content::Quote { content_height, .. } => answers.add([*content_height]),
        Content::Folded { preview_height, .. } => answers.add([*preview_height]),
        Content::Paragraph { text_y, .. } => region(answers, block, 0, placed, at(0., *text_y)),
        Content::Code { language, text, .. } => {
            region(answers, block, 0, placed, *language);
            region(answers, block, 1, placed, *text);
        }
        Content::PullQuote { text, author, quote_height, pill_width, .. } => {
            region(answers, block, 0, placed, *text);
            if let Some(author) = author {
                region(answers, block, 1, placed, *author);
            }
            answers.add([*quote_height, *pill_width]);
        }
        Content::Media { area, caption, .. } => {
            answers.add([placed.frame.x + area.x, placed.frame.y + area.y, area.width, area.height]);
            region(answers, block, 0, placed, *caption);
        }
        Content::Hidden => {}
    }
}

fn points(answers: &mut Answers, layout: &Layout, document: &Document, setup: &mut Setup, recorded: &str) {
    let mut words = recorded.split_ascii_whitespace().map(number);
    let tables = layout.tables();
    for _ in 0..5 {
        let point = Point { x: words.next().expect("x"), y: words.next().expect("y") };
        words.by_ref().take(9 + 2 * tables.len()).for_each(drop);
        answers.add([point.x, point.y]);
        answers.whole([layout.closest_position(document, point, &mut setup.fake)]);
        let visible = layout.visible(point.y, point.y + 90.);
        answers.whole([visible.start, visible.end]);
        match layout.button_at(point) {
            Some((row, button)) => answers.whole([row, button]),
            None => answers.missing(2),
        }
        match layout.menu_button_at(point) {
            Some(row) => answers.whole([row]),
            None => answers.missing(1),
        }
        match layout.table_handle_at(point, &setup.metrics) {
            Some((block, column, index)) => answers.whole([block, usize::from(column), index]),
            None => answers.missing(3),
        }
        for (placed, table) in &tables {
            let row = table.row_at(point.y - placed.frame.y);
            let column = table.columns().column_at(point.x - placed.frame.x).expect("a column");
            answers.whole([row, column]);
        }
    }
}

fn positions(answers: &mut Answers, layout: &Layout, document: &Document, recorded: &str) {
    for position in recorded.split_ascii_whitespace().step_by(6).map(|word| number(word) as usize) {
        answers.whole([position]);
        let (index, local) = layout.box_at(document, position).expect("a block");
        answers.whole([index, local]);
        match document.locate(position) {
            Some((region, offset)) => answers.whole([region.start, offset]),
            None => answers.missing(2),
        }
        let mut media =
            document.node_starts().enumerate().filter(|(_, (_, block))| matches!(block.kind, Kind::Media(_)));
        match media.find(|(_, (start, _))| *start == position) {
            Some((index, _)) => answers.whole([index]),
            None => answers.missing(1),
        }
    }
}

fn selections(answers: &mut Answers, layout: &Layout, document: &Document, recorded: &str) {
    let mut words = recorded.split_ascii_whitespace().map(|word| number(word) as usize);
    for block in &document.blocks {
        let Kind::Table(table) = &block.kind else { continue };
        let [index, columns, first, last] = std::array::from_fn(|_| words.next().expect("a selection"));
        let selection = TableSelection { table: block.id.clone(), columns: columns == 1, first, last };
        let cells = layout.selected_cells(&selection);
        words.by_ref().take(4 * cells.len()).for_each(drop);
        answers.whole([index, columns, first, last]);
        cells.into_iter().for_each(|cell| answers.frame(cell));
        assert!(!table.rows.is_empty());
    }
}

#[test]
fn the_blocks_are_where_the_swift_boxes_put_them() {
    let mut setup = setup();
    let documents: Vec<&str> = lines_of("B").collect();
    assert!(documents.len() >= 300);
    let heads = lines_of("D").zip(lines_of("R")).zip(lines_of("A")).zip(lines_of("P"));
    let tails = lines_of("O").zip(lines_of("S"));
    for (doc, ((words, (((head, reveals), answered), pointed)), (positioned, selected))) in
        documents.into_iter().zip(heads).zip(tails).enumerate()
    {
        setup.fake.buttons.clear();
        let document = document(words, &mut setup.fake);
        let (width, menu) = head.split_once(' ').expect("a width and a flag");
        let mut layout = Layout::default();
        layout.update(&document, &[], &setup.metrics, number(width), menu == "1", &mut setup.fake);

        let all: Vec<BlockId> = layout.tables().iter().map(|(placed, _)| placed.node.id.clone()).collect();
        let reveals: Vec<usize> = reveals.split_ascii_whitespace().map(|word| number(word) as usize).collect();
        for &[table, column] in reveals.as_chunks::<2>().0 {
            assert!(layout.reveal(&all[table], column), "document {doc}: a table did not scroll");
        }

        let mut answers = Answers::default();
        answers.add([layout.height()]);
        answers.whole([layout.ordinals().len()]);
        layout.ordinals().iter().for_each(|ordinal| answers.whole([*ordinal as usize]));
        layout.visit(&mut |placed| geometry(&mut answers, &document, placed));
        answers.check(answered, "geometry", doc);

        let mut answers = Answers::default();
        points(&mut answers, &layout, &document, &mut setup, pointed);
        answers.check(pointed, "points", doc);

        let mut answers = Answers::default();
        positions(&mut answers, &layout, &document, positioned);
        answers.check(positioned, "positions", doc);

        let mut answers = Answers::default();
        selections(&mut answers, &layout, &document, selected);
        answers.check(selected, "selected cells", doc);
    }
}
