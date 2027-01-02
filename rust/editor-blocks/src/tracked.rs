//! The document of an editor, which marks the top-level blocks that a step takes to change.

use std::collections::HashSet;
use std::ops::{Deref, Range};

use crate::tree::{Stack, Step};
use crate::{Block, BlockId, Document, Kind};

const MARKS: usize = 16;

#[derive(Default)]
pub(crate) struct Touched {
    pub ids: HashSet<BlockId>,
    pub all: bool,
}

impl Touched {
    fn mark(&mut self, id: &BlockId) {
        if self.all || self.ids.contains(id) {
            return;
        }
        if self.ids.len() == MARKS {
            self.all = true;
            self.ids.clear();
        } else {
            self.ids.insert(id.clone());
        }
    }
}

pub(crate) struct Tracked {
    document: Document,
    pub touched: Touched,
}

impl Deref for Tracked {
    type Target = Document;

    fn deref(&self) -> &Document {
        &self.document
    }
}

impl Tracked {
    pub(crate) fn new(document: Document) -> Self {
        Self { document, touched: Touched::default() }
    }

    fn top(&mut self, stack: &[Step]) -> &mut Vec<Block> {
        if let Some(step) = stack.first() {
            let (Step::Quote(index) | Step::Cell(index, ..)) = *step;
            self.touched.mark(&self.document.blocks[index].id);
        }
        &mut self.document.blocks
    }

    pub(crate) fn block_mut(&mut self, stack: &[Step], index: usize) -> &mut Block {
        if stack.is_empty() {
            self.touched.mark(&self.document.blocks[index].id);
        }
        &mut inside(self.top(stack), stack)[index]
    }

    pub(crate) fn splice(
        &mut self,
        stack: &[Step],
        range: Range<usize>,
        with: impl IntoIterator<Item = Block>,
    ) -> Vec<Block> {
        let with: Vec<Block> = with.into_iter().collect();
        if stack.is_empty() {
            with.iter().for_each(|block| self.touched.mark(&block.id));
        }
        inside(self.top(stack), stack).splice(range, with).collect()
    }

    pub(crate) fn insert(&mut self, stack: &Stack, index: usize, block: Block) {
        self.splice(stack, index..index, [block]);
    }

    pub(crate) fn remove(&mut self, stack: &Stack, index: usize) {
        self.splice(stack, index..index + 1, []);
    }

    pub(crate) fn push(&mut self, block: Block) {
        let end = self.document.blocks.len();
        self.splice(&[], end..end, [block]);
    }

    pub(crate) fn retain(&mut self, keep: impl FnMut(&Block) -> bool) {
        self.document.blocks.retain(keep);
    }

    /// Every block, for a change that may reach any of them.
    pub(crate) fn blocks_mut(&mut self) -> &mut Vec<Block> {
        self.touched.all = true;
        self.touched.ids.clear();
        &mut self.document.blocks
    }

    pub(crate) fn replace(&mut self, document: Document) {
        self.blocks_mut();
        self.document = document;
    }
}

fn inside<'a>(mut blocks: &'a mut Vec<Block>, stack: &[Step]) -> &'a mut Vec<Block> {
    for step in stack {
        blocks = match *step {
            Step::Quote(index) => match &mut blocks[index].kind {
                Kind::Quote { children, .. } => children,
                _ => unreachable!("a quote"),
            },
            Step::Cell(index, row, column) => match &mut blocks[index].kind {
                Kind::Table(table) => &mut table.rows[row].cells[column].blocks,
                _ => unreachable!("a table"),
            },
        };
    }
    blocks
}
