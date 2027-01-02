//! Composition and insertion over a range the input method names: the cases of `CanvasMarkedTextTests` of the
//! Swift editor, under their names, and what it does at the borders of blocks.

use loom_editor_blocks::*;

fn paragraph(id: &str, text: &str) -> Block {
    let runs = match text {
        "" => Vec::new(),
        text => vec![Run { text: text.into(), number: 0 }],
    };
    Block { id: BlockId(id.into()), kind: Kind::Paragraph(Paragraph { runs, ..Paragraph::default() }) }
}

fn editor(blocks: Vec<Block>, anchor: usize, head: usize) -> Editor {
    let mut editor = Editor::new(Numbers::default(), Document { blocks, direction: Direction::Auto });
    editor.execute(Command::Select { anchor, head });
    editor
}

/// A paragraph with the caret at its end; its first letter is at 1.
fn canvas(text: &str) -> Editor {
    let end = text.encode_utf16().count() + 1;
    editor(vec![paragraph("body", text)], end, end)
}

fn text(editor: &Editor) -> String {
    let words = editor.document().blocks.iter().map(|block| match &block.kind {
        Kind::Paragraph(paragraph) => paragraph.runs.iter().map(|run| run.text.as_str()).collect(),
        _ => String::from("?"),
    });
    words.collect::<Vec<String>>().join("|")
}

fn insert(editor: &mut Editor, text: &str, replacing: (usize, usize)) {
    editor.execute(Command::InsertReplacing { text: text.into(), replacing });
}

fn mark(editor: &mut Editor, text: &str, replacing: (usize, usize)) {
    let selected = (text.encode_utf16().count(), 0);
    editor.execute(Command::MarkReplacing { text: text.into(), selected, replacing });
}

#[test]
fn explicit_replacement_range_takes_priority() {
    let mut editor = canvas("teh word");
    insert(&mut editor, "the", (1, 3));
    assert_eq!(text(&editor), "the word");
    editor.execute(Command::Select { anchor: 9, head: 9 });
    mark(&mut editor, "¨", (6, 1));
    assert_eq!(text(&editor), "the w¨rd");
    let (start, length) = editor.marked().expect("composed");
    insert(&mut editor, "ö", (start, length));
    assert_eq!(text(&editor), "the wörd");
    assert_eq!(editor.marked(), None);
}

#[test]
fn undo_direct_replacement_restores_original_caret_and_selection() {
    for reversed in [false, true] {
        let mut editor = canvas("teh word");
        if reversed {
            editor.execute(Command::Select { anchor: 9, head: 5 });
        }
        insert(&mut editor, "the", (1, 3));
        assert_eq!((text(&editor), editor.selection()), ("the word".into(), (4, 4)));
        editor.execute(Command::Undo);
        let was = (9, if reversed { 5 } else { 9 });
        assert_eq!((text(&editor), editor.selection()), ("teh word".into(), was));
        editor.execute(Command::Redo);
        assert_eq!((text(&editor), editor.selection()), ("the word".into(), (4, 4)));
    }
}

#[test]
fn undo_marked_replacement_restores_caret_outside_replacement() {
    let mut editor = canvas("a word");
    mark(&mut editor, "a", (1, 1));
    editor.execute(Command::InsertText("á".into()));
    assert_eq!(text(&editor), "á word");
    editor.execute(Command::Undo);
    assert_eq!((text(&editor), editor.selection(), editor.marked()), ("a word".into(), (7, 7), None));
    assert!(!editor.can_undo());
}

#[test]
fn a_replacement_after_typing_is_a_step_of_its_own() {
    let mut editor = canvas("teh ");
    editor.execute(Command::InsertText("w".into()));
    insert(&mut editor, "the", (1, 3));
    editor.execute(Command::Undo);
    assert_eq!((text(&editor), editor.selection()), ("teh w".into(), (6, 6)));
}

#[test]
fn a_range_outside_the_composition_is_the_same_step() {
    let mut editor = canvas("one two");
    editor.execute(Command::Mark { text: "に".into(), selected: (1, 0) });
    mark(&mut editor, "ほ", (1, 3));
    assert_eq!((text(&editor), editor.marked()), ("ほ twoに".into(), Some((1, 1))));
    insert(&mut editor, "!", (3, 1));
    assert_eq!((text(&editor), editor.marked()), ("ほ !woに".into(), None));
    editor.execute(Command::Undo);
    assert_eq!((text(&editor), editor.selection()), ("one two".into(), (8, 8)));
    assert!(!editor.can_undo());
}

#[test]
fn cancelling_takes_back_what_an_explicit_range_replaced() {
    let mut editor = canvas("hello world");
    mark(&mut editor, "ni", (1, 5));
    assert_eq!(text(&editor), "ni world");
    mark(&mut editor, "", (1, 2));
    assert_eq!((text(&editor), editor.selection(), editor.marked()), ("hello world".into(), (12, 12), None));
    assert!(!editor.can_undo());
}

#[test]
fn an_empty_composition_over_a_range_deletes_it() {
    let mut editor = canvas("ab cd");
    mark(&mut editor, "", (1, 3));
    assert_eq!((text(&editor), editor.selection(), editor.marked()), ("cd".into(), (1, 1), None));
    editor.execute(Command::Undo);
    assert_eq!(text(&editor), "ab cd");
}

#[test]
fn an_empty_insert_over_nothing_ends_the_composition_and_keeps_its_text() {
    let mut editor = canvas("ab");
    editor.execute(Command::Mark { text: "˜".into(), selected: (1, 0) });
    insert(&mut editor, "", (1, 0));
    assert_eq!((text(&editor), editor.marked()), ("ab˜".into(), None));
}

#[test]
fn a_range_across_two_paragraphs_joins_them_in_one_step() {
    for composed in [false, true] {
        let mut editor = editor(vec![paragraph("p", "first"), paragraph("q", "second")], 1, 1);
        let from = editor.document().position(&BlockId("p".into()), Field::Text, 3).unwrap();
        let to = editor.document().position(&BlockId("q".into()), Field::Text, 3).unwrap();
        match composed {
            true => mark(&mut editor, "X", (from, to - from)),
            false => insert(&mut editor, "X", (from, to - from)),
        }
        assert_eq!(text(&editor), "firXond");
        editor.execute(Command::Undo);
        assert_eq!((text(&editor), editor.selection()), ("first|second".into(), (1, 1)));
        assert!(!editor.can_undo());
    }
}

#[test]
fn a_range_inside_a_surrogate_pair_takes_the_whole_letter() {
    for replacing in [(2, 1), (3, 0), (3, 1)] {
        let mut editor = canvas("a😀b");
        insert(&mut editor, "x", replacing);
        assert_eq!(text(&editor), "axb", "{replacing:?}");
    }
}

#[test]
fn a_range_past_the_end_is_held_inside_the_document() {
    let mut editor = canvas("ab");
    insert(&mut editor, "c", (usize::MAX, usize::MAX));
    assert_eq!(text(&editor), "abc");
}
