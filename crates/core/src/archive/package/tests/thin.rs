//! GNU ar records names and sizes in a thin library. No data bytes are inline.
use super::super::super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, FilenamePolicy, OpenRequest,
    SidecarPolicy, SidecarReference, TraversalBudget, TraversalLimits, builtin_registry,
    preview_entry,
};
use super::fixtures::{Folder, fixture, open, open_bytes};
use std::fs;
use std::path::Path;

pub(super) fn choose(path: &Path, selected: &[(&str, &Path)]) -> ArchiveSnapshot {
    choose_with_handles(path, selected, 64)
}

fn choose_with_handles(path: &Path, selected: &[(&str, &Path)], limit: usize) -> ArchiveSnapshot {
    let cancel = CancellationToken::new();
    let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    let mut sidecars = SidecarPolicy::siblings_of(path);
    sidecars.max_open_handles = limit;
    for &(name, file) in selected {
        sidecars.approve(&SidecarReference::Stored(name.to_owned()), file.to_owned());
    }
    request.sidecars = Some(&sidecars);
    builtin_registry().open_request(path, &request).unwrap()
}

fn read(doc: &ArchiveSnapshot, i: usize) -> Result<Vec<u8>, ArchiveError> {
    Ok(preview_entry(
        doc,
        doc.entries[i].id,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )?
    .bytes)
}

#[test]
fn the_listing_uses_only_the_index_and_each_payload_needs_consent() {
    let folder = Folder::new();
    let data = fixture("thin.a");
    let archive = folder.write("library", &data);
    let short = folder.write("short.txt", b"short\n");
    let odd = folder.write("odd.txt", b"odd length\n\n\n");
    let listing = open(&archive).unwrap();
    assert_eq!(listing.capabilities().format.id, "ar");
    assert_eq!(
        listing
            .entries
            .iter()
            .map(|e| (e.name.display.as_str(), e.size))
            .collect::<Vec<_>>(),
        [("short.txt", 6), ("odd.txt", 13)]
    );
    assert!(!listing.session.has_shared_inputs());
    assert!(matches!(
        read(&listing, 0),
        Err(ArchiveError::SidecarDenied {
            selectable: true,
            ..
        })
    ));
    let partial = choose(&archive, &[("short.txt", &short)]);
    assert_eq!(read(&partial, 0).unwrap(), b"short\n");
    assert!(matches!(
        read(&partial, 1),
        Err(ArchiveError::SidecarDenied { .. })
    ));
    let all = choose(&archive, &[("short.txt", &short), ("odd.txt", &odd)]);
    assert_eq!(read(&all, 1).unwrap(), b"odd length\n\n\n");
    assert!(all.session.has_shared_inputs());
    assert_eq!(all.session.volume_files(), [archive, short.clone(), odd]);
    assert_eq!(all.session.source_length(), Some(data.len() as u64 + 19));
    fs::rename(&short, folder.0.join("original")).unwrap();
    fs::write(&short, b"other\n").unwrap();
    assert!(matches!(read(&all, 0), Err(ArchiveError::SourceChanged)));
}

#[test]
fn a_wrong_length_an_outside_choice_and_a_link_cannot_substitute_data() {
    let folder = Folder::new();
    let other = Folder::new();
    let archive = folder.write("thin.a", &fixture("thin.a"));
    let wrong = folder.write("short.txt", b"more bytes");
    let outside = other.write("short.txt", b"short\n");
    for chosen in [&wrong, &outside] {
        let doc = choose(&archive, &[("short.txt", chosen)]);
        assert!(!doc.session.has_shared_inputs());
        assert!(matches!(
            read(&doc, 0),
            Err(ArchiveError::SidecarDenied {
                selectable: true,
                ..
            })
        ));
    }
    fs::remove_file(&wrong).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, &wrong).unwrap();
        let doc = choose(&archive, &[("short.txt", &wrong)]);
        assert!(matches!(
            read(&doc, 0),
            Err(ArchiveError::SidecarDenied { .. })
        ));
        fs::remove_file(&wrong).unwrap();
    }
    fs::hard_link(&outside, &wrong).unwrap();
    let doc = choose(&archive, &[("short.txt", &wrong)]);
    assert!(matches!(
        read(&doc, 0),
        Err(ArchiveError::SidecarDenied { .. })
    ));
}

#[test]
fn thin_names_do_not_traverse_paths_or_start_in_the_middle_of_another_name() {
    let folder = Folder::new();
    for replacement in [b"../aa.txt", b"dir/a.txt", b"C:\\aa.txt"] {
        let mut bytes = fixture("thin.a");
        bytes[68..77].copy_from_slice(replacement);
        assert!(matches!(
            open_bytes(&folder, "bad.a", &bytes),
            Err(ArchiveError::InvalidArchive(_))
        ));
    }
    let mut bytes = fixture("thin.a");
    bytes[89] = b'1';
    assert!(matches!(
        open_bytes(&folder, "bad.a", &bytes),
        Err(ArchiveError::InvalidArchive(_))
    ));
    bytes[88..92].copy_from_slice(b"/0:8");
    assert!(
        matches!(open_bytes(&folder,"nested.a",&bytes),Err(ArchiveError::Unsupported(why)) if why.contains("another archive"))
    );
}

fn replace() -> crate::archive::ExtractionOptions {
    use crate::archive::{ConflictChoice, ExtractionOptions, Placement};
    ExtractionOptions {
        placement: Placement::ExistingDirectory,
        files: ConflictChoice::Replace,
        ..Default::default()
    }
}

#[test]
fn extract_here_cannot_replace_the_chosen_member() {
    use crate::archive::{
        BlockReason, ExtractionLimits, ExtractionSelection, OutputAction, extract_archive_with,
        preview_extraction,
    };
    let folder = Folder::new();
    let archive = folder.write("thin.a", &fixture("thin.a"));
    let short = folder.write("short.txt", b"short\n");
    let doc = choose(&archive, &[("short.txt", &short)]);
    let selection = ExtractionSelection::Entries(vec![doc.entries[0].id]);
    let limits = ExtractionLimits::default();
    let cancel = CancellationToken::new();
    let blocked = |dest: &Path| {
        let preview =
            preview_extraction(&doc, &selection, dest, &replace(), &limits, &cancel).unwrap();
        assert_eq!(
            preview.items[0].action,
            OutputAction::Blocked {
                reason: BlockReason::SourceArchive
            }
        );
        assert!(matches!(
            extract_archive_with(
                &doc,
                &selection,
                dest,
                &replace(),
                &limits,
                &cancel,
                &mut |_| {}
            ),
            Err(ArchiveError::OutputConflicts { .. })
        ));
    };
    let original = same_file::Handle::from_path(&short).unwrap();
    blocked(&folder.0);
    assert_eq!(same_file::Handle::from_path(&short).unwrap(), original);
}

#[test]
fn an_alias_of_another_member_appearing_during_a_copy_is_not_replaced() {
    use crate::archive::{ExtractionLimits, ExtractionSelection, extract_archive_with};
    let folder = Folder::new();
    let archive = folder.write("thin.a", &fixture("thin.a"));
    let short = folder.write("short.txt", b"short\n");
    let odd = folder.write("odd.txt", b"odd length\n\n\n");
    let doc = choose(&archive, &[("short.txt", &short), ("odd.txt", &odd)]);
    let other = Folder::new();
    let alias = other.write("short.txt", b"previous");
    // Install the alias after preflight but before the staged file is published.
    let mut changed = false;
    let report = extract_archive_with(
        &doc,
        &ExtractionSelection::Entries(vec![doc.entries[0].id]),
        &other.0,
        &replace(),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |p| {
            if p.bytes_written > 0 && !changed {
                fs::remove_file(&alias).unwrap();
                fs::hard_link(&odd, &alias).unwrap();
                changed = true;
            }
        },
    )
    .unwrap();
    assert!(changed);
    assert!(report.error.is_some());
    assert!(same_file::is_same_file(&alias, &odd).unwrap());
    assert_eq!(fs::read_dir(&other.0).unwrap().count(), 1);
}

#[test]
fn changes_during_copy_stop_publication_of_a_mixed_member() {
    use crate::archive::{ExtractionLimits, ExtractionSelection, extract_archive_with};
    let folder = Folder::new();
    let mut index = fixture("thin.a");
    index[136..146].copy_from_slice(b"524288    ");
    let archive = folder.write("thin.a", &index);
    let short = folder.write("short.txt", &vec![b'a'; 524288]);
    let doc = choose(&archive, &[("short.txt", &short)]);
    let destination = Folder::new();
    let existing = destination.write("short.txt", b"keep this");
    let mut replaced = false;
    let report = extract_archive_with(
        &doc,
        &ExtractionSelection::Entries(vec![doc.entries[0].id]),
        &destination.0,
        &replace(),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |p| {
            if p.bytes_written > 0 && !replaced {
                assert!(p.bytes_written < 524288);
                fs::write(&short, vec![b'b'; 524289]).unwrap();
                replaced = true;
            }
        },
    )
    .unwrap();
    assert!(replaced);
    assert!(
        matches!(report.error, Some(ArchiveError::SourceChanged)),
        "{:?}",
        report.error
    );
    assert!(fs::read(existing).unwrap() == b"keep this");
    assert_eq!(fs::read_dir(&destination.0).unwrap().count(), 1);
}

#[test]
fn multiple_readers_share_the_one_counted_sidecar_handle() {
    use crate::archive::{StreamLimits, begin_stream};
    let folder = Folder::new();
    let archive = folder.write("library", &fixture("thin.a"));
    let short = folder.write("short.txt", b"short\n");
    let doc = choose_with_handles(&archive, &[("short.txt", &short)], 1);
    let cancel = CancellationToken::new();
    let streams: Vec<_> = (0..4)
        .map(|_| {
            let mut stream = begin_stream(&doc, &StreamLimits::default(), &cancel).unwrap();
            let mut bytes = Vec::new();
            stream
                .copy_entry(doc.entries[0].id, &mut bytes, &mut |_| {})
                .unwrap();
            assert_eq!(bytes, b"short\n");
            stream
        })
        .collect();
    for stream in streams {
        stream.finish().unwrap();
    }
}
