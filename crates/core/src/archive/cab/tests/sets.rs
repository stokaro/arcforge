//! Cabinet sets: a missing, wrong or chosen cabinet, and the names a set
//! may give its cabinets.

use std::fs;
use std::path::Path;

use super::super::super::source::{
    OpenRequest, SidecarPolicy, SidecarReference, TraversalBudget, TraversalLimits,
};
use super::super::super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, FilenamePolicy, OpenFailure,
    builtin_registry, diagnose_open,
};
use super::build::{build, file, spec};
use super::fixtures::{Folder, fixture, open, write_set};

/// Open `path` with the files the user chose for some cabinet names.
fn open_choosing(path: &Path, chosen: &[(&str, &Path)]) -> Result<ArchiveSnapshot, ArchiveError> {
    let mut policy = SidecarPolicy::siblings_of(path);
    for (name, file) in chosen {
        policy.approve(
            &SidecarReference::Stored((*name).into()),
            file.to_path_buf(),
        );
    }
    let limits = ArchiveLimits::default();
    let cancel = CancellationToken::new();
    let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let filenames = FilenamePolicy::default();
    let mut request = OpenRequest::new(&filenames, &limits, &budget);
    request.sidecars = Some(&policy);
    builtin_registry().open_request(path, &request)
}

fn invalid(result: Result<ArchiveSnapshot, ArchiveError>) -> String {
    match result {
        Err(ArchiveError::InvalidArchive(reason)) => reason,
        other => panic!("not refused as invalid: {other:?}"),
    }
}

/// A missing cabinet is named, before or after the one opened, and the
/// diagnosis offers to choose it.
#[test]
fn a_missing_cabinet_is_named_and_can_be_chosen() {
    for (opened, missing) in [
        ("mszip-set1.cab", "mszip-set2.cab"),
        ("mszip-set3.cab", "mszip-set2.cab"),
        ("mszip-set2.cab", "mszip-set3.cab"),
    ] {
        let folder = Folder::new();
        write_set(&folder, "mszip-set");
        let moved = folder.0.join("elsewhere.bin");
        fs::rename(folder.0.join(missing), &moved).unwrap();
        let path = folder.0.join(opened);
        let error = open(&path).unwrap_err();
        let ArchiveError::MissingSidecar {
            kind, reference, ..
        } = &error
        else {
            panic!("{opened}: {error:?}");
        };
        assert_eq!(kind, "cabinet", "{opened}");
        assert_eq!(reference, missing, "{opened}");
        assert!(
            matches!(
                diagnose_open(&path, &error).failure,
                OpenFailure::MissingSidecar { .. }
            ),
            "{opened}"
        );
        let snapshot = open_choosing(&path, &[(missing, &moved)]).unwrap();
        assert_eq!(snapshot.entries.len(), 4, "{opened}");
        assert_eq!(snapshot.source_files().len(), 3, "{opened}");
    }
}

/// A cabinet of another set, out of its place or with another method in
/// its place is refused with its name; a chosen one can be chosen again.
#[test]
fn a_wrong_cabinet_is_refused_with_its_name() {
    for (other, problem) in [
        ("none-set2.cab", "belongs to another set"),
        ("mszip-set3.cab", "is cabinet 3 of its set"),
        ("lzx-set2.cab", "with LZX"),
    ] {
        let folder = Folder::new();
        write_set(&folder, "mszip-set");
        folder.write("mszip-set2.cab", &fixture(other));
        let reason = invalid(open(&folder.0.join("mszip-set1.cab")));
        assert!(reason.contains("mszip-set2.cab"), "{other}: {reason}");
        assert!(reason.contains(problem), "{other}: {reason}");

        let chosen = folder.write("chosen.bin", &fixture(other));
        fs::remove_file(folder.0.join("mszip-set2.cab")).unwrap();
        let result = open_choosing(
            &folder.0.join("mszip-set1.cab"),
            &[("mszip-set2.cab", &chosen)],
        );
        assert!(
            matches!(
                &result,
                Err(ArchiveError::SidecarDenied { selectable: true, reference, .. })
                    if reference == "mszip-set2.cab"
            ),
            "{other}: {result:?}"
        );
    }
}

/// The names a cabinet records for its neighbors go through the resolver:
/// one with a folder, a parent or a device name is refused by name, and a
/// cabinet that names itself is a cycle.
#[test]
fn neighbor_names_that_leave_the_folder_are_refused() {
    for next in [
        "../next.cab",
        "sub/next.cab",
        "/tmp/next.cab",
        "C:\\next.cab",
    ] {
        let folder = Folder::new();
        let mut first = spec(vec![file("a.txt", b"first")]);
        first.next = Some(next);
        let path = folder.write("first.cab", &build(&first));
        match open(&path) {
            Err(ArchiveError::SidecarDenied { reference, .. }) => {
                assert_eq!(reference, next);
            }
            other => panic!("{next}: {other:?}"),
        }
    }
    let folder = Folder::new();
    let mut looped = spec(vec![file("a.txt", b"first")]);
    looped.next = Some("self.cab");
    let path = folder.write("self.cab", &build(&looped));
    assert!(open(&path).is_err());
}

/// Write a stored folder of `data` across three cabinets, cut where
/// `pieces` say: each piece is the bytes a cabinet holds of a block and
/// the size it declares, 0 for one that goes on in the next cabinet.
fn write_cut_set(folder: &Folder, data: &[u8], pieces: [&[(usize, u16)]; 3]) {
    let names = ["s1.cab", "s2.cab", "s3.cab"];
    let mut at = 0;
    for (index, cabinet_pieces) in pieces.iter().enumerate() {
        let mut part = file("big.bin", b"");
        part.size = Some(data.len() as u32);
        part.offset = Some(0);
        part.folder = Some(match index {
            0 => 0xfffe,
            1 => 0xffff,
            _ => 0xfffd,
        });
        let mut cabinet = spec(vec![part]);
        cabinet.index = index as u16;
        cabinet.previous = (index > 0).then(|| names[index - 1]);
        cabinet.next = (index < 2).then(|| names[index + 1]);
        cabinet.blocks = Some(
            cabinet_pieces
                .iter()
                .map(|&(length, size)| {
                    let piece = data[at..at + length].to_vec();
                    at += length;
                    (piece, size)
                })
                .collect(),
        );
        folder.write(names[index], &build(&cabinet));
    }
}

/// A folder across three cabinets, with each of its two blocks cut where a
/// cabinet ends, reads as one, from any of the cabinets.
#[test]
fn blocks_cut_across_cabinets_are_joined() {
    let folder = Folder::new();
    let data: Vec<u8> = (0..40_000_u32).map(|at| (at % 251) as u8).collect();
    write_cut_set(
        &folder,
        &data,
        [
            &[(10_000, 0)],
            &[(22_768, 32_768), (3_000, 0)],
            &[(4_232, 7_232)],
        ],
    );
    for name in ["s1.cab", "s2.cab", "s3.cab"] {
        let snapshot = open(&folder.0.join(name)).unwrap();
        assert_eq!(snapshot.entries.len(), 1, "{name}");
        assert_eq!(snapshot.source_files().len(), 3, "{name}");
        let preview = super::super::super::preview_entry(
            &snapshot,
            0,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(preview.bytes, data, "{name}");
    }
}

/// Pieces of a block that add up to more than the block declares are
/// damage: reading fails with the cabinet's name, and returns no data.
#[test]
fn cut_blocks_that_do_not_add_up_are_damage() {
    let folder = Folder::new();
    let data: Vec<u8> = (0..40_000_u32).map(|at| (at % 251) as u8).collect();
    write_cut_set(
        &folder,
        &data,
        [
            &[(10_000, 0)],
            &[(22_768, 30_000), (3_000, 0)],
            &[(4_232, 7_232)],
        ],
    );
    let snapshot = open(&folder.0.join("s1.cab")).unwrap();
    let warning = &snapshot.entries[0].warnings[0];
    assert!(warning.contains("s2.cab"), "{warning}");
    let result = super::super::super::preview_entry(
        &snapshot,
        0,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    );
    assert!(
        matches!(&result, Err(ArchiveError::InvalidArchive(reason)) if reason.contains("s2.cab")),
        "{result:?}"
    );
}
