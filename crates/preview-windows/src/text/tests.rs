use arcforge_core::archive::{
    PreviewFailure, PreviewLimit, PreviewLimits, PreviewModelLimits, PreviewState,
};

use super::*;
use crate::testing::{Entry, Plain, fixture, hex_fixture, model, model_with, zip};

/// A ZIP read in place whose length is unknown.
const ZIP: Source = Source {
    length: None,
    copy_limit: arcforge_core::archive::LENT_COPY_BYTES,
    in_place: true,
};

fn shown(state: PreviewState, diagnostic: Option<&str>) -> Option<Message> {
    message(state, diagnostic, &ZIP, &Plain)
}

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
    assert_eq!(shown(model.state, None), None);
}

#[test]
fn an_empty_archive_says_so_and_has_no_outline() {
    let model = model(zip(&[]));
    assert_eq!(model.state, PreviewState::Empty);
    assert_eq!(summary(&model, false, &Plain), "0 items, 0 bytes");
    assert_eq!(
        shown(model.state, None).unwrap().text(),
        "This archive is empty"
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
    let shown = shown(model.state, diagnostic.as_deref()).unwrap();
    assert!(shown.detail.is_some(), "{shown:?}");
    assert!(summary(&model, false, &Plain).is_empty());
}

#[test]
fn each_state_has_a_truthful_message() {
    let unsupported = shown(
        PreviewState::Unavailable(PreviewFailure::Unsupported),
        Some("unsupported archive operation: the preview host's stream cannot seek"),
    )
    .unwrap();
    assert_eq!(unsupported.title, "ArcForge can't preview this file");
    assert_eq!(
        unsupported.detail.as_deref(),
        Some("Unsupported archive operation: the preview host's stream cannot seek.")
    );
    assert_eq!(
        shown(PreviewState::Loading, None).unwrap().text(),
        "Reading the archive\u{2026}"
    );
    assert_eq!(
        shown(
            PreviewState::Unavailable(PreviewFailure::PasswordRequired),
            None
        )
        .unwrap()
        .title,
        "This archive is protected by a password"
    );
    assert_eq!(
        shown(
            PreviewState::Unavailable(PreviewFailure::SourceChanged),
            Some("archive source changed; reopen it before continuing")
        )
        .unwrap()
        .text(),
        "The file changed while it was being read\n\nSelect it again to see its current contents."
    );
    // A limit is said in plain words; the core's diagnostic, with its
    // "archive limit exceeded:" prefix, is not shown.
    let limit = shown(
        PreviewState::Unavailable(PreviewFailure::Limit(PreviewLimit::Source)),
        Some("archive limit exceeded: the archive needs 2 GiB of memory"),
    )
    .unwrap();
    assert_eq!(limit.title, "This archive is too large to preview");
    assert_eq!(
        limit.detail.as_deref(),
        Some(
            "It has more entries or data than a preview reads. \
             Open it in ArcForge to browse it."
        )
    );
    let records = shown(
        PreviewState::Unavailable(PreviewFailure::Limit(PreviewLimit::Records)),
        Some("archive limit exceeded: more than 100000 entries"),
    )
    .unwrap();
    assert_eq!(
        records.detail.as_deref(),
        Some("It has more entries than a preview lists. Open it in ArcForge to browse it.")
    );
    assert_eq!(
        shown(PreviewState::Unavailable(PreviewFailure::Cancelled), None)
            .unwrap()
            .text(),
        "The preview was canceled"
    );
    assert_eq!(
        shown(
            PreviewState::Unavailable(PreviewFailure::Unreadable),
            Some("the host refused the read")
        )
        .unwrap()
        .text(),
        "The archive could not be read\n\nThe host refused the read."
    );
    // The diagnostic names a missing volume in a CLI's terms; the pane
    // says why it cannot read it and where it can be read.
    assert_eq!(
        shown(
            PreviewState::Unavailable(PreviewFailure::VolumesUnavailable),
            Some("missing sidecar: Archive.z01")
        )
        .unwrap()
        .text(),
        "This archive continues in other volumes\n\nThe preview reads only the selected file. \
         Open it in ArcForge to read all of its volumes."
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
        "Every item in this archive is hidden\n\nSelect Show hidden items to see them."
    );
}

#[test]
fn every_format_the_core_reads_previews_from_a_lent_stream() {
    // ZIP is read in place; the others from a private copy of the stream.
    for (fixture, expected) in [
        ("native-preview.hex", "7 items, 26 bytes, 4 hidden"),
        ("7zip-26.06-solid.hex", ""),
        ("rar-field-notes.hex", ""),
        ("bsdtar-3.5.3-macos-appledouble.hex", ""),
    ] {
        let (model, diagnostic) =
            crate::testing::model_with(hex_fixture(fixture), &PreviewLimits::default());
        assert_eq!(
            model.state,
            PreviewState::Complete,
            "{fixture}: {diagnostic:?}"
        );
        assert_eq!(shown(model.state, diagnostic.as_deref()), None);
        let shown = summary(&model, false, &Plain);
        assert!(shown.contains(" items"), "{fixture}: {shown}");
        if !expected.is_empty() {
            assert_eq!(shown, expected);
        }
    }
}

#[test]
fn a_header_encrypted_archive_asks_for_its_password_elsewhere() {
    let (model, diagnostic) = crate::testing::model_with(
        crate::testing::hex_member("rar-header-encrypted-quick-open.hex", "bare.rar"),
        &PreviewLimits::default(),
    );
    assert_eq!(
        model.state,
        PreviewState::Unavailable(PreviewFailure::PasswordRequired),
        "{diagnostic:?}"
    );
}

#[test]
fn a_stream_over_the_copy_limit_says_how_large_it_is() {
    // A TAR in gzip, read only from a file: its head, then zeros up to one
    // byte over the copy limit. The core refuses it before copying.
    let len = arcforge_core::archive::LENT_COPY_BYTES + 1;
    let (model, diagnostic) = crate::testing::model_of_stream(
        hex_fixture("bsdtar-3.5.3-macos-appledouble.hex"),
        len,
        &PreviewLimits::default(),
    );
    assert_eq!(
        model.state,
        PreviewState::Unavailable(PreviewFailure::Limit(PreviewLimit::Source)),
        "{diagnostic:?}"
    );
    let source = Source {
        length: Some(len),
        copy_limit: arcforge_core::archive::LENT_COPY_BYTES,
        in_place: false,
    };
    let shown = message(model.state, diagnostic.as_deref(), &source, &Plain).unwrap();
    assert_eq!(shown.title, "This archive is too large to preview");
    assert_eq!(
        shown.detail.as_deref(),
        Some(
            "Explorer previews RAR, 7z and TAR archives up to 268,435,456 bytes. \
             This one is 268,435,457 bytes (268,435,457 bytes). \
             Open it in ArcForge to browse it."
        )
    );
    // A ZIP is read in place, so its size is not what stopped it.
    let zip = Source {
        in_place: true,
        ..source
    };
    let shown = message(model.state, diagnostic.as_deref(), &zip, &Plain).unwrap();
    assert!(
        !shown.detail.unwrap_or_default().contains("bytes"),
        "a ZIP has no copy limit"
    );
}

#[test]
fn an_internal_error_names_where_it_stopped_within_bounds() {
    let shown = internal_error("panicked at src/windows/view.rs:1:1:\nindex out of bounds");
    assert_eq!(shown.title, "The preview stopped on an internal error");
    assert_eq!(
        shown.detail.as_deref(),
        Some("panicked at src/windows/view.rs:1:1:\nindex out of bounds")
    );
    assert_eq!(internal_error("  ").detail, None);
    let long = internal_error(&"é".repeat(700)).detail.unwrap();
    assert_eq!(long.chars().count(), 601);
    assert!(long.ends_with('\u{2026}'));
}

#[test]
fn a_failure_without_a_diagnostic_shows_only_its_title() {
    let damaged = shown(PreviewState::Unavailable(PreviewFailure::Corrupt), None).unwrap();
    assert_eq!(damaged.text(), "This archive is damaged and can't be read");
}

#[test]
fn date_modified_shows_the_date_alone_in_the_shorter_form() {
    let model = model(zip(&[
        Entry::file("folder/data.bin", &[7; 2000]),
        Entry::file("inferred/a.txt", b""),
    ]));
    let data = node(&model, "data.bin");
    assert_eq!(modified(data, DateForm::DateAndTime, &Plain), "@1704164646");
    assert_eq!(modified(data, DateForm::Date, &Plain), "day 19724");
    assert_eq!(
        cell(data, Column::Modified, &Plain),
        modified(data, DateForm::DateAndTime, &Plain)
    );
    // An inferred folder has no date in either form.
    let inferred = node(&model, "inferred");
    assert_eq!(modified(inferred, DateForm::Date, &Plain), "");
}
