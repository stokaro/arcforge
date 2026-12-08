//! The outline the native view asks for: visible children and expansion.

use std::collections::BTreeSet;

use arcforge_core::archive::{ArchivePreviewModel, EntryKind, PreviewNode, PreviewNodeId};

/// The visible children of every node under one hidden-items choice.
///
/// `NSOutlineView` asks for "child N of item" for every row it shows, so the
/// filtered child lists are built once per model and choice instead of
/// filtering on each call. The model and its node indices do not change when
/// the choice does.
#[derive(Debug, Default)]
pub struct VisibleTree {
    roots: Vec<usize>,
    children: Vec<Vec<usize>>,
    /// Visible original records with the encryption flag.
    encrypted: u64,
    /// Rows in the model, hidden or not.
    rows: usize,
}

impl VisibleTree {
    pub fn new(model: &ArchivePreviewModel, show_hidden: bool) -> Self {
        let visible = |indices: &[usize]| -> Vec<usize> {
            indices
                .iter()
                .copied()
                .filter(|&index| {
                    model
                        .nodes
                        .get(index)
                        .is_some_and(|node| show_hidden || !node.hidden)
                })
                .collect()
        };
        let children = model
            .nodes
            .iter()
            .map(|node| {
                if show_hidden || !node.hidden {
                    visible(&node.children)
                } else {
                    Vec::new()
                }
            })
            .collect();
        let encrypted = model
            .nodes
            .iter()
            .filter(|node| show_hidden || !node.hidden)
            .filter(|node| node.record.as_ref().is_some_and(|record| record.encrypted))
            .count() as u64;
        Self {
            roots: visible(&model.roots),
            children,
            encrypted,
            rows: model.nodes.len(),
        }
    }

    /// Visible children of `parent`, or the visible roots for `None`.
    pub fn children(&self, parent: Option<usize>) -> &[usize] {
        match parent {
            None => &self.roots,
            Some(index) => self.children.get(index).map_or(&[], Vec::as_slice),
        }
    }

    pub fn encrypted(&self) -> u64 {
        self.encrypted
    }

    /// True when the model has rows but the hidden-items choice hides all.
    pub fn all_hidden(&self) -> bool {
        self.roots.is_empty() && self.rows > 0
    }
}

/// Folders show a disclosure triangle, as in Finder, even when they are
/// empty or every child is hidden.
pub fn is_folder(node: &PreviewNode) -> bool {
    node.record
        .as_ref()
        .is_none_or(|record| record.kind == EntryKind::Directory)
}

/// Expanded folders by node ID, so the state survives a reload of the
/// outline, including the hidden-items toggle, and never depends on rows.
#[derive(Debug, Default)]
pub struct Expansion {
    expanded: BTreeSet<PreviewNodeId>,
}

impl Expansion {
    pub fn expanded(&mut self, id: &PreviewNodeId) {
        self.expanded.insert(id.clone());
    }

    /// Collapsing a folder keeps its subfolders' state, as `NSOutlineView`
    /// does: they reopen with it.
    pub fn collapsed(&mut self, id: &PreviewNodeId) {
        self.expanded.remove(id);
    }

    pub fn contains(&self, id: &PreviewNodeId) -> bool {
        self.expanded.contains(id)
    }

    /// The visible folders under `parent` to reopen after it (or the root)
    /// is shown, in row order.
    pub fn to_reopen(
        &self,
        model: &ArchivePreviewModel,
        tree: &VisibleTree,
        parent: Option<usize>,
    ) -> Vec<usize> {
        tree.children(parent)
            .iter()
            .copied()
            .filter(|&index| {
                let node = &model.nodes[index];
                is_folder(node) && self.expanded.contains(&node.id)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixture::preview_fixture;

    fn labels(model: &ArchivePreviewModel, indices: &[usize]) -> Vec<String> {
        indices
            .iter()
            .map(|&index| model.nodes[index].label.clone())
            .collect()
    }

    fn find(model: &ArchivePreviewModel, label: &str) -> usize {
        model
            .nodes
            .iter()
            .position(|node| node.label == label)
            .unwrap()
    }

    #[test]
    fn hidden_items_are_filtered_without_changing_node_indices() {
        let model = preview_fixture();
        let shown = VisibleTree::new(&model, true);
        let hidden = VisibleTree::new(&model, false);
        assert_eq!(
            labels(&model, shown.children(None)),
            ["Trip Photos", ".private", "__MACOSX", "empty", "Readme.txt"]
        );
        assert_eq!(
            labels(&model, hidden.children(None)),
            ["Trip Photos", "empty", "Readme.txt"]
        );
        let trip = find(&model, "Trip Photos");
        assert_eq!(shown.children(Some(trip)), hidden.children(Some(trip)));
        assert_eq!(
            labels(&model, hidden.children(Some(trip))),
            ["Beach", "café.txt"]
        );
        let beach = find(&model, "Beach");
        assert_eq!(
            labels(&model, hidden.children(Some(beach))),
            ["readme.txt", "readme.txt"],
            "duplicate records stay separate rows"
        );
        let private = find(&model, ".private");
        assert!(hidden.children(Some(private)).is_empty());
        assert_eq!(shown.children(Some(private)).len(), 1);
        assert!(hidden.children(Some(usize::MAX)).is_empty());
        assert!(!hidden.all_hidden());
        assert_eq!(hidden.encrypted(), 0);
    }

    #[test]
    fn folders_include_inferred_and_empty_directories() {
        let model = preview_fixture();
        assert!(is_folder(&model.nodes[find(&model, "Beach")]));
        assert!(is_folder(&model.nodes[find(&model, "empty")]));
        assert!(!is_folder(&model.nodes[find(&model, "Readme.txt")]));
    }

    #[test]
    fn expansion_is_kept_by_node_id_across_the_hidden_toggle() {
        let model = preview_fixture();
        let mut expansion = Expansion::default();
        let trip = find(&model, "Trip Photos");
        let beach = find(&model, "Beach");
        let private = find(&model, ".private");
        expansion.expanded(&model.nodes[trip].id);
        expansion.expanded(&model.nodes[beach].id);
        expansion.expanded(&model.nodes[private].id);

        let hidden = VisibleTree::new(&model, false);
        assert_eq!(expansion.to_reopen(&model, &hidden, None), [trip]);
        assert_eq!(expansion.to_reopen(&model, &hidden, Some(trip)), [beach]);

        let shown = VisibleTree::new(&model, true);
        assert_eq!(expansion.to_reopen(&model, &shown, None), [trip, private]);

        expansion.collapsed(&model.nodes[trip].id);
        assert!(expansion.to_reopen(&model, &shown, None) == [private]);
        assert!(
            expansion.contains(&model.nodes[beach].id),
            "a subfolder reopens with its parent"
        );
    }
}
