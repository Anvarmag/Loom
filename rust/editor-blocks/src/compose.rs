//! Text being composed by an input method. The whole composition is one step of undo, and the letters in it
//! take the number the caret had when it began.

use crate::editor::Before;
use crate::runs::units;
use crate::{Block, Editor};

pub(crate) struct Composition {
    pub from: usize,
    pub to: usize,
    pub number: u32,
    before: (Vec<Block>, usize, usize),
    opened_step: bool,
}

impl Composition {
    pub(crate) fn before(&self) -> &[Block] {
        &self.before.0
    }
}

impl Editor {
    /// The range of the composed text.
    pub fn marked(&self) -> Option<(usize, usize)> {
        self.marked.as_ref().map(|marked| (marked.from, marked.to - marked.from))
    }

    /// The composed text takes the place of `replacing`, else of the last composed text or of the selection;
    /// `selected` is the selection inside it.
    pub(crate) fn mark(&mut self, text: &str, selected: (usize, usize), replacing: Option<(usize, usize)>) {
        if text.is_empty() && (self.marked.is_some() || replacing.is_none()) {
            return self.cancel_composition();
        }
        let old = self.marked.take();
        let current = || old.as_ref().map_or((self.from(), self.to()), |marked| (marked.from, marked.to));
        let (from, to) = replacing.map_or_else(current, |range| self.replaced_range(range));
        let number = match &old {
            Some(marked) => marked.number,
            None => self
                .document
                .text(from)
                .map_or(self.numbers.empty.paragraph, |(region, local)| self.typing(&region, local)),
        };
        let before = match &old {
            Some(marked) => marked.before.clone(),
            None => (self.document.blocks.clone(), self.anchor, self.head),
        };
        (self.anchor, self.head) = (from, to);
        let previous_step = old.as_ref().is_some_and(|marked| marked.opened_step);
        let step = old.is_none().then(|| Before::new(before.0.clone(), before.1, before.2));
        let continues = old.is_some();
        self.marked = old;
        match &mut self.marked {
            Some(marked) => marked.number = number,
            None => self.composing_as = Some(number),
        }
        let changes = !text.is_empty() || from < to;
        let opened_step = changes && self.commit_composing(text, step, continues) || previous_step;
        self.composing_as = None;
        let length = loom_strings::utf16_count(text).min(self.head);
        if length == 0 {
            self.marked = None;
            return;
        }
        let start = self.head - length;
        self.marked = Some(Composition { from: start, to: self.head, number, before, opened_step });
        let inside = selected.0.min(length);
        self.anchor = start + inside;
        self.head = self.anchor + selected.1.min(length - inside);
    }

    /// Puts back the document from before the composition.
    pub(crate) fn cancel_composition(&mut self) {
        let Some(marked) = self.marked.take() else { return };
        let (blocks, anchor, head) = marked.before;
        *self.document.blocks_mut() = blocks;
        let size = self.document.size();
        (self.anchor, self.head) = (anchor.min(size), head.min(size));
        if marked.opened_step {
            self.pending = None;
        }
        self.run = None;
    }

    /// The text of the input method ends the composition.
    pub(crate) fn insert_composed(&mut self, text: &str) {
        let Some((from, to)) = self.marked.as_ref().map(|marked| (marked.from, marked.to)) else {
            return self.insert_text(text);
        };
        self.replace_composed(text, from, to);
    }

    /// As `insert_composed`, over the range the input method names.
    pub(crate) fn insert_over(&mut self, text: &str, replacing: (usize, usize)) {
        let (from, to) = self.replaced_range(replacing);
        if text.is_empty() && from == to {
            self.marked = None;
            return;
        }
        self.replace_composed(text, from, to);
    }

    fn replace_composed(&mut self, text: &str, from: usize, to: usize) {
        let continues = self.marked.is_some();
        let mut step = None;
        if !continues && (self.anchor, self.head) != (from, to) {
            self.run = None;
            step = Some(Before::new(self.document.blocks.clone(), self.anchor, self.head));
        }
        (self.anchor, self.head) = (from, to);
        self.commit_composing(text, step, continues);
        self.marked = None;
    }

    /// The range inside the document, widened to whole surrogate pairs.
    fn replaced_range(&self, (start, length): (usize, usize)) -> (usize, usize) {
        let size = self.document.size();
        let from = start.min(size);
        let to = from + length.min(size - from);
        let splits = |position: usize| {
            self.document.locate(position).is_some_and(|(region, local)| {
                let block = self.document.block(region.id);
                let runs = block.and_then(|block| block.runs(region.field));
                let low = runs.and_then(|runs| units(runs).get(local).copied());
                low.is_some_and(|unit| (0xDC00..0xE000).contains(&unit))
            })
        };
        (from - usize::from(splits(from)), to + usize::from(splits(to)))
    }

    fn commit_composing(&mut self, text: &str, step: Option<Before>, continues: bool) -> bool {
        let started = step.is_some();
        self.original = step;
        self.continues_composition = continues;
        self.commit(text);
        let opened = started && self.original.is_none();
        self.original = None;
        self.continues_composition = false;
        opened
    }
}
