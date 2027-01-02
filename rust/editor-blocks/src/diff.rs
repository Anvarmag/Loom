//! The ranges of text by which two states of a block differ, when its structure is the same.

use crate::positions::length;
use crate::runs::{join, slice};
use crate::{Block, BlockId, Cell, Field, Kind, Run};

/// One replaced range of one text. Applied in the order given: the units `from..to` of the text give way to
/// `runs`, and runs with the same number that then meet are one run.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    /// The top-level block, then each block or cell inside it, down to the block that holds the text.
    pub path: Vec<BlockId>,
    pub field: Field,
    /// In UTF-16 units of the old text, never inside a surrogate pair.
    pub from: usize,
    pub to: usize,
    pub runs: Vec<Run>,
}

/// `None` when more than texts differ. `code` is the number of the letters of a code language.
pub(crate) fn edits_between(old: &Block, new: &Block, code: u32) -> Option<Vec<Edit>> {
    let mut diff = Diff { code, path: Vec::new(), edits: Vec::new() };
    diff.block(old, new).then_some(diff.edits)
}

struct Diff {
    code: u32,
    path: Vec<BlockId>,
    edits: Vec<Edit>,
}

impl Diff {
    fn block(&mut self, old: &Block, new: &Block) -> bool {
        if old.id != new.id {
            return false;
        }
        self.path.push(new.id.clone());
        let same = self.kind(&old.kind, &new.kind);
        self.path.pop();
        same
    }

    fn blocks(&mut self, old: &[Block], new: &[Block]) -> bool {
        old.len() == new.len() && old.iter().zip(new).all(|(old, new)| self.block(old, new))
    }

    fn cell(&mut self, old: &Cell, new: &Cell) -> bool {
        let same = old.id == new.id
            && old.background == new.background
            && old.alignment == new.alignment
            && old.vertical_alignment == new.vertical_alignment
            && old.header == new.header
            && old.column_span == new.column_span
            && old.row_span == new.row_span;
        if !same {
            return false;
        }
        self.path.push(new.id.clone());
        let same = self.blocks(&old.blocks, &new.blocks);
        self.path.pop();
        same
    }

    fn kind(&mut self, old: &Kind, new: &Kind) -> bool {
        match (old, new) {
            (Kind::Paragraph(old), Kind::Paragraph(new)) => {
                old.style == new.style
                    && old.format == new.format
                    && old.list == new.list
                    && self.text(Field::Text, &old.runs, &new.runs)
            }
            (Kind::Code { language: was, runs: old }, Kind::Code { language: is, runs: new }) => {
                self.language(was.as_deref(), is.as_deref()) && self.text(Field::Text, old, new)
            }
            (Kind::PullQuote { runs: old, author: was }, Kind::PullQuote { runs: new, author: is }) => {
                self.text(Field::Text, old, new) && self.text(Field::Author, was, is)
            }
            (Kind::Quote { children: old, collapsed: was }, Kind::Quote { children: new, collapsed: is }) => {
                was == is && self.blocks(old, new)
            }
            (
                Kind::Details { title: was, children: old, expanded: closed },
                Kind::Details { title: is, children: new, expanded: open },
            ) => closed == open && self.text(Field::Title, was, is) && self.blocks(old, new),
            (Kind::Table(old), Kind::Table(new)) => {
                old.column_widths == new.column_widths
                    && old.compact == new.compact
                    && old.bordered == new.bordered
                    && old.rows.len() == new.rows.len()
                    && old.rows.iter().zip(&new.rows).all(|(old, new)| {
                        old.id == new.id
                            && old.height == new.height
                            && old.cells.len() == new.cells.len()
                            && old.cells.iter().zip(&new.cells).all(|(old, new)| self.cell(old, new))
                    })
            }
            (Kind::Media(old), Kind::Media(new)) => {
                old.kind == new.kind
                    && old.media_id == new.media_id
                    && old.display_width == new.display_width
                    && old.height == new.height
                    && old.spoiler == new.spoiler
                    && self.text(Field::Text, &old.caption, &new.caption)
            }
            (Kind::Group(old), Kind::Group(new)) => {
                old.kind == new.kind
                    && old.media_ids == new.media_ids
                    && old.spoilers == new.spoilers
                    && self.text(Field::Text, &old.caption, &new.caption)
            }
            (old, new) => old == new,
        }
    }

    fn language(&mut self, old: Option<&str>, new: Option<&str>) -> bool {
        match (old, new) {
            (Some(old), Some(new)) => {
                let runs = |text: &str| join([Run { text: text.into(), number: self.code }]);
                let (old, new) = (runs(old), runs(new));
                self.text(Field::Language, &old, &new)
            }
            _ => old == new,
        }
    }

    /// `false` for runs that a join would not give back.
    fn text(&mut self, field: Field, old: &[Run], new: &[Run]) -> bool {
        if old == new {
            return true;
        }
        if !joined(old) || !joined(new) {
            return false;
        }
        let (was, is) = (length(old), length(new));
        let prefix = common(old.iter(), new.iter(), shared_start);
        let suffix = common(old.iter().rev(), new.iter().rev(), shared_end).min(was.min(is) - prefix);
        let runs = slice(new, prefix, is - suffix);
        self.edits.push(Edit { path: self.path.clone(), field, from: prefix, to: was - suffix, runs });
        true
    }
}

fn joined(runs: &[Run]) -> bool {
    runs.iter().all(|run| !run.text.is_empty()) && runs.windows(2).all(|pair| pair[0].number != pair[1].number)
}

/// The UTF-16 units of the letters, with their numbers, that two joined texts share from one end.
fn common<'a>(
    old: impl Iterator<Item = &'a Run>,
    new: impl Iterator<Item = &'a Run>,
    shared: fn(&str, &str) -> usize,
) -> usize {
    let mut units = 0;
    for (old, new) in old.zip(new) {
        if old == new {
            units += loom_strings::utf16_count(&old.text);
            continue;
        }
        if old.number == new.number {
            units += shared(&old.text, &new.text);
        }
        break;
    }
    units
}

fn shared_start(old: &str, new: &str) -> usize {
    let (old_chunks, new_chunks) = (old.as_bytes().chunks_exact(64), new.as_bytes().chunks_exact(64));
    let whole = old_chunks.zip(new_chunks).take_while(|(a, b)| a == b).count() * 64;
    let rest = old.bytes().skip(whole).zip(new.bytes().skip(whole));
    let mut bytes = whole + rest.take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(bytes) {
        bytes -= 1;
    }
    loom_strings::utf16_count(&old[..bytes])
}

fn shared_end(old: &str, new: &str) -> usize {
    let (old_chunks, new_chunks) = (old.as_bytes().rchunks_exact(64), new.as_bytes().rchunks_exact(64));
    let whole = old_chunks.zip(new_chunks).take_while(|(a, b)| a == b).count() * 64;
    let rest = old.bytes().rev().skip(whole).zip(new.bytes().rev().skip(whole));
    let bytes = whole + rest.take_while(|(a, b)| a == b).count();
    let mut start = old.len() - bytes;
    while !old.is_char_boundary(start) {
        start += 1;
    }
    loom_strings::utf16_count(&old[start..])
}
