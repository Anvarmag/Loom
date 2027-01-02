//! A table: column widths from `Table::layout_columns`, rows as tall as their tallest cell, and cells found by
//! their index, as `TableBlockBox` has them. Spans of cells are not laid out.

use loom_runtime::{controls::Point, model::Frame};

use super::{Content, Measure, Node, TableNode, blocks::Builder};
use crate::{Block, BlockId, Table, TableColumns, VerticalAlignment};

fn columns_of(node: &Node, id: &BlockId) -> Option<f64> {
    match &node.content {
        Content::Table(table) if node.id == *id => Some(table.columns.scroll_x()),
        Content::Quote { children, .. } => children.iter().find_map(|child| columns_of(child, id)),
        _ => None,
    }
}

impl<M: Measure> Builder<'_, M> {
    pub(super) fn table(&mut self, block: &Block, table: &Table, width: f64) -> (f64, TableNode) {
        let metrics = self.metrics;
        let padding = if table.compact { metrics.cell_padding / 2. } else { metrics.cell_padding };
        let border = if table.bordered { 1. } else { 0. };
        let scroll = self.before.and_then(|node| columns_of(node, &block.id)).unwrap_or(0.);
        let columns = table.layout_columns(width, scroll);
        let inner: Vec<f64> = columns.widths().iter().map(|column| (column - border - padding * 2.).max(1.)).collect();
        let mut cells = Vec::with_capacity(table.rows.len());
        let mut rows = Vec::with_capacity(table.rows.len());
        let mut total = border;
        let mut base = 2;
        for (index, row) in table.rows.iter().enumerate() {
            let mut laid = Vec::with_capacity(row.cells.len());
            for (cell, &content_width) in row.cells.iter().zip(&inner) {
                let style = Some((cell.alignment, index == 0));
                let origin = Point { x: 0., y: 0. };
                let (nodes, height) = self.stack(&cell.blocks, base, origin, content_width, style);
                base += cell.blocks.iter().map(Block::node_size).sum::<usize>() + 2;
                laid.push((nodes, height));
            }
            base += 2;
            let tallest = laid.iter().fold(0., |most: f64, (_, height)| most.max(*height));
            let row_height = (tallest + padding * 2.).max(row.height.unwrap_or(0.));
            let top = total;
            let placed = laid.into_iter().zip(&row.cells).enumerate().map(|(column, ((mut nodes, height), cell))| {
                let free = (row_height - padding * 2. - height).max(0.);
                let factor = match cell.vertical_alignment {
                    VerticalAlignment::Top => 0.,
                    VerticalAlignment::Middle => 0.5,
                    VerticalAlignment::Bottom => 1.,
                };
                for node in &mut nodes {
                    node.frame.x += columns.left(column) + padding;
                    node.frame.y += top + padding + free * factor;
                }
                nodes
            });
            cells.push(placed.collect());
            rows.push(row_height);
            total += row_height + border;
        }
        (total + metrics.table_bottom, TableNode { columns, rows, border, cells })
    }
}

impl TableNode {
    /// A cell from the corner of the table, as if not scrolled.
    pub fn cell(&self, row: usize, column: usize) -> Option<Frame> {
        let height = *self.rows.get(row)?;
        let width = *self.columns.widths().get(column)?;
        let y = self.rows[..row].iter().fold(self.border, |y, above| y + above + self.border);
        Some(Frame { x: self.columns.left(column), y, width, height })
    }

    /// The row at a height from the top of the table, the nearest one outside.
    pub fn row_at(&self, y: f64) -> usize {
        let mut top = self.border;
        for (index, height) in self.rows.iter().enumerate() {
            let bottom = top + height;
            if y < bottom + self.border / 2. {
                return index;
            }
            top = bottom + self.border;
        }
        self.rows.len().saturating_sub(1)
    }

    pub fn columns(&self) -> &TableColumns {
        &self.columns
    }
}
