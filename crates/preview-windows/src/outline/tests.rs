use arcforge_core::archive::{ArchivePreviewModel, PreviewNodeId, PreviewState};

use super::*;
use crate::testing::{Entry, Plain, fixture, model, zip};

fn labels(outline: &Outline, model: &ArchivePreviewModel) -> Vec<String> {
    outline
        .rows()
        .iter()
        .map(|row| {
            let node = &model.nodes[row.node];
            let glyph = match (row.expandable, row.expanded) {
                (true, true) => "v ",
                (true, false) => "> ",
                _ => "  ",
            };
            format!("{}{glyph}{}", "  ".repeat(row.depth), node.label)
        })
        .collect()
}

fn row_named(outline: &Outline, model: &ArchivePreviewModel, label: &str) -> usize {
    outline
        .rows()
        .iter()
        .position(|row| model.nodes[row.node].label == label)
        .unwrap_or_else(|| panic!("no row {label}"))
}

#[test]
fn the_fixture_starts_collapsed_with_folders_first_and_hidden_items_out() {
    let model = model(fixture());
    assert_eq!(model.state, PreviewState::Complete);
    let mut outline = Outline::new(false, Sort::default());
    outline.rebuild(&model, &Plain);
    // The empty folder has nothing to expand, so it shows no glyph.
    assert_eq!(
        labels(&outline, &model),
        ["  empty", "> Trip Photos", "  Readme.txt"]
    );
}

#[test]
fn expanding_reveals_nested_and_duplicate_records_in_record_order() {
    let model = model(fixture());
    let mut outline = Outline::new(false, Sort::default());
    outline.rebuild(&model, &Plain);
    let trip = row_named(&outline, &model, "Trip Photos");
    let change = outline.expand(&model, &Plain, trip);
    assert_eq!(
        change,
        Change {
            at: trip,
            removed: 0,
            inserted: 2
        }
    );
    let beach = row_named(&outline, &model, "Beach");
    outline.expand(&model, &Plain, beach);
    assert_eq!(
        labels(&outline, &model),
        [
            "  empty",
            "v Trip Photos",
            "  v Beach",
            "      readme.txt",
            "      readme.txt",
            "    café.txt",
            "  Readme.txt",
        ]
    );
    // The duplicate records keep their entry IDs 1 and 2, in that order.
    let duplicates: Vec<_> = outline.rows()[3..5]
        .iter()
        .map(|row| model.nodes[row.node].id.clone())
        .collect();
    assert_eq!(
        duplicates,
        [PreviewNodeId::Entry(1), PreviewNodeId::Entry(2)]
    );
}

#[test]
fn showing_hidden_items_keeps_every_expanded_folder() {
    let model = model(fixture());
    let mut outline = Outline::new(false, Sort::default());
    outline.rebuild(&model, &Plain);
    let trip = row_named(&outline, &model, "Trip Photos");
    outline.expand(&model, &Plain, trip);
    outline.set_show_hidden(&model, &Plain, true);
    assert_eq!(
        labels(&outline, &model),
        [
            "> .private",
            "> __MACOSX",
            "  empty",
            "v Trip Photos",
            "  > Beach",
            "    café.txt",
            "  Readme.txt",
        ]
    );
    outline.set_show_hidden(&model, &Plain, false);
    assert_eq!(
        labels(&outline, &model),
        [
            "  empty",
            "v Trip Photos",
            "  > Beach",
            "    café.txt",
            "  Readme.txt"
        ]
    );
}

#[test]
fn a_folder_with_only_hidden_children_expands_only_when_they_show() {
    let model = model(zip(&[
        Entry::file("docs/.secret", b"x"),
        Entry::file("notes.txt", b"y"),
    ]));
    let mut outline = Outline::new(false, Sort::default());
    outline.rebuild(&model, &Plain);
    assert_eq!(labels(&outline, &model), ["  docs", "  notes.txt"]);
    outline.set_show_hidden(&model, &Plain, true);
    assert_eq!(labels(&outline, &model), ["> docs", "  notes.txt"]);
}

#[test]
fn keys_move_like_the_explorer_folder_tree() {
    let model = model(fixture());
    let mut outline = Outline::new(false, Sort::default());
    outline.rebuild(&model, &Plain);
    let trip = row_named(&outline, &model, "Trip Photos");

    // Right expands, then moves to the first child.
    let step = outline.key(&model, &Plain, trip, Key::Right);
    assert_eq!(step.focus, trip);
    assert_eq!(step.change.inserted, 2);
    let step = outline.key(&model, &Plain, trip, Key::Right);
    assert_eq!(step.focus, trip + 1);
    assert!(step.change.is_empty());

    // Right on a file does nothing; Left goes to the parent.
    let cafe = row_named(&outline, &model, "café.txt");
    assert!(
        outline.key(&model, &Plain, cafe, Key::Right)
            == Move {
                focus: cafe,
                change: Change::default()
            }
    );
    assert_eq!(outline.key(&model, &Plain, cafe, Key::Left).focus, trip);

    // Left on an expanded folder collapses it; at a root it stays.
    let step = outline.key(&model, &Plain, trip, Key::Left);
    assert_eq!((step.focus, step.change.removed), (trip, 2));
    assert_eq!(outline.key(&model, &Plain, trip, Key::Left).focus, trip);

    // Enter and Space toggle a folder and leave a file alone.
    assert_eq!(
        outline
            .key(&model, &Plain, trip, Key::Toggle)
            .change
            .inserted,
        2
    );
    assert_eq!(
        outline
            .key(&model, &Plain, trip, Key::Toggle)
            .change
            .removed,
        2
    );
    let readme = row_named(&outline, &model, "Readme.txt");
    assert!(
        outline
            .key(&model, &Plain, readme, Key::Toggle)
            .change
            .is_empty()
    );
}

#[test]
fn expand_all_opens_the_whole_subtree() {
    let model = model(fixture());
    let mut outline = Outline::new(false, Sort::default());
    outline.rebuild(&model, &Plain);
    let trip = row_named(&outline, &model, "Trip Photos");
    let change = outline.key(&model, &Plain, trip, Key::ExpandAll).change;
    assert_eq!((change.removed, change.inserted), (0, 4));
    assert!(
        outline
            .rows()
            .iter()
            .all(|row| !row.expandable || row.expanded)
    );
}

#[test]
fn focus_inside_a_collapsed_folder_moves_to_the_folder() {
    let change = Change {
        at: 3,
        removed: 4,
        inserted: 0,
    };
    assert_eq!(change.remap(2), 2);
    assert_eq!(change.remap(3), 3);
    assert_eq!(change.remap(5), 3);
    assert_eq!(change.remap(7), 3);
    assert_eq!(change.remap(8), 4);
    let expanded = Change {
        at: 1,
        removed: 0,
        inserted: 5,
    };
    assert_eq!(expanded.remap(1), 1);
    assert_eq!(expanded.remap(2), 7);
}

#[test]
fn sorting_reorders_siblings_and_keeps_record_order_for_ties() {
    let model = model(zip(&[
        Entry::file("b.txt", b"12345"),
        Entry::file("A.txt", b"1"),
        Entry::file("same.txt", b"12"),
        Entry::file("same.txt", b"12"),
        Entry::file("folder/inner.txt", b""),
    ]));
    let mut outline = Outline::new(false, Sort::default());
    outline.rebuild(&model, &Plain);
    assert_eq!(
        labels(&outline, &model),
        ["> folder", "  A.txt", "  b.txt", "  same.txt", "  same.txt"]
    );
    let size = Sort::default().clicked(Column::Size).clicked(Column::Size);
    assert_eq!(
        size,
        Sort {
            column: Column::Size,
            ascending: false
        }
    );
    outline.set_sort(&model, &Plain, size);
    assert_eq!(
        labels(&outline, &model),
        ["  b.txt", "  same.txt", "  same.txt", "  A.txt", "> folder"]
    );
    let ids: Vec<_> = outline.rows()[1..3]
        .iter()
        .map(|row| model.nodes[row.node].id.clone())
        .collect();
    assert_eq!(ids, [PreviewNodeId::Entry(2), PreviewNodeId::Entry(3)]);
}

/// The user's clock is two hours ahead of UTC here, so the moment 12:00 UTC
/// shows as 14:00, after the MS-DOS time 13:00.
#[test]
fn dates_sort_as_they_read() {
    let mut model = model(zip(&[
        Entry::file("recorded moment.txt", b"1"),
        Entry::file("wall clock.txt", b"1"),
    ]));
    let noon = 1_704_196_800;
    for node in &mut model.nodes {
        let time = &mut node.record.as_mut().unwrap().modified_time;
        (time.utc_seconds, time.dos_seconds) = match node.label.as_str() {
            "wall clock.txt" => (None, Some(noon + 3_600)),
            _ => (Some(noon), None),
        };
    }
    let mut outline = Outline::new(
        false,
        Sort {
            column: Column::Modified,
            ascending: true,
        },
    );
    outline.rebuild(&model, &Plain);
    assert_eq!(
        labels(&outline, &model),
        ["  wall clock.txt", "  recorded moment.txt"]
    );
}

#[test]
fn type_ahead_ignores_case_and_wraps() {
    let model = model(fixture());
    let mut outline = Outline::new(false, Sort::default());
    outline.rebuild(&model, &Plain);
    assert_eq!(outline.find_prefix(&model, 0, "tr"), Some(1));
    assert_eq!(outline.find_prefix(&model, 2, "E"), Some(0));
    assert_eq!(outline.find_prefix(&model, 0, "zz"), None);
}

#[test]
fn a_parent_is_found_above_its_children() {
    let model = model(fixture());
    let mut outline = Outline::new(false, Sort::default());
    outline.rebuild(&model, &Plain);
    let trip = row_named(&outline, &model, "Trip Photos");
    outline.expand(&model, &Plain, trip);
    let beach = row_named(&outline, &model, "Beach");
    outline.expand(&model, &Plain, beach);
    assert_eq!(outline.parent(beach + 2), Some(beach));
    assert_eq!(outline.parent(beach), Some(trip));
    assert_eq!(outline.parent(trip), None);
    let id = model.nodes[outline.rows()[beach].node].id.clone();
    assert_eq!(outline.find(&model, &id), Some(beach));
}

#[test]
fn keypad_plus_and_minus_only_expand_or_only_collapse() {
    let model = model(fixture());
    let mut outline = Outline::new(false, Sort::default());
    outline.rebuild(&model, &Plain);
    let trip = row_named(&outline, &model, "Trip Photos");
    assert!(
        outline
            .key(&model, &Plain, trip, Key::Collapse)
            .change
            .is_empty()
    );
    assert_eq!(
        outline
            .key(&model, &Plain, trip, Key::Expand)
            .change
            .inserted,
        2
    );
    assert!(
        outline
            .key(&model, &Plain, trip, Key::Expand)
            .change
            .is_empty()
    );
    assert_eq!(
        outline
            .key(&model, &Plain, trip, Key::Collapse)
            .change
            .removed,
        2
    );
}

#[test]
fn everything_expands_and_collapses_at_once() {
    let model = model(fixture());
    let mut outline = Outline::new(false, Sort::default());
    outline.rebuild(&model, &Plain);
    outline.expand_everything(&model, &Plain);
    assert_eq!(
        labels(&outline, &model),
        [
            "  empty",
            "v Trip Photos",
            "  v Beach",
            "      readme.txt",
            "      readme.txt",
            "    café.txt",
            "  Readme.txt"
        ]
    );
    outline.collapse_everything(&model, &Plain);
    assert_eq!(
        labels(&outline, &model),
        ["  empty", "> Trip Photos", "  Readme.txt"]
    );
}
