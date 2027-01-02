//! The rules of the layout that are easy to lose, the odd ones of the Swift editor too, and how much a step
//! lays out again.

mod layout_fake;

use std::time::Instant;

use layout_fake::{Fake, document, metrics, number};
use loom_editor_blocks::{
    BlockId, Document,
    layout::{Content, Layout, Metrics},
};
use loom_runtime::controls::Point;

const RECORDED: &str = include_str!("layout.txt");

struct Page {
    metrics: Metrics,
    fake: Fake,
    document: Document,
    layout: Layout,
}

fn line(tag: &str) -> &'static str {
    RECORDED.lines().find_map(|line| line.strip_prefix(tag)?.strip_prefix(' ')).expect("a header")
}

/// A page 432 wide, so that blocks are 400 wide, of the blocks written as `layout.txt` writes them.
fn page(blocks: &str) -> Page {
    let numbers = |tag| line(tag).split(' ').map(number).collect();
    let mut fake = Fake { chars: numbers("chars"), lines: numbers("lines"), ..Fake::default() };
    let metrics = metrics(line("metrics"), line("root"), line("nested"));
    let document = document(blocks, &mut fake);
    let mut layout = Layout::default();
    layout.update(&document, &[], &metrics, 432., false, &mut fake);
    Page { metrics, fake, document, layout }
}

impl Page {
    fn update(&mut self, changed: &[&str], width: f64) {
        let changed: Vec<BlockId> = changed.iter().map(|id| BlockId((*id).into())).collect();
        self.layout.update(&self.document, &changed, &self.metrics, width, false, &mut self.fake);
    }

    fn frames(&self) -> Vec<(f64, f64, f64)> {
        let mut all = Vec::new();
        self.layout.visit(&mut |block| all.push((block.frame.x, block.frame.y, block.frame.height)));
        all
    }

    fn closest(&mut self, x: f64, y: f64) -> usize {
        self.layout.closest_position(&self.document, Point { x, y }, &mut self.fake)
    }
}

#[test]
fn a_paragraph_keeps_its_gaps_inside_its_frame_and_other_blocks_add_the_gap_above() {
    let page = page("3 p 6 -1 0 1 0 c -1 1 p 6 -1 0 1 0");
    let expected = [(16., 0., 43.5), (16., 43.5, 51.6), (16., 95.1, 43.5)];
    for (frame, (x, y, height)) in page.frames().into_iter().zip(expected) {
        assert!(frame.0 == x && (frame.1 - y).abs() < 1e-9 && (frame.2 - height).abs() < 1e-9, "{frame:?}");
    }
}

#[test]
fn a_point_left_of_a_table_goes_to_the_last_cell_of_its_row() {
    let mut page = page("1 t 0 1 2 100 100 1 0 2 0 0 1 p 6 -1 0 1 0 0 0 1 p 6 -1 0 1 0");
    let second = page.document.regions()[1].start;
    assert_eq!(page.closest(0., 10.), second);
}

#[test]
fn a_cell_has_the_gaps_of_the_page_and_takes_the_border_off_its_column_again() {
    let page = page("1 t 0 1 1 100 1 0 1 0 0 1 p 6 -1 0 0 0");
    let tables = page.layout.tables();
    assert_eq!(tables[0].1.columns().widths(), [398.]);
    let Content::Table(table) = &tables[0].0.node.content else { panic!("a table") };
    assert_eq!(table.cells[0][0][0].frame.width, 398. - 1. - 12.);
    assert_eq!(page.layout.height(), 1. + (8. + 19.5 + 8. + 12. + 1.) + 20.);
}

#[test]
fn a_folded_quote_answers_its_own_start_for_every_point() {
    let mut page = page("2 p 6 -1 0 3 0 q 1 1 p 6 -1 0 900 0");
    let Some((start, _)) = page.document.node_starts().nth(1) else { panic!("a quote") };
    assert_eq!(page.closest(20., 60.), start);
    assert_eq!(page.closest(300., 1000.), start);
    assert_eq!(page.frames()[1].2, 8. + 3. * 19.5 + 8.);
}

#[test]
fn only_the_second_and_later_numbers_can_move_their_text() {
    let page = page("2 p 6 1 2 1 0 p 6 1 2 1 0");
    let mut indents = Vec::new();
    page.layout.visit(&mut |block| {
        if let Content::Paragraph { extra_indent, .. } = block.node.content {
            indents.push(extra_indent);
        }
    });
    assert_eq!(page.layout.ordinals(), [1, 2]);
    assert_eq!(indents, [0., 7.]);
}

#[test]
fn a_list_in_a_quote_is_not_numbered() {
    let page = page("1 q 0 2 p 6 1 0 1 0 p 6 1 0 1 0");
    assert_eq!(page.layout.ordinals(), [0]);
}

#[test]
fn a_wide_table_keeps_its_scroll_when_its_block_is_laid_out_again() {
    let mut page = page("1 q 0 1 t 0 1 5 1 1 1 1 1 1 0 1 0 0 1 p 6 -1 0 1 0");
    let id = page.layout.tables()[0].0.node.id.clone();
    assert!(page.layout.wheel(&id, -50., 0.));
    page.update(&["b1"], 432.);
    assert_eq!(page.layout.tables()[0].1.columns().scroll_x(), 50.);
}

#[test]
fn a_change_in_one_paragraph_measures_that_paragraph_only() {
    let blocks: String = (0..500).map(|_| " p 6 -1 0 30 0").collect();
    let mut page = page(&format!("500{blocks}"));
    assert_eq!(page.fake.calls.len(), 500);

    page.fake.calls.clear();
    page.update(&["b250"], 432.);
    assert_eq!(page.fake.calls, ["b250"]);

    page.fake.calls.clear();
    page.update(&[], 432.);
    assert!(page.fake.calls.is_empty());

    page.update(&[], 500.);
    assert_eq!(page.fake.calls.len(), 500);
}

#[test]
fn a_media_height_is_taken_only_past_half_a_point() {
    let mut page = page("1 m 3 0 100");
    let id = BlockId("b1".into());
    assert!(page.layout.set_media_height(&id, 200.));
    assert!(!page.layout.set_media_height(&id, 200.5));
    page.update(&[], 432.);
    assert_eq!(page.layout.height(), 8. + 200. + 4. + 15.25 + 8.);
}

#[test]
fn time_of_500_blocks() {
    let kinds = [
        " p 6 -1 0 80 0",
        " q 0 1 p 6 -1 0 40 0",
        " c 5 120",
        " t 0 1 2 80 80 1 0 2 0 0 1 p 6 -1 0 9 0 0 0 1 p 6 -1 0 9 0",
    ];
    let blocks: String = (0..500).map(|index| kinds[index % kinds.len()]).collect();
    let mut page = page(&format!("500{blocks}"));
    let started = Instant::now();
    page.update(&[], 500.);
    let whole = started.elapsed();
    let started = Instant::now();
    page.update(&["b1"], 500.);
    println!("500 blocks: all again {whole:?}, one changed {:?}", started.elapsed());
}
