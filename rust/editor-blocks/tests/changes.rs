//! An app that keeps its blocks from the ranges and blocks of `Editor::changes` has exactly the document.

#[allow(dead_code)]
mod format;

use format::{Format, field, integer, list, optional, parse, string};
use loom_editor_blocks::*;
use std::collections::HashMap;

#[derive(Default)]
struct Copy {
    order: Vec<BlockId>,
    blocks: HashMap<BlockId, Block>,
}

impl Copy {
    fn follow(&mut self, editor: &mut Editor, at: &str) -> Changes {
        let changes = editor.changes();
        for block in &changes.changed {
            self.blocks.insert(block.id.clone(), block.clone());
        }
        for edit in &changes.edits {
            let block = self.blocks.get_mut(&edit.path[0]).expect("a block the copy has");
            apply(inner(block, &edit.path[1..]), edit);
        }
        if let Some(order) = &changes.order {
            self.order.clone_from(order);
        }
        let drawn: Vec<Block> = self.order.iter().map(|id| self.blocks[id].clone()).collect();
        assert_eq!(drawn, editor.document().blocks, "{at}");
        changes
    }
}

fn inner<'a>(block: &'a mut Block, path: &[BlockId]) -> &'a mut Block {
    let Some((id, rest)) = path.split_first() else { return block };
    match &mut block.kind {
        Kind::Quote { children, .. } | Kind::Details { children, .. } => {
            inner(children.iter_mut().find(|child| child.id == *id).expect("a child"), rest)
        }
        Kind::Table(table) => {
            let mut cells = table.rows.iter_mut().flat_map(|row| &mut row.cells);
            let cell = cells.find(|cell| cell.id == *id).expect("a cell");
            let (child, rest) = rest.split_first().expect("a block of the cell");
            inner(cell.blocks.iter_mut().find(|block| block.id == *child).expect("a child"), rest)
        }
        _ => panic!("nothing inside"),
    }
}

fn apply(block: &mut Block, edit: &Edit) {
    let runs = match (&mut block.kind, edit.field) {
        (Kind::Code { language, .. }, Field::Language) => {
            let mut units: Vec<u16> = language.as_deref().expect("a language").encode_utf16().collect();
            let added: String = edit.runs.iter().map(|run| run.text.as_str()).collect();
            units.splice(edit.from..edit.to, added.encode_utf16());
            *language = Some(String::from_utf16(&units).expect("whole pairs"));
            return;
        }
        (Kind::Paragraph(paragraph), Field::Text) => &mut paragraph.runs,
        (Kind::Code { runs, .. } | Kind::PullQuote { runs, .. }, Field::Text) => runs,
        (Kind::PullQuote { author, .. }, Field::Author) => author,
        (Kind::Details { title, .. }, Field::Title) => title,
        (Kind::Media(media), Field::Text) => &mut media.caption,
        (Kind::Group(group), Field::Text) => &mut group.caption,
        _ => panic!("no such text"),
    };
    let letters = |runs: &[Run]| -> Vec<(u16, u32)> {
        runs.iter().flat_map(|run| run.text.encode_utf16().map(|unit| (unit, run.number))).collect()
    };
    let mut held = letters(runs);
    held.splice(edit.from..edit.to, letters(&edit.runs));
    *runs = held
        .chunk_by(|a, b| a.1 == b.1)
        .map(|run| {
            let units: Vec<u16> = run.iter().map(|letter| letter.0).collect();
            Run { text: String::from_utf16(&units).expect("whole pairs").into(), number: run[0].1 }
        })
        .collect();
}

fn runs(text: &str) -> Vec<Run> {
    match text {
        "" => Vec::new(),
        text => vec![Run { text: text.into(), number: 0 }],
    }
}

fn block(id: &str, kind: Kind) -> Block {
    Block { id: BlockId(id.into()), kind }
}

fn paragraph(id: &str, text: &str) -> Block {
    block(id, Kind::Paragraph(Paragraph { runs: runs(text), ..Paragraph::default() }))
}

fn table(text: &str) -> Block {
    let cell = |id: &str| Cell {
        id: BlockId(id.into()),
        blocks: vec![paragraph(&format!("{id}p"), text)],
        background: None,
        alignment: Alignment::Center,
        vertical_alignment: VerticalAlignment::Top,
        header: false,
        column_span: 1,
        row_span: 1,
    };
    let row = |id: &str, a, b| Row { id: BlockId(id.into()), height: None, cells: vec![cell(a), cell(b)] };
    let rows = vec![row("r", "a", "b"), row("s", "c", "d")];
    block("table", Kind::Table(Table { column_widths: vec![120., 120.], rows, compact: false, bordered: true }))
}

fn editor(blocks: Vec<Block>, caret: usize) -> (Editor, Copy) {
    let mut editor = Editor::new(Numbers::default(), Document { blocks, direction: Direction::Auto });
    editor.execute(Command::Select { anchor: caret, head: caret });
    let mut copy = Copy::default();
    copy.follow(&mut editor, "opened");
    (editor, copy)
}

fn only_edit(changes: &Changes) -> (Vec<&str>, usize, usize, String) {
    assert!(changes.changed.is_empty() && changes.order.is_none(), "{changes:?}");
    let [edit] = changes.edits.as_slice() else { panic!("one edit: {changes:?}") };
    let text = edit.runs.iter().map(|run| run.text.as_str()).collect();
    (edit.path.iter().map(|id| id.0.as_str()).collect(), edit.from, edit.to, text)
}

#[test]
fn a_letter_typed_into_a_long_paragraph_is_answered_as_that_letter() {
    let long = "word ".repeat(4000);
    let (mut editor, mut copy) = editor(vec![paragraph("p", &long), paragraph("q", "tail")], 10001);
    for at in 0..3 {
        editor.execute(Command::InsertText("x".into()));
        let changes = copy.follow(&mut editor, "typed");
        assert_eq!(only_edit(&changes), (vec!["p"], 10000 + at, 10000 + at, "x".into()));
    }
    editor.execute(Command::DeleteBackward);
    assert_eq!(only_edit(&copy.follow(&mut editor, "erased")), (vec!["p"], 10002, 10003, String::new()));
    editor.execute(Command::Undo);
    copy.follow(&mut editor, "undone");
    editor.execute(Command::Redo);
    copy.follow(&mut editor, "redone");
}

#[test]
fn a_letter_typed_in_a_cell_or_a_quote_names_the_path_to_it() {
    let quote = block("quote", Kind::Quote { children: vec![paragraph("in", "ab")], collapsed: false });
    let (mut editor, mut copy) = editor(vec![table("ab"), quote], 0);
    let cell = editor.document().position(&BlockId("cp".into()), Field::Text, 1).unwrap();
    editor.execute(Command::Select { anchor: cell, head: cell });
    editor.execute(Command::InsertText("x".into()));
    assert_eq!(only_edit(&copy.follow(&mut editor, "cell")), (vec!["table", "c", "cp"], 1, 1, "x".into()));
    let quoted = editor.document().position(&BlockId("in".into()), Field::Text, 2).unwrap();
    editor.execute(Command::Select { anchor: quoted, head: quoted });
    editor.execute(Command::InsertText("y".into()));
    assert_eq!(only_edit(&copy.follow(&mut editor, "quote")), (vec!["quote", "in"], 2, 2, "y".into()));
}

#[test]
fn a_range_never_splits_a_surrogate_pair() {
    let (mut editor, mut copy) = editor(vec![paragraph("p", "א😀ב")], 2);
    editor.execute(Command::Select { anchor: 2, head: 4 });
    editor.execute(Command::InsertText("😁".into()));
    assert_eq!(only_edit(&copy.follow(&mut editor, "replaced")), (vec!["p"], 1, 3, "😁".into()));
    editor.execute(Command::InsertText("😁".into()));
    assert_eq!(only_edit(&copy.follow(&mut editor, "doubled")), (vec!["p"], 3, 3, "😁".into()));
    editor.execute(Command::DeleteBackward);
    assert_eq!(only_edit(&copy.follow(&mut editor, "erased")), (vec!["p"], 3, 5, String::new()));
}

#[test]
fn nothing_is_answered_when_nothing_changed() {
    let (mut editor, mut copy) = editor(vec![paragraph("p", "ab")], 1);
    editor.execute(Command::Select { anchor: 2, head: 2 });
    let changes = copy.follow(&mut editor, "moved");
    assert!(changes.order.is_none() && changes.changed.is_empty() && changes.edits.is_empty());
}

struct Dice(u64);

impl Dice {
    fn below(&mut self, below: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (self.0 >> 33) as usize % below.max(1)
    }

    fn yes(&mut self) -> bool {
        self.below(2) == 0
    }

    fn text(&mut self) -> String {
        ["z", " ", "😀", "👨\u{200d}👩", "שלום", "مرحبا", "に", "a\nb", "e\u{301}"][self.below(9)].into()
    }

    fn command(&mut self, editor: &mut Editor, number: u32) -> Command {
        let size = editor.document().size();
        let anchor = self.below(size + 1);
        let head = if self.below(3) == 0 { self.below(size + 1) } else { anchor };
        let mut ids: Vec<BlockId> = editor.document().blocks.iter().map(|block| block.id.clone()).collect();
        ids.extend(editor.document().regions().iter().map(|region| region.id.clone()));
        let id = ids[self.below(ids.len())].clone();
        let movement = [Movement::Left, Movement::Right, Movement::WordLeft, Movement::DocumentEnd][self.below(4)];
        match self.below(48) {
            0..=5 => Command::Select { anchor, head },
            6..=11 => Command::InsertText(self.text()),
            12 => Command::InsertNewline,
            13 => Command::Return { leaving_block: self.yes() },
            14 | 15 => Command::DeleteBackward,
            16 => Command::DeleteForward,
            17 => Command::Restyle(
                editor.selection_targets().into_iter().map(|target| Target { number, ..target }).collect(),
            ),
            18 => Command::TypeAs(number),
            19 => Command::SetList([None, Some(Marker::Bullet), Some(Marker::Checklist)][self.below(3)]),
            20 => Command::SetParagraphStyle([Style::Body, Style::Heading2][self.below(2)]),
            21 => Command::Quote,
            22 => Command::PullQuote,
            23 => Command::CodeBlock,
            24 => Command::SetCodeLanguage(["", "rs", "swift"][self.below(3)].into()),
            25 => Command::InsertMedia { kind: MediaKind::Image, media_id: "m".into() },
            26 => Command::InsertGroup { kind: GroupKind::Collage, media_ids: vec!["n".into(), "o".into()] },
            27 => Command::RemoveMedia(id),
            28 => Command::InsertButtonRow(number),
            29 => Command::InsertInlineButton(number),
            30 | 31 => Command::Mark { text: self.text(), selected: (self.below(3), 0) },
            32 => Command::Unmark,
            33 => Command::CancelMarked,
            34 => Command::InsertTable { rows: 2, columns: 2 },
            35 => Command::InsertRow { above: self.yes() },
            36 => Command::InsertColumn { left: self.yes() },
            37 => Command::DeleteRows,
            38 => Command::ToggleCollapsed(id),
            39 => Command::ToggleChecklist(id),
            40 => Command::Move { movement, extending: self.yes() },
            41 => Command::Cut(ClipMedia::Allowed),
            42 => match editor.copy(ClipMedia::Allowed) {
                Some(clip) => Command::Paste { blocks: clip.blocks, present_media: Vec::new() },
                None => Command::Indent,
            },
            43 => Command::Redo,
            _ => Command::Undo,
        }
    }
}

fn every_text(media_too: bool) -> Vec<Block> {
    let quoted = vec![paragraph("in", "quoted שלום"), paragraph("also", "")];
    let mut blocks = vec![
        paragraph("p", "one two 😀 مرحبا"),
        table("c😀"),
        block("quote", Kind::Quote { children: quoted, collapsed: false }),
        block("code", Kind::Code { language: Some("rs".into()), runs: runs("fn main") }),
        block("pull", Kind::PullQuote { runs: runs("said"), author: runs("who") }),
        block("open", Kind::Details { title: runs("title"), children: vec![paragraph("d", "shown")], expanded: true }),
        paragraph("q", "three"),
    ];
    if media_too {
        let media = Media {
            kind: MediaKind::Image,
            media_id: "m".into(),
            display_width: None,
            height: None,
            caption: runs("cap"),
            spoiler: false,
        };
        blocks.insert(1, block("media", Kind::Media(media)));
    }
    blocks
}

#[test]
fn a_copy_kept_from_the_changes_is_the_document_after_any_steps() {
    let mut edits = 0;
    for round in 0..600 {
        let mut dice = Dice(round + 11);
        let (mut editor, mut copy) = editor(every_text(dice.yes()), 1);
        let mut number = 1;
        let mut done = String::new();
        for step in 0..80 {
            if dice.below(12) == 0 {
                let size = editor.document().size();
                let at = dice.below(size + 1);
                editor.execute(Command::Select { anchor: at, head: at });
                for _ in 0..4 {
                    editor.execute(Command::InsertText(dice.text()));
                    edits += copy.follow(&mut editor, &format!("round {round}, step {step}: typed")).edits.len();
                }
            }
            let command = dice.command(&mut editor, number);
            number += 1;
            done = format!("{command:?}");
            editor.execute(command);
            if dice.below(4) != 0 {
                edits += copy.follow(&mut editor, &format!("round {round}, step {step}: {done}")).edits.len();
            }
        }
        copy.follow(&mut editor, &format!("round {round}, end: {done}"));
    }
    assert!(edits > 1000, "{edits} edits");
}

/// The recorded commands that need nothing from the app; another step opens the document it recorded.
fn recorded_command(given: &loom_compiler::Value) -> Option<Command> {
    let text = || string(field(given, "text")).to_string();
    let movement = |movement| Command::Move { movement, extending: false };
    Some(match string(field(given, "do")) {
        "select" => Command::Select { anchor: integer(field(given, "anchor")), head: integer(field(given, "head")) },
        "insertText" => Command::InsertText(text()),
        "insertNewline" => Command::InsertNewline,
        "return" => Command::Return { leaving_block: false },
        "deleteBackward" => Command::DeleteBackward,
        "deleteForward" => Command::DeleteForward,
        "mark" => {
            let selected = list(field(given, "selected"));
            Command::Mark { text: text(), selected: (integer(&selected[0]), integer(&selected[1])) }
        }
        "unmark" => Command::Unmark,
        "undo" => Command::Undo,
        "redo" => Command::Redo,
        "quote" => Command::Quote,
        "pullQuote" => Command::PullQuote,
        "codeBlock" => Command::CodeBlock,
        "indent" => Command::Indent,
        "outdent" => Command::Outdent,
        "insertTab" => Command::Tab { backwards: false },
        "insertTableRowBelow" => Command::InsertRow { above: false },
        "insertTableColumnRight" => Command::InsertColumn { left: false },
        "deleteTableRow" => Command::DeleteRows,
        "deleteTableColumn" => Command::DeleteColumns,
        "selectAll" => Command::SelectAll,
        "moveLeft" => movement(Movement::Left),
        "moveRight" => movement(Movement::Right),
        "cut" => Command::Cut(ClipMedia::Allowed),
        _ => return None,
    })
}

#[test]
fn a_copy_kept_from_the_changes_is_the_document_through_the_recorded_steps() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/recorded");
    let (mut followed, mut ran) = (0, 0);
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|extension| extension != "jsonl") {
            continue;
        }
        let mut format = Format::default();
        let mut recorded = HashMap::new();
        let mut editors: HashMap<String, (Editor, Copy, Editor, Copy)> = HashMap::new();
        for (line, text) in std::fs::read_to_string(&path).unwrap().lines().enumerate() {
            let at = format!("{}, line {}", path.display(), line + 1);
            let step = parse(text);
            let doc = string(field(&step, "doc")).to_string();
            for value in list(field(&step, "changed")) {
                let id = string(field(field(value, "value"), "id"));
                recorded.insert((doc.clone(), id.to_string()), value.clone());
            }
            let values = list(field(&step, "order"))
                .iter()
                .map(|id| recorded[&(doc.clone(), string(id).to_string())].clone())
                .collect();
            let blocks = format.read_blocks(&loom_compiler::Value::list(values));
            let document = Document { blocks, direction: Direction::Auto };
            let (running, copy, opened, shown) = editors.entry(doc).or_insert_with(|| {
                let new = || Editor::new(Numbers::default(), document.clone());
                (new(), Copy::default(), new(), Copy::default())
            });
            opened.execute(Command::Open(document.clone()));
            shown.follow(opened, &at);
            let given = field(&step, "command");
            match recorded_command(given) {
                Some(command) => {
                    running.execute(command);
                    ran += 1;
                }
                None if optional(&step, "marked").is_none() => {
                    running.execute(Command::Open(document));
                }
                None => {}
            }
            copy.follow(running, &at);
            followed += 1;
        }
    }
    assert!(followed > 3000 && ran > 2000, "{followed} followed, {ran} ran");
}

#[test]
fn ranges_in_texts_longer_than_a_block_of_bytes_keep_whole_letters() {
    let long = "a😀ש".repeat(100);
    for at in [1, 63, 64, 65, 127, 128, 200, 399] {
        let (mut editor, mut copy) = editor(vec![paragraph("p", &long)], at);
        for command in [Command::InsertText("😁".into()), Command::DeleteBackward, Command::DeleteForward] {
            editor.execute(command);
            copy.follow(&mut editor, &format!("at {at}"));
        }
    }
}
