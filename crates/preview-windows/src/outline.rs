//! The rows of the outline: the model's hierarchy flattened under the
//! folders the user expanded.
//!
//! Expansion belongs to node IDs, never to row numbers, so hiding items or
//! sorting keeps every folder as it was (#95). Siblings sort with folders
//! first, as in Explorer; equal keys keep the archive's record order.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};

use arcforge_core::archive::{ArchivePreviewModel, EntryKind, PreviewNode, PreviewNodeId};

use crate::columns::Column;
use crate::text::Formats;

/// The column the siblings are ordered by, and the direction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sort {
    pub column: Column,
    pub ascending: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self {
            column: Column::Name,
            ascending: true,
        }
    }
}

impl Sort {
    /// The order after a click on `column`'s header: the same column
    /// reverses, another starts ascending.
    pub fn clicked(self, column: Column) -> Self {
        if self.column == column {
            Self {
                column,
                ascending: !self.ascending,
            }
        } else {
            Self {
                column,
                ascending: true,
            }
        }
    }
}

/// One visible row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Row {
    /// The node's index in the model.
    pub node: usize,
    /// How many folders up to the root; roots are 0.
    pub depth: usize,
    /// A folder with visible children, which shows a glyph.
    pub expandable: bool,
    pub expanded: bool,
}

/// What a change did to the rows: `removed` rows after `at` went away and
/// `inserted` came in their place.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Change {
    pub at: usize,
    pub removed: usize,
    pub inserted: usize,
}

impl Change {
    pub fn is_empty(self) -> bool {
        self.removed == 0 && self.inserted == 0
    }

    /// Where the row at `row` is after the change. A row inside a collapsed
    /// folder moves to that folder.
    pub fn remap(self, row: usize) -> usize {
        if row <= self.at {
            row
        } else if row <= self.at + self.removed {
            self.at
        } else {
            row - self.removed + self.inserted
        }
    }
}

/// A key the outline handles itself, as Explorer's folder tree does.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Key {
    /// Collapse an expanded folder, otherwise go to the parent.
    Left,
    /// Expand a collapsed folder, otherwise go to its first child.
    Right,
    /// Enter or Space: expand or collapse.
    Toggle,
    /// Numeric keypad `*`: expand the folder and everything inside it.
    ExpandAll,
    /// Numeric keypad `+`: expand a collapsed folder.
    Expand,
    /// Numeric keypad `-`: collapse an expanded folder.
    Collapse,
}

/// The result of a key: the row to focus and what changed.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Move {
    pub focus: usize,
    pub change: Change,
}

/// The rows of one model.
#[derive(Debug)]
pub struct Outline {
    rows: Vec<Row>,
    expanded: BTreeSet<PreviewNodeId>,
    show_hidden: bool,
    sort: Sort,
    /// Sorted visible children by parent, for the current sort and hidden
    /// policy.
    order: HashMap<Option<usize>, Vec<usize>>,
}

/// Whether `node` is a folder: an inferred one or a directory record.
pub fn is_folder(node: &PreviewNode) -> bool {
    node.record
        .as_ref()
        .is_none_or(|record| record.kind == EntryKind::Directory)
}

impl Outline {
    pub fn new(show_hidden: bool, sort: Sort) -> Self {
        Self {
            rows: Vec::new(),
            expanded: BTreeSet::new(),
            show_hidden,
            sort,
            order: HashMap::new(),
        }
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn show_hidden(&self) -> bool {
        self.show_hidden
    }

    pub fn sort(&self) -> Sort {
        self.sort
    }

    /// Flatten `model` again from its roots.
    pub fn rebuild(&mut self, model: &ArchivePreviewModel, formats: &dyn Formats) {
        let mut rows = Vec::new();
        self.append(model, formats, None, 0, &mut rows);
        self.rows = rows;
    }

    pub fn set_show_hidden(
        &mut self,
        model: &ArchivePreviewModel,
        formats: &dyn Formats,
        show_hidden: bool,
    ) {
        if self.show_hidden != show_hidden {
            self.show_hidden = show_hidden;
            self.order.clear();
            self.rebuild(model, formats);
        }
    }

    pub fn set_sort(&mut self, model: &ArchivePreviewModel, formats: &dyn Formats, sort: Sort) {
        if self.sort != sort {
            self.sort = sort;
            self.order.clear();
            self.rebuild(model, formats);
        }
    }

    /// The row of the node with `id`, if it shows.
    pub fn find(&self, model: &ArchivePreviewModel, id: &PreviewNodeId) -> Option<usize> {
        self.rows
            .iter()
            .position(|row| model.nodes.get(row.node).is_some_and(|node| &node.id == id))
    }

    /// The row of `row`'s parent folder.
    pub fn parent(&self, row: usize) -> Option<usize> {
        let depth = self.rows.get(row)?.depth;
        if depth == 0 {
            return None;
        }
        self.rows[..row]
            .iter()
            .rposition(|candidate| candidate.depth < depth)
    }

    pub fn expand(
        &mut self,
        model: &ArchivePreviewModel,
        formats: &dyn Formats,
        row: usize,
    ) -> Change {
        let Some(&target) = self.rows.get(row) else {
            return Change::default();
        };
        if !target.expandable || target.expanded {
            return Change::default();
        }
        self.expanded.insert(model.nodes[target.node].id.clone());
        let mut inserted = Vec::new();
        self.append(
            model,
            formats,
            Some(target.node),
            target.depth + 1,
            &mut inserted,
        );
        self.rows[row].expanded = true;
        let count = inserted.len();
        self.rows.splice(row + 1..row + 1, inserted);
        Change {
            at: row,
            removed: 0,
            inserted: count,
        }
    }

    pub fn collapse(&mut self, model: &ArchivePreviewModel, row: usize) -> Change {
        let Some(&target) = self.rows.get(row) else {
            return Change::default();
        };
        if !target.expanded {
            return Change::default();
        }
        self.expanded.remove(&model.nodes[target.node].id);
        let end = self.rows[row + 1..]
            .iter()
            .position(|candidate| candidate.depth <= target.depth)
            .map_or(self.rows.len(), |offset| row + 1 + offset);
        self.rows.drain(row + 1..end);
        self.rows[row].expanded = false;
        Change {
            at: row,
            removed: end - row - 1,
            inserted: 0,
        }
    }

    pub fn toggle(
        &mut self,
        model: &ArchivePreviewModel,
        formats: &dyn Formats,
        row: usize,
    ) -> Change {
        match self.rows.get(row) {
            Some(target) if target.expanded => self.collapse(model, row),
            Some(target) if target.expandable => self.expand(model, formats, row),
            _ => Change::default(),
        }
    }

    /// Expand `row` and every folder inside it.
    pub fn expand_all(
        &mut self,
        model: &ArchivePreviewModel,
        formats: &dyn Formats,
        row: usize,
    ) -> Change {
        let Some(&target) = self.rows.get(row) else {
            return Change::default();
        };
        if !target.expandable {
            return Change::default();
        }
        let collapsed = self.collapse(model, row);
        let mut stack = vec![target.node];
        while let Some(node) = stack.pop() {
            for (child, child_node) in model.children(Some(node), self.show_hidden) {
                if is_folder(child_node) {
                    stack.push(child);
                }
            }
            self.expanded.insert(model.nodes[node].id.clone());
        }
        let mut inserted = Vec::new();
        self.append(
            model,
            formats,
            Some(target.node),
            target.depth + 1,
            &mut inserted,
        );
        self.rows[row].expanded = true;
        let count = inserted.len();
        self.rows.splice(row + 1..row + 1, inserted);
        Change {
            at: row,
            removed: collapsed.removed,
            inserted: count,
        }
    }

    /// Expand every folder of the archive.
    pub fn expand_everything(&mut self, model: &ArchivePreviewModel, formats: &dyn Formats) {
        self.expanded = model
            .nodes
            .iter()
            .filter(|node| is_folder(node))
            .map(|node| node.id.clone())
            .collect();
        self.rebuild(model, formats);
    }

    /// Collapse every folder, back to the roots.
    pub fn collapse_everything(&mut self, model: &ArchivePreviewModel, formats: &dyn Formats) {
        self.expanded.clear();
        self.rebuild(model, formats);
    }

    /// Handle `key` on the focused row.
    pub fn key(
        &mut self,
        model: &ArchivePreviewModel,
        formats: &dyn Formats,
        focus: usize,
        key: Key,
    ) -> Move {
        let Some(&row) = self.rows.get(focus) else {
            return Move {
                focus,
                change: Change::default(),
            };
        };
        let stay = |change: Change| Move { focus, change };
        match key {
            Key::Right if row.expandable && !row.expanded => {
                stay(self.expand(model, formats, focus))
            }
            Key::Right if row.expanded => Move {
                focus: focus + 1,
                change: Change::default(),
            },
            Key::Left if row.expanded => stay(self.collapse(model, focus)),
            Key::Left => Move {
                focus: self.parent(focus).unwrap_or(focus),
                change: Change::default(),
            },
            Key::Toggle => stay(self.toggle(model, formats, focus)),
            Key::ExpandAll => stay(self.expand_all(model, formats, focus)),
            Key::Expand => stay(self.expand(model, formats, focus)),
            Key::Collapse => stay(self.collapse(model, focus)),
            Key::Right => stay(Change::default()),
        }
    }

    /// The first row from `start` whose name begins with `prefix`, ignoring
    /// case, wrapping to the top: type-ahead for the list.
    pub fn find_prefix(
        &self,
        model: &ArchivePreviewModel,
        start: usize,
        prefix: &str,
    ) -> Option<usize> {
        if self.rows.is_empty() || prefix.is_empty() {
            return None;
        }
        let prefix = prefix.to_lowercase();
        let count = self.rows.len();
        (0..count)
            .map(|offset| (start + offset) % count)
            .find(|&row| {
                model.nodes[self.rows[row].node]
                    .label
                    .to_lowercase()
                    .starts_with(&prefix)
            })
    }

    fn append(
        &mut self,
        model: &ArchivePreviewModel,
        formats: &dyn Formats,
        parent: Option<usize>,
        depth: usize,
        out: &mut Vec<Row>,
    ) {
        let children = self.children(model, formats, parent);
        for child in children {
            let node = &model.nodes[child];
            let expandable = is_folder(node)
                && model
                    .children(Some(child), self.show_hidden)
                    .next()
                    .is_some();
            let expanded = expandable && self.expanded.contains(&node.id);
            out.push(Row {
                node: child,
                depth,
                expandable,
                expanded,
            });
            if expanded {
                self.append(model, formats, Some(child), depth + 1, out);
            }
        }
    }

    /// `parent`'s visible children in display order.
    fn children(
        &mut self,
        model: &ArchivePreviewModel,
        formats: &dyn Formats,
        parent: Option<usize>,
    ) -> Vec<usize> {
        if let Some(order) = self.order.get(&parent) {
            return order.clone();
        }
        // Every key is computed once and compared as plain values, so the
        // order is total whatever names an archive holds.
        let mut keyed: Vec<(usize, bool, SortKey, Vec<u8>)> = model
            .children(parent, self.show_hidden)
            .map(|(index, node)| {
                (
                    index,
                    is_folder(node),
                    SortKey::of(node, self.sort.column, formats),
                    formats.name_key(&node.label),
                )
            })
            .collect();
        let sort = self.sort;
        keyed.sort_by(
            |(a, folder_a, key_a, name_a), (b, folder_b, key_b, name_b)| {
                let ordered = folder_b
                    .cmp(folder_a)
                    .then_with(|| key_a.compare(key_b))
                    .then_with(|| name_a.cmp(name_b));
                let ordered = if sort.ascending {
                    ordered
                } else {
                    ordered.reverse()
                };
                ordered.then(a.cmp(b))
            },
        );
        let order: Vec<usize> = keyed.into_iter().map(|(index, ..)| index).collect();
        self.order.insert(parent, order.clone());
        order
    }
}

/// A node's sort key for one column, computed once per sort.
#[derive(Debug)]
enum SortKey {
    Name,
    Number(Option<u128>),
    Time(Option<i64>),
    Text(Vec<u8>),
}

impl SortKey {
    fn of(node: &PreviewNode, column: Column, formats: &dyn Formats) -> Self {
        let record = node
            .record
            .as_ref()
            .filter(|record| record.kind != EntryKind::Directory);
        match column {
            Column::Name => Self::Name,
            Column::Modified => Self::Time(node.record.as_ref().and_then(|record| {
                record
                    .modified_time
                    .utc_seconds
                    .or(record.modified_time.dos_seconds)
            })),
            Column::Type => Self::Text(formats.name_key(&formats.type_name(node))),
            Column::Size => {
                Self::Number(record.and_then(|record| record.original_size.map(u128::from)))
            }
            Column::Packed => {
                Self::Number(record.and_then(|record| record.compressed_size.map(u128::from)))
            }
            Column::Ratio => Self::Number(record.and_then(|record| {
                crate::text::ratio(record.original_size?, record.compressed_size?)
            })),
        }
    }

    /// Keys of one column; every node of a sort has the same kind.
    fn compare(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => a.cmp(b),
            (Self::Time(a), Self::Time(b)) => a.cmp(b),
            (Self::Text(a), Self::Text(b)) => a.cmp(b),
            _ => Ordering::Equal,
        }
    }
}

#[cfg(test)]
mod tests;
