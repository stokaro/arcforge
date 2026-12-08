use arcforge_core::archive::{
    PreviewFailure, PreviewLimit, PreviewLimits, PreviewModelLimits, PreviewState,
};

use super::*;
use crate::testing::{Entry, Plain, fixture, model, model_with, zip};

fn node<'a>(model: &'a ArchivePreviewModel, label: &str) -> &'a PreviewNode {
    model
        .nodes
        .iter()
        .find(|node| node.label == label)
        .unwrap_or_else(|| panic!("no node {label}"))
}

#[test]
fn the_summary_counts_what_shows_and_names_the_hidden_rest() {
    let model = model(fixture());
    assert_eq!(
        summary(&model, false, &Plain),
        "7 items, 26 bytes, 4 hidden"
    );
    assert_eq!(summary(&model, true, &Plain), "11 items, 43 bytes");
}

#[test]
fn the_summary_counts_encrypted_entries_under_the_hidden_policy() {
    let model = model(zip(&[
        Entry {
            name: "secret.txt",
            data: b"abc",
            encrypted: true,
        },
        Entry {
            name: ".hidden/key.txt",
            data: b"d",
            encrypted: true,
        },
        Entry::file("plain.txt", b"ef"),
    ]));
    assert_eq!(model.state, PreviewState::Complete);
    assert_eq!(encrypted(&model), (2, 1));
    assert_eq!(
        summary(&model, false, &Plain),
        "2 items, 5 bytes, 2 hidden, 1 encrypted"
    );
    assert_eq!(
        summary(&model, true, &Plain),
        "4 items, 6 bytes, 2 encrypted"
    );
}

#[test]
fn a_partial_listing_says_it_is_incomplete_and_why() {
    let limits = PreviewLimits {
        model: PreviewModelLimits {
            max_records: 3,
            ..PreviewModelLimits::default()
        },
        ..PreviewLimits::default()
    };
    let (model, _) = model_with(fixture(), &limits);
    assert_eq!(
        model.state,
        PreviewState::Partial(PreviewFailure::Limit(PreviewLimit::Records))
    );
    assert_eq!(
        summary(&model, false, &Plain),
        "Incomplete: 3 of 8 entries listed, the preview's limit was reached"
    );
    assert_eq!(message(model.state, None), None);
}

#[test]
fn an_empty_archive_says_so_and_has_no_outline() {
    let model = model(zip(&[]));
    assert_eq!(model.state, PreviewState::Empty);
    assert_eq!(summary(&model, false, &Plain), "0 items, 0 bytes");
    assert_eq!(
        message(model.state, None).unwrap().text(),
        "This archive is empty."
    );
}

#[test]
fn damaged_bytes_are_reported_with_the_reason() {
    let mut bytes = fixture();
    bytes.truncate(bytes.len() - 30);
    let (model, diagnostic) = model_with(bytes, &PreviewLimits::default());
    let PreviewState::Unavailable(failure) = model.state else {
        panic!("{:?}", model.state);
    };
    assert!(
        matches!(
            failure,
            PreviewFailure::Corrupt | PreviewFailure::Unsupported
        ),
        "{failure:?}"
    );
    let shown = message(model.state, diagnostic.as_deref()).unwrap();
    assert!(shown.detail.is_some(), "{shown:?}");
    assert!(summary(&model, false, &Plain).is_empty());
}

#[test]
fn each_state_has_a_truthful_message() {
    let unsupported = message(
        PreviewState::Unavailable(PreviewFailure::Unsupported),
        Some("ArcForge reads 7z archives from a file, not from a stream a preview host lends"),
    )
    .unwrap();
    assert_eq!(
        unsupported.title,
        "ArcForge can't preview this archive here."
    );
    assert_eq!(
        unsupported.detail.as_deref(),
        Some(
            "ArcForge reads 7z archives from a file, not from a stream a preview host lends. Explorer lends a preview the file's contents, and ArcForge reads only ZIP archives that way. Open the file in ArcForge to browse it."
        )
    );
    assert_eq!(
        message(PreviewState::Loading, None).unwrap().text(),
        "Reading the archive\u{2026}"
    );
    assert_eq!(
        message(
            PreviewState::Unavailable(PreviewFailure::PasswordRequired),
            None
        )
        .unwrap()
        .title,
        "This archive is protected by a password."
    );
    assert_eq!(
        message(
            PreviewState::Unavailable(PreviewFailure::SourceChanged),
            None
        )
        .unwrap()
        .text(),
        "The file changed while it was being read.\n\nSelect it again to see its current contents."
    );
    let limit = message(
        PreviewState::Unavailable(PreviewFailure::Limit(PreviewLimit::Source)),
        Some("the archive has more than 100000 entries"),
    )
    .unwrap();
    assert_eq!(limit.title, "This archive is too large to preview.");
    assert_eq!(
        limit.detail.as_deref(),
        Some("the archive has more than 100000 entries.")
    );
    assert_eq!(
        message(
            PreviewState::Unavailable(PreviewFailure::Limit(PreviewLimit::Source)),
            None
        )
        .unwrap()
        .detail,
        None
    );
    assert_eq!(
        message(PreviewState::Unavailable(PreviewFailure::Cancelled), None)
            .unwrap()
            .text(),
        "The preview was canceled."
    );
    assert_eq!(
        message(
            PreviewState::Unavailable(PreviewFailure::Unreadable),
            Some("the host refused the read")
        )
        .unwrap()
        .text(),
        "The archive could not be read.\n\nthe host refused the read"
    );
}

#[test]
fn cells_follow_explorer_and_folders_have_no_size() {
    let model = model(zip(&[
        Entry::file("folder/", b""),
        Entry::file("folder/data.bin", &[7; 2000]),
        Entry::file("inferred/a.txt", b""),
    ]));
    let folder = node(&model, "folder");
    assert_eq!(cell(folder, Column::Size, &Plain), "");
    assert_eq!(cell(folder, Column::Ratio, &Plain), "");
    assert_eq!(cell(folder, Column::Type, &Plain), "File folder");
    assert_eq!(cell(folder, Column::Modified, &Plain), "@1704164646");
    let data = node(&model, "data.bin");
    assert_eq!(cell(data, Column::Name, &Plain), "data.bin");
    assert_eq!(cell(data, Column::Size, &Plain), "2 KB");
    assert_eq!(cell(data, Column::Packed, &Plain), "2 KB");
    assert_eq!(cell(data, Column::Ratio, &Plain), "100%");
    assert_eq!(cell(data, Column::Type, &Plain), "BIN File");
    // An inferred folder has no record and so no date; an empty file has
    // no ratio.
    assert_eq!(cell(node(&model, "inferred"), Column::Modified, &Plain), "");
    assert_eq!(cell(node(&model, "a.txt"), Column::Ratio, &Plain), "");
    assert_eq!(cell(node(&model, "a.txt"), Column::Size, &Plain), "0 KB");
}

#[test]
fn the_ratio_is_packed_over_original_truncated() {
    assert_eq!(ratio(0, 0), None);
    assert_eq!(ratio(3, 1), Some(33));
    assert_eq!(ratio(100, 250), Some(250));
    assert_eq!(ratio(u64::MAX, u64::MAX), Some(100));
}

#[test]
fn civil_times_read_seconds_without_a_zone() {
    assert_eq!(civil(0), Some((1970, 1, 1, 0, 0, 0)));
    // The shared fixture's MS-DOS time.
    assert_eq!(civil(1_704_164_646), Some((2024, 1, 2, 3, 4, 6)));
    assert_eq!(civil(951_782_400), Some((2000, 2, 29, 0, 0, 0)));
    assert_eq!(civil(-1), Some((1969, 12, 31, 23, 59, 59)));
    assert_eq!(civil(i64::MAX), None);
}

#[test]
fn an_archive_of_hidden_items_says_how_to_show_them() {
    let model = model(zip(&[Entry::file(".config/settings.ini", b"x")]));
    assert_eq!(model.state, PreviewState::Complete);
    assert_eq!(summary(&model, false, &Plain), "0 items, 0 bytes, 2 hidden");
    assert_eq!(
        all_hidden().text(),
        "Every item in this archive is hidden.\n\nSelect Show hidden items to see them."
    );
}
