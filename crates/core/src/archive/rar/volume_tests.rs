//! RAR volume sets (#84): sets that RAR wrote, from rars's fixture set
//! (copied into `tests/fixtures/rars`, see its README), and sets rars
//! writes here, each copied into a private folder so a test can take a
//! volume away, swap two, cut one short or put another file in its place.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use rars::{ArchiveVersion, Builder};

use super::super::source::{
    OpenRequest, SidecarPolicy, SidecarReference, TraversalBudget, TraversalLimits,
};
use super::super::{
    ArchiveError, ArchiveLimits, ArchivePassword, ArchiveSnapshot, CancellationToken,
    ExtractionLimits, ExtractionSelection, ExtractionStatus, FilenamePolicy, IntegrityMode,
    OpenFailure, SkipReason, StreamLimits, TestReport, UnsupportedLayout, archive_properties,
    begin_stream, builtin_registry, diagnose_open, entry_properties, extract_archive,
    open_archive_with_password, preview_entry, test_archive,
};
use crate::archive::members::test_support::{leaves_out, leaves_out_what_a_test_finds};

use super::tests::{Scratch, fixture, hex_files, names, open, sha256};

/// Copy the fixture volumes `files` (paths under the fixture folder) into
/// `folder`, keeping their names, and return the copies in order.
fn copy_fixtures(folder: &Path, files: &[&str]) -> Vec<PathBuf> {
    files
        .iter()
        .map(|file| {
            let from = fixture(file);
            let to = folder.join(from.file_name().expect("a file name"));
            fs::copy(&from, &to).expect("copy a fixture volume");
            to
        })
        .collect()
}

/// Deterministic bytes that do not compress.
pub(super) fn noise(length: usize, seed: u32) -> Vec<u8> {
    let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect()
}

/// The members of the sets [`write_set`] makes: two small files, one file
/// that spans several volumes, and one more small file after it.
fn set_members() -> Vec<(String, Vec<u8>)> {
    vec![
        ("first.txt".into(), b"the first member\n".repeat(40)),
        ("second.bin".into(), noise(3_000, 2)),
        ("spans/large.bin".into(), noise(40_000, 3)),
        ("last.txt".into(), b"after the split member\n".repeat(30)),
    ]
}

/// Write `members` as a volume set of `volume` bytes per volume with rars,
/// named from `base` (such as `set.rar`) as rars names the parts for
/// `version`: `set.part01.rar`, … or `set.rar`, `set.r00`, ….
fn write_set(
    base: &Path,
    version: ArchiveVersion,
    volume: usize,
    members: &[(String, Vec<u8>)],
    configure: impl FnOnce(Builder) -> Builder,
) -> Vec<PathBuf> {
    let mut builder = configure(Builder::new(version).volume_size(Some(volume)));
    for (name, data) in members {
        builder
            .add_bytes(name.as_bytes().to_vec(), data.clone(), None, None)
            .expect("queue a member");
    }
    let volumes = builder.build_volumes(None).expect("write the volume set");
    assert!(volumes.len() >= 3, "{} volumes", volumes.len());
    let naming = rars::volume_name::VolumeNaming::of(version);
    volumes
        .iter()
        .enumerate()
        .map(|(index, bytes)| {
            let path = rars::volume_name::for_writing(base, naming, index, volumes.len())
                .expect("a name for the volume");
            fs::write(&path, bytes).expect("write a volume");
            path
        })
        .collect()
}

fn open_with(path: &Path, password: Option<&str>) -> Result<ArchiveSnapshot, ArchiveError> {
    let password = password.and_then(|text| ArchivePassword::new(text.into()));
    open_archive_with_password(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
        password.as_ref(),
    )
}

/// Open `path` with the files the user chose for some names.
fn open_choosing(path: &Path, chosen: &[(&str, &Path)]) -> Result<ArchiveSnapshot, ArchiveError> {
    let mut policy = SidecarPolicy::siblings_of(path);
    for (name, file) in chosen {
        policy.approve(
            &SidecarReference::Derived((*name).into()),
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

/// Every file's name and SHA-256, extracted to a new folder.
fn extracted(snapshot: &ArchiveSnapshot) -> Vec<(String, String)> {
    let scratch = Scratch::new();
    let destination = scratch.0.join("out");
    let report = extract_archive(
        snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .expect("extract the set");
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    let mut files = Vec::new();
    for entry in &snapshot.entries {
        let path = destination.join(&entry.name.display);
        if path.is_file() {
            files.push((
                entry.name.display.clone(),
                sha256(&fs::read(&path).expect("read an extracted file")),
            ));
        }
    }
    files
}

fn name(path: &Path) -> String {
    path.file_name()
        .expect("a file name")
        .to_string_lossy()
        .into_owned()
}

fn test_all(snapshot: &ArchiveSnapshot) -> TestReport {
    test_archive(
        snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .expect("test the set")
}

fn passed(report: &TestReport) -> bool {
    report.damaged == 0 && report.unverified == 0 && report.not_tested == 0 && report.verified > 0
}

fn expected(members: &[(String, Vec<u8>)]) -> Vec<(String, String)> {
    members
        .iter()
        .map(|(name, data)| (name.clone(), sha256(data)))
        .collect()
}

fn invalid(error: &ArchiveError) -> &str {
    match error {
        ArchiveError::InvalidArchive(reason) => reason,
        other => panic!("expected an invalid archive, got {other:?}"),
    }
}

#[test]
fn a_rar5_set_opens_from_any_volume_and_extracts_the_split_member() {
    let scratch = Scratch::new();
    let members = set_members();
    let volumes = write_set(
        &scratch.0.join("set.rar"),
        ArchiveVersion::Rar50,
        16 * 1024,
        &members,
        |builder| builder,
    );
    for volume in &volumes {
        let snapshot = open(volume).unwrap_or_else(|error| panic!("{volume:?}: {error:?}"));
        assert_eq!(
            names(&snapshot),
            ["first.txt", "second.bin", "spans/large.bin", "last.txt"],
            "{volume:?}"
        );
        assert_eq!(snapshot.entries[2].size, 40_000);
        assert!(
            snapshot
                .entries
                .iter()
                .all(|entry| entry.warnings.is_empty())
        );
        assert_eq!(extracted(&snapshot), expected(&members));
        let report = test_all(&snapshot);
        assert!(passed(&report), "{report:?}");
    }
    let snapshot = open(volumes.last().unwrap()).unwrap();
    let properties = archive_properties(
        &snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(properties.volume_count, Some(volumes.len() as u32));
    let detail = |label: &str| {
        properties
            .format_details
            .iter()
            .find(|detail| detail.label == label)
            .map(|detail| detail.value.clone())
            .unwrap_or_else(|| panic!("no {label} in {:?}", properties.format_details))
    };
    assert!(detail("Volume files").starts_with("1. set.part01.rar ("));
    assert_eq!(
        detail("Opened from"),
        format!(
            "volume {} ({})",
            volumes.len(),
            name(volumes.last().unwrap())
        )
    );
    let split = entry_properties(&snapshot, &snapshot.entries[2]);
    let place = split
        .format_details
        .iter()
        .find(|detail| detail.label == "Volumes")
        .expect("the split member names its volumes");
    assert!(place.value.starts_with("1 to ") || place.value.starts_with("2 to "));
    let preview = preview_entry(
        &snapshot,
        2,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(sha256(&preview.bytes), sha256(&members[2].1));
}

#[test]
fn sets_rar_wrote_open_in_each_naming_and_version() {
    let sets: &[&[&str]] = &[
        &[
            "rar50/multivol.part1.rar",
            "rar50/multivol.part2.rar",
            "rar50/multivol.part3.rar",
        ],
        &[
            "rar50/solid_multivol.part01.rar",
            "rar50/solid_multivol.part02.rar",
            "rar50/solid_multivol.part03.rar",
            "rar50/solid_multivol.part04.rar",
            "rar50/solid_multivol.part05.rar",
            "rar50/solid_multivol.part06.rar",
        ],
        &[
            "rar15_40/rar300/compressed_multivol_prng_rar300.rar",
            "rar15_40/rar300/compressed_multivol_prng_rar300.r00",
            "rar15_40/rar300/compressed_multivol_prng_rar300.r01",
            "rar15_40/rar300/compressed_multivol_prng_rar300.r02",
            "rar15_40/rar300/compressed_multivol_prng_rar300.r03",
        ],
        &[
            "rar15_40/rar300/multivol_newnaming_rar300.part01.rar",
            "rar15_40/rar300/multivol_newnaming_rar300.part02.rar",
        ],
        &[
            "rar13/MULTIVOL.RAR",
            "rar13/MULTIVOL.R00",
            "rar13/MULTIVOL.R01",
            "rar13/MULTIVOL.R02",
        ],
        // The checks a member continued across volumes gets must hold for
        // every set RAR wrote.
        &[
            "rar50/stored_multivol.part1.rar",
            "rar50/stored_multivol.part2.rar",
            "rar50/stored_multivol.part3.rar",
        ],
        &[
            "rar50/htb_multivol.part1.rar",
            "rar50/htb_multivol.part2.rar",
            "rar50/htb_multivol.part3.rar",
        ],
        &[
            "rar50/multivol_rev.part1.rar",
            "rar50/multivol_rev.part2.rar",
            "rar50/multivol_rev.part3.rar",
            "rar50/multivol_rev.part4.rar",
            "rar50/multivol_rev.part5.rar",
        ],
        &[
            "rar15_40/rar300/stored_multivol_rar300.rar",
            "rar15_40/rar300/stored_multivol_rar300.r00",
            "rar15_40/rar300/stored_multivol_rar300.r01",
            "rar15_40/rar300/stored_multivol_rar300.r02",
        ],
        &[
            "rar15_40/rar300/multivol_oldnaming_rar300.rar",
            "rar15_40/rar300/multivol_oldnaming_rar300.r00",
        ],
        &[
            "rar15_40/rar300/rev_newstyle.part1.rar",
            "rar15_40/rar300/rev_newstyle.part2.rar",
            "rar15_40/rar300/rev_newstyle.part3.rar",
            "rar15_40/rar300/rev_newstyle.part4.rar",
        ],
        &[
            "rar15_40/rar300/rev_oldstyle.part1.rar",
            "rar15_40/rar300/rev_oldstyle.part2.rar",
            "rar15_40/rar300/rev_oldstyle.part3.rar",
            "rar15_40/rar300/rev_oldstyle.part4.rar",
        ],
    ];
    for set in sets {
        let scratch = Scratch::new();
        let volumes = copy_fixtures(&scratch.0, set);
        let from_first = open(&volumes[0]).unwrap_or_else(|error| panic!("{set:?}: {error:?}"));
        let files = extracted(&from_first);
        assert!(!files.is_empty(), "{set:?}");
        let from_last = open(volumes.last().unwrap()).unwrap();
        assert_eq!(names(&from_first), names(&from_last), "{set:?}");
        assert_eq!(extracted(&from_last), files, "{set:?}");
        let report = test_all(&from_last);
        assert!(passed(&report), "{set:?}: {report:?}");
    }
}

#[test]
fn an_old_style_set_written_by_rars_opens_from_a_later_volume() {
    let scratch = Scratch::new();
    let members = set_members();
    let volumes = write_set(
        &scratch.0.join("old.rar"),
        ArchiveVersion::Rar29,
        16 * 1024,
        &members,
        |builder| builder,
    );
    assert!(volumes[1].ends_with("old.r00"));
    let snapshot = open(&volumes[2]).unwrap();
    assert_eq!(extracted(&snapshot), expected(&members));
}

#[test]
fn a_missing_volume_is_named_and_can_be_chosen() {
    let scratch = Scratch::new();
    let members = set_members();
    let volumes = write_set(
        &scratch.0.join("set.rar"),
        ArchiveVersion::Rar50,
        16 * 1024,
        &members,
        |builder| builder,
    );
    let elsewhere = scratch.0.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let moved = elsewhere.join("renamed-part.bin");
    fs::rename(&volumes[1], &moved).unwrap();
    let error = open(&volumes[0]).unwrap_err();
    match &error {
        ArchiveError::MissingSidecar {
            kind, reference, ..
        } => {
            assert_eq!(kind, "volume 2");
            assert_eq!(reference, &name(&volumes[1]));
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        diagnose_open(&volumes[0], &error).failure,
        OpenFailure::MissingSidecar { .. }
    ));
    // The user chooses the file for that name.
    let snapshot = open_choosing(&volumes[0], &[(&name(&volumes[1]), &moved)]).unwrap();
    assert_eq!(extracted(&snapshot), expected(&members));
}

/// A volume the user chose is used before a wrong file beside the archive
/// under its name, and a chosen file that is not the volume the set needs
/// is a refused choice the user can make again, for a later volume and for
/// the first one (#84 review).
#[test]
fn a_chosen_volume_wins_over_a_wrong_file_beside_and_a_wrong_choice_is_refused() {
    let scratch = Scratch::new();
    let members = set_members();
    let volumes = write_set(
        &scratch.0.join("set.rar"),
        ArchiveVersion::Rar50,
        16 * 1024,
        &members,
        |builder| builder,
    );
    let other = scratch.0.join("other");
    fs::create_dir(&other).unwrap();
    // Another set of the same layout whose split member has another name.
    let mut other_members = set_members();
    other_members[2].0 = "spans/other.bin".into();
    let others = write_set(
        &other.join("set.rar"),
        ArchiveVersion::Rar50,
        16 * 1024,
        &other_members,
        |builder| builder,
    );
    let elsewhere = scratch.0.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let moved = elsewhere.join("right-part.bin");
    fs::rename(&volumes[1], &moved).unwrap();
    // Another set's second volume sits beside the archive under the name.
    fs::copy(&others[1], &volumes[1]).unwrap();
    let second = name(&volumes[1]);
    assert!(open(&volumes[0]).is_err());
    let snapshot = open_choosing(&volumes[0], &[(&second, &moved)]).unwrap();
    assert_eq!(extracted(&snapshot), expected(&members));
    let refused = |error: ArchiveError, kind: &str| match error {
        ArchiveError::SidecarDenied {
            kind: denied,
            selectable,
            reason,
            ..
        } => {
            assert_eq!(denied, kind);
            assert!(selectable);
            assert!(reason.contains("the chosen file"), "{reason}");
        }
        other => panic!("{other:?}"),
    };
    // A wrong choice for that name.
    fs::remove_file(&volumes[1]).unwrap();
    refused(
        open_choosing(&volumes[0], &[(&second, &others[1])]).unwrap_err(),
        "volume 2",
    );
    // A wrong choice for the first volume, opened from the last one.
    fs::rename(&moved, &volumes[1]).unwrap();
    let first_moved = elsewhere.join("first.bin");
    fs::rename(&volumes[0], &first_moved).unwrap();
    let first = name(&volumes[0]);
    let last = volumes.last().unwrap();
    refused(
        open_choosing(last, &[(&first, &others[0])]).unwrap_err(),
        "volume 1",
    );
    let snapshot = open_choosing(last, &[(&first, &first_moved)]).unwrap();
    assert_eq!(extracted(&snapshot), expected(&members));
}

/// A volume opened again for a read after the open takes a place in the
/// open's count of handles, so the bound on files held open holds for the
/// document's whole life, not only while it opens.
#[test]
fn volumes_opened_again_count_among_the_open_s_handles() {
    let scratch = Scratch::new();
    let members = set_members();
    let volumes = write_set(
        &scratch.0.join("set.rar"),
        ArchiveVersion::Rar50,
        16 * 1024,
        &members,
        |builder| builder,
    );
    let mut policy = SidecarPolicy::siblings_of(&volumes[0]);
    policy.max_open_handles = 2;
    let limits = ArchiveLimits::default();
    let cancel = CancellationToken::new();
    let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let filenames = FilenamePolicy::default();
    let mut request = OpenRequest::new(&filenames, &limits, &budget);
    request.sidecars = Some(&policy);
    let snapshot = builtin_registry()
        .open_request(&volumes[0], &request)
        .unwrap();
    assert!(budget.open_file_handles() <= 2);
    // Reading every volume closes the ones used longest ago and opens them
    // again, each under the open's bound.
    assert_eq!(extracted(&snapshot), expected(&members));
    let held = budget.open_file_handles();
    assert!((1..=2).contains(&held), "{held} handles counted");
    drop(snapshot);
    // A dropped stream's producer is canceled and left to end by itself
    // (#564); it closes its volumes, and gives back their places, when it
    // does.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while budget.open_file_handles() != 0 && std::time::Instant::now() < deadline {
        std::thread::yield_now();
    }
    assert_eq!(budget.open_file_handles(), 0);
}

/// The status of the volumes can change after the open, as when the system
/// notes in them that the user opened them. Volumes that were closed and are
/// opened again while they are read still match their seals (#1054).
#[test]
fn volumes_with_a_changed_status_are_opened_again() {
    let scratch = Scratch::new();
    let members = set_members();
    let volumes = write_set(
        &scratch.0.join("set.rar"),
        ArchiveVersion::Rar50,
        16 * 1024,
        &members,
        |builder| builder,
    );
    let mut policy = SidecarPolicy::siblings_of(&volumes[0]);
    policy.max_open_handles = 2;
    let limits = ArchiveLimits::default();
    let cancel = CancellationToken::new();
    let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let filenames = FilenamePolicy::default();
    let mut request = OpenRequest::new(&filenames, &limits, &budget);
    request.sidecars = Some(&policy);
    let snapshot = builtin_registry()
        .open_request(&volumes[0], &request)
        .unwrap();
    assert!(volumes.len() > 2, "{} volumes", volumes.len());
    for (_, change) in crate::archive::source::status_changes() {
        for volume in &volumes {
            change(volume);
        }
        assert_eq!(extracted(&snapshot), expected(&members));
    }
}

#[test]
fn a_missing_first_volume_is_asked_for_by_its_name() {
    let scratch = Scratch::new();
    let volumes = write_set(
        &scratch.0.join("set.rar"),
        ArchiveVersion::Rar50,
        16 * 1024,
        &set_members(),
        |builder| builder,
    );
    fs::remove_file(&volumes[0]).unwrap();
    let error = open(&volumes[2]).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::MissingSidecar { kind, reference, .. }
            if kind == "volume 1" && *reference == name(&volumes[0])),
        "{error:?}"
    );
}

#[test]
fn a_missing_last_volume_fails_naming_it() {
    let scratch = Scratch::new();
    let volumes = write_set(
        &scratch.0.join("set.rar"),
        ArchiveVersion::Rar50,
        16 * 1024,
        &set_members(),
        |builder| builder,
    );
    let last = volumes.len();
    fs::remove_file(&volumes[last - 1]).unwrap();
    let error = open(&volumes[0]).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::MissingSidecar { kind, .. } if *kind == format!("volume {last}")),
        "{error:?}"
    );
}

#[test]
fn swapped_volumes_fail_before_any_payload_naming_the_volume() {
    let scratch = Scratch::new();
    let volumes = write_set(
        &scratch.0.join("set.rar"),
        ArchiveVersion::Rar50,
        16 * 1024,
        &set_members(),
        |builder| builder,
    );
    let swap = scratch.0.join("swap");
    fs::rename(&volumes[1], &swap).unwrap();
    fs::rename(&volumes[2], &volumes[1]).unwrap();
    fs::rename(&swap, &volumes[2]).unwrap();
    let error = open(&volumes[0]).unwrap_err();
    let reason = invalid(&error);
    assert!(
        reason.starts_with(&format!("volume 2 (“{}”)", name(&volumes[1]))),
        "{reason}"
    );
    assert!(reason.contains("out of order"), "{reason}");
}

#[test]
fn a_volume_given_twice_fails_naming_it() {
    let scratch = Scratch::new();
    let volumes = write_set(
        &scratch.0.join("set.rar"),
        ArchiveVersion::Rar50,
        16 * 1024,
        &set_members(),
        |builder| builder,
    );
    fs::copy(&volumes[1], &volumes[2]).unwrap();
    let error = open(&volumes[0]).unwrap_err();
    let reason = invalid(&error);
    assert!(
        reason.starts_with(&format!("volume 3 (“{}”)", name(&volumes[2]))),
        "{reason}"
    );
}

#[test]
fn a_hard_link_to_an_earlier_volume_is_refused_as_a_cycle() {
    let scratch = Scratch::new();
    let volumes = write_set(
        &scratch.0.join("set.rar"),
        ArchiveVersion::Rar50,
        16 * 1024,
        &set_members(),
        |builder| builder,
    );
    fs::remove_file(&volumes[2]).unwrap();
    fs::hard_link(&volumes[0], &volumes[2]).unwrap();
    let error = open(&volumes[0]).unwrap_err();
    assert!(
        matches!(
            &error,
            ArchiveError::SidecarDenied { .. } | ArchiveError::InvalidArchive(_)
        ),
        "{error:?}"
    );
}

#[test]
fn a_volume_cut_short_fails_naming_it() {
    let scratch = Scratch::new();
    let volumes = write_set(
        &scratch.0.join("set.rar"),
        ArchiveVersion::Rar50,
        16 * 1024,
        &set_members(),
        |builder| builder,
    );
    let bytes = fs::read(&volumes[1]).unwrap();
    fs::write(&volumes[1], &bytes[..bytes.len() - 100]).unwrap();
    let error = open(&volumes[0]).unwrap_err();
    let reason = invalid(&error);
    assert!(
        reason.starts_with(&format!("volume 2 (“{}”)", name(&volumes[1]))),
        "{reason}"
    );
}

/// Where the header of the member named `member` starts in `volume`.
fn header_offset(volume: &[u8], member: &[u8]) -> usize {
    match rars::ArchiveReader::read(volume).unwrap() {
        rars::Archive::Rar15To40(inner) => inner
            .blocks
            .iter()
            .find_map(|block| match block {
                rars::rar15_40::Block::File(header) if header.name == member => {
                    Some(header.block.offset)
                }
                _ => None,
            })
            .unwrap(),
        rars::Archive::Rar50Plus(inner) => inner
            .blocks
            .iter()
            .find_map(|block| match block {
                rars::rar50::Block::File(header) if header.name == member => {
                    Some(header.block.offset)
                }
                _ => None,
            })
            .unwrap(),
        _ => unreachable!("rars writes RAR 1.5 and later"),
    }
}

/// A last volume cut just before a member's header still parses, but it
/// has no end header, which every volume before it has: the files after
/// the cut would be lost without a word, so the volume is named as cut
/// short.
#[test]
fn a_last_volume_cut_at_a_header_fails_naming_it() {
    for version in [ArchiveVersion::Rar29, ArchiveVersion::Rar50] {
        let scratch = Scratch::new();
        let volumes = write_set(
            &scratch.0.join("set.rar"),
            version,
            16 * 1024,
            &set_members(),
            |builder| builder,
        );
        let last = volumes.last().unwrap();
        let bytes = fs::read(last).unwrap();
        fs::write(last, &bytes[..header_offset(&bytes, b"last.txt")]).unwrap();
        for opened in [&volumes[0], last] {
            let error = open(opened).expect_err("the last file is cut off");
            let reason = invalid(&error);
            assert!(
                reason.starts_with(&format!("volume {} (“{}”)", volumes.len(), name(last))),
                "{version:?}: {reason}"
            );
            assert!(reason.contains("cut short"), "{version:?}: {reason}");
        }
    }
}

#[test]
fn a_volume_of_another_set_fails_naming_it() {
    let scratch = Scratch::new();
    let volumes = write_set(
        &scratch.0.join("set.rar"),
        ArchiveVersion::Rar50,
        16 * 1024,
        &set_members(),
        |builder| builder,
    );
    let other = scratch.0.join("other");
    fs::create_dir(&other).unwrap();
    let mut different = set_members();
    different[2].1 = noise(40_000, 9);
    let others = write_set(
        &other.join("set.rar"),
        ArchiveVersion::Rar50,
        16 * 1024,
        &different,
        |builder| builder.solid(true),
    );
    fs::copy(&others[1], &volumes[1]).unwrap();
    let error = open(&volumes[0]).unwrap_err();
    let reason = invalid(&error);
    assert!(
        reason.starts_with(&format!("volume 2 (“{}”)", name(&volumes[1]))),
        "{reason}"
    );
}

/// A set of one stored member, written with the given time and mode, as
/// another archive made from a file of the same name could be.
fn one_member_set(
    base: &Path,
    version: ArchiveVersion,
    data: &[u8],
    seconds: i64,
    mode: u32,
) -> Vec<PathBuf> {
    let mut builder = Builder::new(version)
        .store(true)
        .volume_size(Some(16 * 1024));
    builder
        .add_bytes(
            b"big.bin".to_vec(),
            data.to_vec(),
            Some(rars::Timestamp::from_unix_seconds(seconds)),
            Some(mode),
        )
        .unwrap();
    let volumes = builder.build_volumes(None).unwrap();
    assert!(volumes.len() >= 3, "{} volumes", volumes.len());
    let naming = rars::volume_name::VolumeNaming::of(version);
    volumes
        .iter()
        .enumerate()
        .map(|(index, bytes)| {
            let path = rars::volume_name::for_writing(base, naming, index, volumes.len()).unwrap();
            fs::write(&path, bytes).unwrap();
            path
        })
        .collect()
}

/// A volume of another set made from a file of the same name and size is
/// refused before anything is decoded: every part's header repeats the
/// member's size, time and attributes, and they differ.
#[test]
fn a_volume_of_a_set_with_the_same_names_and_sizes_fails_before_decoding() {
    for version in [ArchiveVersion::Rar50, ArchiveVersion::Rar29] {
        let data = noise(40_000, 1);
        let cases: [(&str, Vec<u8>, i64, u32); 3] = [
            ("modification time", noise(40_000, 2), 1_700_000_100, 0o644),
            ("attributes", noise(40_000, 2), 1_700_000_000, 0o600),
            ("size", noise(40_002, 2), 1_700_000_000, 0o644),
        ];
        for (what, other_data, seconds, mode) in cases {
            let scratch = Scratch::new();
            let volumes = one_member_set(
                &scratch.0.join("set.rar"),
                version,
                &data,
                1_700_000_000,
                0o644,
            );
            let elsewhere = scratch.0.join("other");
            fs::create_dir(&elsewhere).unwrap();
            let others = one_member_set(
                &elsewhere.join("set.rar"),
                version,
                &other_data,
                seconds,
                mode,
            );
            fs::copy(&others[1], &volumes[1]).unwrap();
            let error = open(&volumes[0]).expect_err(what);
            let reason = invalid(&error);
            assert!(
                reason.starts_with(&format!("volume 2 (“{}”)", name(&volumes[1]))),
                "{version:?} {what}: {reason}"
            );
            assert!(reason.contains(what), "{version:?} {what}: {reason}");
        }
    }
}

/// When a volume of another set repeats every fact of the member it
/// continues, only the data can tell, and the CRC fails. Extraction then
/// leaves the file out, as for a damaged single archive.
#[test]
fn a_member_whose_volumes_differ_only_in_data_is_left_out() {
    let scratch = Scratch::new();
    let volumes = one_member_set(
        &scratch.0.join("set.rar"),
        ArchiveVersion::Rar50,
        &noise(40_000, 1),
        1_700_000_000,
        0o644,
    );
    let elsewhere = scratch.0.join("other");
    fs::create_dir(&elsewhere).unwrap();
    let others = one_member_set(
        &elsewhere.join("set.rar"),
        ArchiveVersion::Rar50,
        &noise(40_000, 2),
        1_700_000_000,
        0o644,
    );
    fs::copy(&others[1], &volumes[1]).unwrap();
    let snapshot = open(&volumes[0]).unwrap();
    let destination = scratch.0.join("out");
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .expect("a report of what was written");
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    assert_eq!(
        (report.files_written, report.unread()),
        (0, 1),
        "{report:?}"
    );
    assert_eq!(report.skipped[0].path, "big.bin");
    assert_eq!(report.skipped[0].reason, SkipReason::Damaged);
    assert!(report.incomplete.is_none() && !report.crc32_verified);
    assert!(!destination.join("big.bin").exists());
}

/// The parts of a damaged file are in several volumes, and the volumes list
/// it as one file each.
#[test]
fn a_damaged_file_in_several_volumes_is_left_out_alone() {
    for (version, solid) in [
        (ArchiveVersion::Rar29, false),
        (ArchiveVersion::Rar50, false),
        (ArchiveVersion::Rar50, true),
    ] {
        let scratch = Scratch::new();
        let volumes = write_set(
            &scratch.0.join("set.rar"),
            version,
            16 * 1024,
            &set_members(),
            |builder| builder.solid(solid),
        );
        // In the first volume are two files before it.
        for volume in &volumes[..3] {
            let bytes = fs::read(volume).unwrap();
            let mut changed = bytes.clone();
            changed[bytes.len() - 2_000] ^= 1;
            fs::write(volume, changed).unwrap();
            let snapshot = open(&volumes[0]).unwrap();
            leaves_out(&snapshot, &[2]);
            leaves_out_what_a_test_finds(&snapshot);
            fs::write(volume, bytes).unwrap();
        }
    }
}

#[test]
fn a_volume_replaced_after_opening_is_noticed_before_its_bytes_are_used() {
    let scratch = Scratch::new();
    let members = set_members();
    let volumes = write_set(
        &scratch.0.join("set.rar"),
        ArchiveVersion::Rar50,
        16 * 1024,
        &members,
        |builder| builder,
    );
    let snapshot = open(&volumes[0]).unwrap();
    let other = scratch.0.join("other");
    fs::create_dir(&other).unwrap();
    let mut different = members.clone();
    different[2].1 = noise(40_000, 9);
    let others = write_set(
        &other.join("set.rar"),
        ArchiveVersion::Rar50,
        16 * 1024,
        &different,
        |builder| builder,
    );
    fs::remove_file(&volumes[1]).unwrap();
    fs::copy(&others[1], &volumes[1]).unwrap();
    let destination = scratch.0.join("out");
    let result = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    );
    match result {
        Err(ArchiveError::SourceChanged) => {}
        Ok(report) => assert_ne!(report.status, ExtractionStatus::Completed, "{report:?}"),
        Err(other) => panic!("{other:?}"),
    }
    assert!(!destination.join("spans/large.bin").exists());
}

#[test]
fn an_encrypted_set_opens_with_the_session_password() {
    let scratch = Scratch::new();
    let members = set_members();
    let volumes = write_set(
        &scratch.0.join("secret.rar"),
        ArchiveVersion::Rar50,
        16 * 1024,
        &members,
        |builder| {
            builder
                .password(Some(b"volumes".to_vec()))
                .header_encryption(true)
        },
    );
    let error = open(&volumes[1]).unwrap_err();
    assert!(
        matches!(error, ArchiveError::PasswordRequired { .. }),
        "{error:?}"
    );
    let snapshot = open_with(&volumes[1], Some("volumes")).unwrap();
    assert_eq!(extracted(&snapshot), expected(&members));
}

#[test]
fn a_solid_set_extracts_one_member_from_the_last_volume() {
    let scratch = Scratch::new();
    let members = set_members();
    let volumes = write_set(
        &scratch.0.join("solid.rar"),
        ArchiveVersion::Rar50,
        16 * 1024,
        &members,
        |builder| builder.solid(true),
    );
    let snapshot = open(&volumes[volumes.len() - 1]).unwrap();
    let destination = scratch.0.join("out");
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::Entries(vec![3]),
        &destination,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    assert_eq!(
        sha256(&fs::read(destination.join("last.txt")).unwrap()),
        sha256(&members[3].1)
    );
    assert!(!destination.join("first.txt").exists());
}

/// The files a solid set decodes to reach a later one are counted before
/// the later one's own bytes, as in a single solid archive; a set that is
/// not solid passes over them without decoding (#564).
#[test]
fn a_solid_set_counts_the_files_decoded_before_the_one_asked_for() {
    let members = set_members();
    let before: u64 = members[..3].iter().map(|(_, data)| data.len() as u64).sum();
    for (version, solid) in [
        (ArchiveVersion::Rar50, true),
        (ArchiveVersion::Rar29, true),
        (ArchiveVersion::Rar50, false),
    ] {
        let scratch = Scratch::new();
        let volumes = write_set(
            &scratch.0.join("set.rar"),
            version,
            16 * 1024,
            &members,
            |builder| builder.solid(solid),
        );
        let snapshot = open(&volumes[0]).unwrap();
        let cancel = CancellationToken::new();
        let mut stream = begin_stream(&snapshot, &StreamLimits::user_started(), &cancel).unwrap();
        let mut reports = Vec::new();
        let mut written = Vec::new();
        stream
            .copy_entry(3, &mut written, &mut |progress| {
                reports.push((progress.bytes_discarded, progress.entry_bytes_written));
            })
            .unwrap();
        assert_eq!(written, members[3].1, "{version:?}, solid {solid}");
        let expected = if solid { before } else { 0 };
        assert_eq!(
            reports.last(),
            Some(&(expected, written.len() as u64)),
            "{version:?}, solid {solid}: {reports:?}"
        );
        assert_eq!(
            reports
                .iter()
                .any(|&(discarded, own)| discarded > 0 && own == 0),
            solid,
            "{version:?}, solid {solid}: {reports:?}"
        );
        assert_eq!(stream.finish().unwrap().bytes_discarded, expected);
    }
}

#[test]
fn first_volume_names_cover_widths_and_self_extracting_volumes() {
    let names = |name: &str| {
        super::volumes::first_volume_names(Path::new(name))
            .into_iter()
            .map(|name| name.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names("set.part3.rar"),
        [
            "set.part1.rar",
            "set.part1.exe",
            "set.part1.sfx",
            "set.part1.RAR",
            "set.part1.EXE",
            "set.part1.SFX"
        ]
    );
    assert_eq!(
        names("set.part03.rar")[..3],
        ["set.part01.rar", "set.part01.exe", "set.part01.sfx"]
    );
    // A set past nine volumes may have started as part1 or part01.
    let wide = names("set.part12.rar");
    assert!(wide.contains(&"set.part01.rar".to_owned()), "{wide:?}");
    assert!(wide.contains(&"set.part1.rar".to_owned()), "{wide:?}");
    assert_eq!(names("old.r04")[..3], ["old.rar", "old.exe", "old.sfx"]);
    // The opened volume's case first, then the other.
    assert_eq!(
        names("OLD.R04"),
        [
            "OLD.RAR", "OLD.EXE", "OLD.SFX", "OLD.rar", "OLD.exe", "OLD.sfx"
        ]
    );
}

/// A set's archive bytes are every volume's, not the opened volume's
/// (#84), and a test reads them all: it has no read allowance of its own
/// (#543).
#[test]
fn a_set_counts_every_volume_and_a_test_reads_them_all() {
    use super::super::{IntegrityMode, TestOutcome, test_archive};
    let scratch = Scratch::new();
    let volumes = write_set(
        &scratch.0.join("set.rar"),
        ArchiveVersion::Rar50,
        16 * 1024,
        &set_members(),
        |builder| builder,
    );
    let total: u64 = volumes
        .iter()
        .map(|volume| fs::metadata(volume).unwrap().len())
        .sum();
    let last = volumes.last().unwrap();
    let snapshot = open(last).unwrap();
    assert_eq!(snapshot.archive_bytes(), total);
    assert!(total > fs::metadata(last).unwrap().len());
    let report = test_archive(
        &snapshot,
        &std::collections::BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.outcome, TestOutcome::Verified, "{report:?}");
    assert!(report.bytes_read >= total - fs::metadata(last).unwrap().len());
}

/// A set whose volumes differ in the case of their extension, as one
/// copied between systems can, opens from any volume on a file system that
/// tells the cases apart (#84).
#[test]
fn volumes_named_in_another_case_are_found() {
    let scratch = Scratch::new();
    let copies = copy_fixtures(
        &scratch.0,
        &[
            "rar50/multivol.part1.rar",
            "rar50/multivol.part2.rar",
            "rar50/multivol.part3.rar",
        ],
    );
    let renamed: Vec<PathBuf> = ["Set.part1.rar", "Set.part2.RAR", "Set.part3.RAR"]
        .iter()
        .zip(&copies)
        .map(|(name, copy)| {
            let to = scratch.0.join(name);
            fs::rename(copy, &to).unwrap();
            to
        })
        .collect();
    for volume in &renamed {
        let snapshot = open(volume).unwrap_or_else(|error| panic!("{volume:?}: {error}"));
        assert!(passed(&test_all(&snapshot)), "{volume:?}");
    }
}

/// A file under a name the first volume may have that is not a first
/// volume of the set, such as a whole archive `name.rar` beside the set's
/// self-extracting first volume `name.exe`, is passed over for the next
/// name, and stays out of the set (#84).
#[test]
fn an_unrelated_file_under_a_first_volume_name_is_passed_over() {
    for (set, unrelated, first) in [
        (
            [
                "rar15_40/rar300/stored_multivol_rar300.rar",
                "rar15_40/rar300/stored_multivol_rar300.r00",
                "rar15_40/rar300/stored_multivol_rar300.r01",
                "rar15_40/rar300/stored_multivol_rar300.r02",
            ]
            .as_slice(),
            "rar15_40/rar300/compressed_text_rar300.rar",
            "stored_multivol_rar300.exe",
        ),
        (
            [
                "rar50/multivol.part1.rar",
                "rar50/multivol.part2.rar",
                "rar50/multivol.part3.rar",
            ]
            .as_slice(),
            "rar50/multifile.rar",
            "multivol.part1.exe",
        ),
    ] {
        let scratch = Scratch::new();
        let volumes = copy_fixtures(&scratch.0, set);
        // The set's first volume becomes its self-extracting name, and an
        // unrelated whole archive takes the plain name.
        let plain = volumes[0].clone();
        fs::rename(&plain, scratch.0.join(first)).unwrap();
        fs::copy(fixture(unrelated), &plain).unwrap();
        let last = volumes.last().unwrap();
        let snapshot = open(last).unwrap_or_else(|error| panic!("{first}: {error}"));
        assert!(passed(&test_all(&snapshot)), "{first}");
        let properties = archive_properties(
            &snapshot,
            &BTreeSet::new(),
            &BTreeSet::new(),
            &CancellationToken::new(),
        )
        .unwrap();
        let files = properties
            .format_details
            .iter()
            .find(|detail| detail.label == "Volume files")
            .map(|detail| detail.value.clone())
            .unwrap_or_default();
        assert!(files.starts_with(&format!("1. {first} (")), "{files}");
        assert_eq!(properties.volume_count, Some(set.len() as u32), "{first}");
        // The unrelated file is not part of the set: changing it changes
        // nothing for the open set.
        fs::write(&plain, b"changed").unwrap();
        assert!(passed(&test_all(&snapshot)), "{first} after the change");
    }
}

/// A change made to a copied set: its volumes and the scratch folder.
type Damage = fn(&[PathBuf], &Path);

#[test]
fn rar4_sets_fail_on_a_swapped_duplicated_or_cut_volume() {
    let damage: [(&str, Damage); 3] = [
        ("swapped", |volumes, scratch| {
            let swap = scratch.join("swap");
            fs::rename(&volumes[1], &swap).unwrap();
            fs::rename(&volumes[2], &volumes[1]).unwrap();
            fs::rename(&swap, &volumes[2]).unwrap();
        }),
        ("duplicated", |volumes, _| {
            fs::copy(&volumes[1], &volumes[2]).unwrap();
        }),
        ("cut short", |volumes, _| {
            let bytes = fs::read(&volumes[1]).unwrap();
            fs::write(&volumes[1], &bytes[..bytes.len() - 64]).unwrap();
        }),
    ];
    for (what, damage) in damage {
        let scratch = Scratch::new();
        let volumes = write_set(
            &scratch.0.join("old.rar"),
            ArchiveVersion::Rar29,
            16 * 1024,
            &set_members(),
            |builder| builder,
        );
        damage(&volumes, &scratch.0);
        let error = open(&volumes[0]).expect_err(what);
        let reason = invalid(&error);
        assert!(
            reason.starts_with("volume 2 ") || reason.starts_with("volume 3 "),
            "{what}: {reason}"
        );
    }
}

/// Old-style names (`.rar`, `.r00`, `.r01`...) are found the same way: a
/// missing middle or first volume is named, and the chosen file opens.
#[test]
fn rar4_sets_name_a_missing_volume_and_open_with_the_chosen_file() {
    let scratch = Scratch::new();
    let members = set_members();
    let volumes = write_set(
        &scratch.0.join("old.rar"),
        ArchiveVersion::Rar29,
        16 * 1024,
        &members,
        |builder| builder,
    );
    assert_eq!(name(&volumes[1]), "old.r00");
    let elsewhere = scratch.0.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let moved = elsewhere.join("second.bin");
    fs::rename(&volumes[1], &moved).unwrap();
    let error = open(&volumes[2]).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::MissingSidecar { kind, reference, .. }
            if kind == "volume 2" && *reference == "old.r00"),
        "{error:?}"
    );
    let snapshot = open_choosing(&volumes[2], &[("old.r00", &moved)]).unwrap();
    assert_eq!(extracted(&snapshot), expected(&members));

    fs::rename(&moved, &volumes[1]).unwrap();
    fs::rename(&volumes[0], elsewhere.join("first.bin")).unwrap();
    let error = open(&volumes[1]).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::MissingSidecar { kind, reference, .. }
            if kind == "volume 1" && *reference == "old.rar"),
        "{error:?}"
    );
}

/// Volumes whose names are not UTF-8, as Linux allows: a set rars wrote
/// opens from a later volume, a missing volume is named as the file system
/// has it and a file chosen for that name is used, in both namings; a set
/// ArcForge writes reports each volume's native name (#84).
#[cfg(target_os = "linux")]
#[test]
fn volumes_whose_names_are_not_utf8_open_and_are_named_natively() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt as _;

    let members = set_members();
    for (version, base, second) in [
        (
            ArchiveVersion::Rar50,
            &b"set-\xff.rar"[..],
            &b"set-\xff.part02.rar"[..],
        ),
        (
            ArchiveVersion::Rar29,
            &b"old-\xfe.rar"[..],
            &b"old-\xfe.r00"[..],
        ),
    ] {
        let scratch = Scratch::new();
        let volumes = write_set(
            &scratch.0.join(OsStr::from_bytes(base)),
            version,
            16 * 1024,
            &members,
            |builder| builder,
        );
        assert_eq!(volumes[1].file_name().unwrap().as_bytes(), second);
        let case = format!("{version:?}");
        let snapshot = open(volumes.last().unwrap()).unwrap_or_else(|e| panic!("{case}: {e}"));
        assert_eq!(extracted(&snapshot), expected(&members), "{case}");
        drop(snapshot);

        let moved = scratch.0.join("moved.bin");
        fs::rename(&volumes[1], &moved).unwrap();
        let error = open(&volumes[0]).unwrap_err();
        let ArchiveError::MissingSidecar {
            kind,
            reference,
            native,
            ..
        } = &error
        else {
            panic!("{case}: {error:?}");
        };
        assert_eq!(kind, "volume 2", "{case}");
        assert_eq!(native.as_bytes(), second, "{case}");
        assert_eq!(
            reference,
            &OsStr::from_bytes(second).to_string_lossy(),
            "{case}"
        );
        let OpenFailure::MissingSidecar {
            native: diagnosed, ..
        } = diagnose_open(&volumes[0], &error).failure
        else {
            panic!("{case}: {error:?}");
        };
        assert_eq!(&diagnosed, &**native, "{case}");

        let mut policy = SidecarPolicy::siblings_of(&volumes[0]);
        policy.approve(&SidecarReference::Derived(diagnosed), moved);
        let limits = ArchiveLimits::default();
        let cancel = CancellationToken::new();
        let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
        let filenames = FilenamePolicy::default();
        let mut request = OpenRequest::new(&filenames, &limits, &budget);
        request.sidecars = Some(&policy);
        let snapshot = builtin_registry()
            .open_request(&volumes[0], &request)
            .unwrap_or_else(|e| panic!("{case} chosen: {e}"));
        assert_eq!(extracted(&snapshot), expected(&members), "{case}");
    }

    let scratch = Scratch::new();
    let (created, files) = create_set(
        &scratch.0.join(OsStr::from_bytes(b"Backup-\xfd.rar")),
        super::RarVersion::Rar5,
        4 * 1024,
        None,
        &CancellationToken::new(),
        &mut |_| {},
    );
    let created = created.expect("create the set");
    assert!(created.report.volumes.len() >= 3);
    for (index, volume) in created.report.volumes.iter().enumerate() {
        let mut name = b"Backup-\xfd.part".to_vec();
        name.extend_from_slice(format!("{:02}.rar", index + 1).as_bytes());
        assert_eq!(volume, &scratch.0.join(OsStr::from_bytes(&name)));
        assert!(volume.is_file(), "{}", volume.display());
    }
    let last = open(created.report.volumes.last().unwrap()).unwrap();
    let mut files = expected(&files);
    files.sort();
    assert_eq!(extracted(&last), files);
}

type Created = Result<super::super::CreatedArchive, ArchiveError>;

/// Write the sample folder as a volume set of `volume` bytes per volume.
fn create_set(
    destination: &Path,
    version: super::RarVersion,
    volume: u64,
    password: Option<&str>,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(super::super::CreateProgress),
) -> (Created, Vec<(String, Vec<u8>)>) {
    use super::super::{CreateFormat, CreateOptions, NewArchiveEncryption};
    let parent = destination.parent().expect("a folder");
    let inputs = parent.join("inputs");
    fs::create_dir_all(&inputs).unwrap();
    let scratch = Scratch(inputs);
    let (root, mut files) = super::tests::sample_folder(&scratch, true);
    // Bytes that do not compress, so the set has several volumes.
    let spread = noise(20_000, 9);
    fs::write(root.join("spread.bin"), &spread).unwrap();
    files.push(("Field Notes/spread.bin".into(), spread));
    let options = CreateOptions {
        format: CreateFormat::Rar(super::RarWriteOptions {
            version,
            level: 3,
            solid: false,
            volume_size: Some(volume),
            recovery_record: None,
            recovery_volumes: None,
        }),
        ..CreateOptions::default()
    };
    let encryption = password.map(|text| NewArchiveEncryption {
        password: ArchivePassword::new(text.into()).expect("a password"),
        encrypt_names: true,
    });
    let created = super::super::create_archive_encrypted(
        &super::tests::plan(&[root]),
        destination,
        &options,
        encryption.as_ref(),
        &StreamLimits::user_started(),
        cancel,
        progress,
    );
    std::mem::forget(scratch);
    (created, files)
}

/// The names in `folder`, sorted, leaving out the inputs folder.
fn folder_names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name != "inputs")
        .collect();
    names.sort();
    names
}

/// Official UnRAR, when `ARCFORGE_UNRAR` names it, tests the set from its
/// first volume; `None` without it.
fn unrar_tests(first: &Path, password: Option<&str>) -> Option<bool> {
    use std::io::Write as _;
    let unrar = std::env::var_os("ARCFORGE_UNRAR")?;
    let mut command = std::process::Command::new(unrar);
    command.args(["t", "-idq"]);
    if password.is_some() {
        command.arg("-p");
    }
    let mut child = command
        .arg(first)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("run UnRAR");
    let mut stdin = child.stdin.take().unwrap();
    if let Some(password) = password {
        stdin.write_all(format!("{password}\n").as_bytes()).unwrap();
    }
    drop(stdin);
    Some(child.wait().unwrap().success())
}

#[test]
fn a_new_rar5_volume_set_is_verified_published_whole_and_opens_from_any_volume() {
    let scratch = Scratch::new();
    let destination = scratch.0.join("Backup.rar");
    let mut phases = Vec::new();
    let (created, files) = create_set(
        &destination,
        super::RarVersion::Rar5,
        4 * 1024,
        None,
        &CancellationToken::new(),
        &mut |progress| phases.push(progress.phase),
    );
    let created = created.expect("create the set");
    let names = folder_names(&scratch.0);
    assert!(names.len() >= 3, "{names:?}");
    let expected: Vec<String> = (1..=names.len())
        .map(|part| format!("Backup.part{part:02}.rar"))
        .collect();
    assert_eq!(names, expected, "no stage or other file is left");
    assert_eq!(
        created.report.volumes,
        expected
            .iter()
            .map(|name| scratch.0.join(name))
            .collect::<Vec<_>>()
    );
    assert_eq!(created.report.destination, created.report.volumes[0]);
    let total: u64 = names
        .iter()
        .map(|name| fs::metadata(scratch.0.join(name)).unwrap().len())
        .sum();
    assert_eq!(created.report.bytes_written, total);
    for phase in [
        super::super::CreatePhase::Writing,
        super::super::CreatePhase::Verifying,
        super::super::CreatePhase::Publishing,
    ] {
        assert!(phases.contains(&phase), "{phase:?} in {phases:?}");
    }
    // The new document is the published set, opened from its first volume.
    let properties = archive_properties(
        &created.snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(
        properties.volume_count,
        Some(u32::try_from(names.len()).unwrap())
    );
    let last = scratch.0.join(names.last().unwrap());
    let reopened = open(&last).unwrap();
    let mut files_by_name: Vec<(String, String)> = files
        .iter()
        .map(|(name, bytes)| (name.clone(), sha256(bytes)))
        .collect();
    files_by_name.sort();
    assert_eq!(extracted(&reopened), files_by_name);
    assert_ne!(
        unrar_tests(&scratch.0.join(&names[0]), None),
        Some(false),
        "unrar t"
    );
}

#[test]
fn a_new_rar4_volume_set_takes_old_style_names() {
    let scratch = Scratch::new();
    let destination = scratch.0.join("Backup.rar");
    let (created, _) = create_set(
        &destination,
        super::RarVersion::Rar4,
        4 * 1024,
        None,
        &CancellationToken::new(),
        &mut |_| {},
    );
    let created = created.expect("create the set");
    let names = folder_names(&scratch.0);
    assert!(names.len() >= 3, "{names:?}");
    assert_eq!(names[0], "Backup.r00");
    assert!(names.contains(&"Backup.rar".to_owned()), "{names:?}");
    assert_eq!(
        created.report.volumes[0],
        destination.to_string_lossy().into_owned()
    );
    assert_ne!(unrar_tests(&destination, None), Some(false), "unrar t");
}

#[test]
fn a_new_encrypted_volume_set_opens_with_its_password() {
    let scratch = Scratch::new();
    let destination = scratch.0.join("Secret.rar");
    let (created, _) = create_set(
        &destination,
        super::RarVersion::Rar5,
        4 * 1024,
        Some("volume secret"),
        &CancellationToken::new(),
        &mut |_| {},
    );
    let created = created.expect("create the set");
    let first = PathBuf::from(&created.report.volumes[0]);
    assert!(matches!(
        open(&first),
        Err(ArchiveError::PasswordRequired { .. })
    ));
    let last = PathBuf::from(created.report.volumes.last().unwrap());
    assert!(passed(&test_all(
        &open_with(&last, Some("volume secret")).unwrap()
    )));
    assert_ne!(
        unrar_tests(&first, Some("volume secret")),
        Some(false),
        "unrar t -p"
    );
    // RAR 4 sets are not written encrypted.
    let (refused, _) = create_set(
        &scratch.0.join("Old.rar"),
        super::RarVersion::Rar4,
        4 * 1024,
        Some("volume secret"),
        &CancellationToken::new(),
        &mut |_| {},
    );
    assert!(matches!(refused, Err(ArchiveError::Unsupported(_))));
}

#[test]
fn an_existing_volume_name_refuses_the_set_and_keeps_that_file() {
    let scratch = Scratch::new();
    let destination = scratch.0.join("Backup.rar");
    let earlier = scratch.0.join("Backup.part02.rar");
    fs::write(&earlier, b"an earlier volume").unwrap();
    let (created, _) = create_set(
        &destination,
        super::RarVersion::Rar5,
        4 * 1024,
        None,
        &CancellationToken::new(),
        &mut |_| {},
    );
    let error = created.unwrap_err();
    assert_eq!(
        error,
        ArchiveError::DestinationExists(earlier.to_string_lossy().into_owned())
    );
    assert_eq!(fs::read(&earlier).unwrap(), b"an earlier volume");
    assert_eq!(folder_names(&scratch.0), ["Backup.part02.rar"]);
}

/// A volume size too small for a volume's headers and a file's header is
/// its own error, for every version, and leaves nothing (#84).
#[test]
fn a_volume_too_small_for_the_headers_is_named_and_leaves_nothing() {
    for version in [super::RarVersion::Rar5, super::RarVersion::Rar4] {
        let scratch = Scratch::new();
        let destination = scratch.0.join("Tiny.rar");
        let (created, _) = create_set(
            &destination,
            version,
            40,
            None,
            &CancellationToken::new(),
            &mut |_| {},
        );
        assert_eq!(
            created.unwrap_err(),
            ArchiveError::VolumeTooSmall { volume_size: 40 },
            "{version:?}"
        );
        assert!(folder_names(&scratch.0).is_empty(), "{version:?}");
    }
}

/// RAR 4 sets are not written with a password, and the check before a
/// destination is chosen says so, as writing would (#84).
#[test]
fn an_encrypted_rar4_set_is_refused_before_a_destination_is_chosen() {
    use super::super::{CreateFormat, CreateOptions, check_creation_options};
    let scratch = Scratch::new();
    let (root, _) = super::tests::sample_folder(&scratch, true);
    let inputs = super::tests::plan(&[root]);
    let check = |version, volume_size, encrypted| {
        let options = CreateOptions {
            format: CreateFormat::Rar(super::RarWriteOptions {
                version,
                level: 3,
                solid: false,
                volume_size,
                recovery_record: None,
                recovery_volumes: None,
            }),
            ..CreateOptions::default()
        };
        check_creation_options(
            &inputs,
            &options,
            encrypted,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
        )
    };
    use super::RarVersion::{Rar4, Rar5};
    assert_eq!(
        check(Rar4, Some(1 << 20), true),
        Err(ArchiveError::Unsupported(
            super::RAR4_ENCRYPTED_VOLUMES.into()
        ))
    );
    for (version, volume_size, encrypted) in [
        (Rar4, Some(1 << 20), false),
        (Rar4, None, true),
        (Rar5, Some(1 << 20), true),
    ] {
        assert_eq!(
            check(version, volume_size, encrypted),
            Ok(()),
            "{version:?} {volume_size:?} {encrypted}"
        );
    }
    let (created, _) = create_set(
        &scratch.0.join("Locked.rar"),
        Rar4,
        16 * 1024,
        Some("secret"),
        &CancellationToken::new(),
        &mut |_| {},
    );
    assert_eq!(
        created.unwrap_err(),
        ArchiveError::Unsupported(super::RAR4_ENCRYPTED_VOLUMES.into())
    );
}

/// A file that a volume of the set could be named as refuses the set before
/// anything is written; a file the set can never be named as stays, and
/// the set is written beside it (#84).
#[test]
fn volume_names_are_checked_before_writing_and_other_files_stay() {
    use super::RarVersion::{Rar4, Rar5};
    for (version, existing, refused) in [
        (Rar5, "Backup.rar", false),
        (Rar5, "Backup.part1.rar", false),
        (Rar5, "backup.PART07.RAR", true),
        (Rar5, "Backup.part0100.rar", true),
        (Rar4, "Backup.part01.rar", false),
        (Rar4, "Backup.r05", true),
        (Rar4, "BACKUP.RAR", true),
    ] {
        let case = format!("{version:?} beside {existing}");
        let scratch = Scratch::new();
        let destination = scratch.0.join("Backup.rar");
        let other = scratch.0.join(existing);
        fs::write(&other, b"another file").unwrap();
        let mut phases = Vec::new();
        let (created, _) = create_set(
            &destination,
            version,
            4 * 1024,
            None,
            &CancellationToken::new(),
            &mut |sample| phases.push(sample.phase),
        );
        assert_eq!(fs::read(&other).unwrap(), b"another file", "{case}");
        if refused {
            assert_eq!(
                created.unwrap_err(),
                ArchiveError::DestinationExists(other.to_string_lossy().into_owned()),
                "{case}"
            );
            assert!(phases.is_empty(), "{case}: {phases:?}");
            assert_eq!(folder_names(&scratch.0), [existing], "{case}");
        } else {
            let created = created.unwrap_or_else(|error| panic!("{case}: {error}"));
            assert!(created.report.volumes.len() > 1, "{case}");
            assert!(
                folder_names(&scratch.0).contains(&existing.to_owned()),
                "{case}"
            );
        }
    }
}

#[test]
fn a_canceled_volume_set_leaves_no_volume_and_no_stage() {
    for phase in [
        super::super::CreatePhase::Writing,
        super::super::CreatePhase::Verifying,
    ] {
        let scratch = Scratch::new();
        let destination = scratch.0.join("Backup.rar");
        let cancel = CancellationToken::new();
        let (created, _) = create_set(
            &destination,
            super::RarVersion::Rar5,
            4 * 1024,
            None,
            &cancel,
            &mut |progress| {
                if progress.phase == phase {
                    cancel.cancel();
                }
            },
        );
        assert_eq!(created.unwrap_err(), ArchiveError::Cancelled, "{phase:?}");
        assert_eq!(folder_names(&scratch.0), Vec::<String>::new(), "{phase:?}");
    }
}

/// Cancel after the set is published comes too late to undo it: every volume
/// stays, and a caller that can be given only an open archive gets it.
#[test]
fn cancel_after_publication_still_reports_the_published_set() {
    let scratch = Scratch::new();
    let destination = scratch.0.join("Backup.rar");
    let cancel = CancellationToken::new();
    let (created, _) = create_set(
        &destination,
        super::RarVersion::Rar5,
        4 * 1024,
        None,
        &cancel,
        &mut |progress| {
            if progress.phase == super::super::CreatePhase::Opening {
                cancel.cancel();
            }
        },
    );
    assert!(cancel.is_cancelled());
    let created = created.expect("the published set");
    let names = folder_names(&scratch.0);
    assert!(names.len() > 2, "{names:?}");
    assert_eq!(created.report.volumes.len(), names.len());
    assert!(
        names.iter().all(|name| name.starts_with("Backup.part")),
        "{names:?}"
    );
    assert!(!created.snapshot.entries.is_empty());
}

/// The name of a first volume is the name that the first volume gets, unless
/// there are more volumes than its digits can count.
#[test]
fn a_set_named_by_its_first_volume_keeps_that_name() {
    for (name, size, first) in [
        ("Backup.part1.rar", 8 * 1024, "Backup.part1.rar"),
        ("Backup.part001.rar", 8 * 1024, "Backup.part001.rar"),
        ("Backup.PART1.RAR", 8 * 1024, "Backup.part1.RAR"),
        ("Backup.part1.rar", 1024, "Backup.part01.rar"),
        ("Backup.part2.rar", 8 * 1024, "Backup.part01.rar"),
    ] {
        let scratch = Scratch::new();
        let cancel = CancellationToken::new();
        let rar5 = super::RarVersion::Rar5;
        let destination = scratch.0.join(name);
        let (created, _) = create_set(&destination, rar5, size, None, &cancel, &mut |_| {});
        let created = created.unwrap();
        let volumes = &created.report.volumes;
        assert!(
            volumes.len() > 1 && (size == 1024) == (volumes.len() > 9),
            "{name}"
        );
        assert_eq!(volumes[0], scratch.0.join(first), "{name}");
        drop(created);
        let (again, _) = create_set(&destination, rar5, size, None, &cancel, &mut |_| {});
        assert!(
            matches!(again, Err(ArchiveError::DestinationExists(_))),
            "{name}"
        );
    }
}

#[test]
fn a_volume_size_needs_entries_and_a_byte() {
    let scratch = Scratch::new();
    let (created, _) = create_set(
        &scratch.0.join("Backup.rar"),
        super::RarVersion::Rar5,
        0,
        None,
        &CancellationToken::new(),
        &mut |_| {},
    );
    assert!(matches!(created, Err(ArchiveError::Unsupported(_))));
    assert_eq!(folder_names(&scratch.0), Vec::<String>::new());
}

#[test]
fn volume_sizes_are_named_in_the_unit_that_divides_them() {
    use super::volume_size_label as label;
    assert_eq!(label(4_095 * 1024 * 1024), "4 GB (FAT32)");
    assert_eq!(label(1_000_000), "1 MB");
    assert_eq!(label(8 * 1024), "8 KiB");
    assert_eq!(label(3 << 30), "3 GiB");
    assert_eq!(label(1_500), "1500 bytes");
}

/// RAR 6.24 wrote `tests/fixtures/rar4-stdin-volumes.hex` from standard
/// input, `rar a -ma4 -m0 -sistdin.bin -v2k set.rar`, so it did not know
/// the size of `stdin.bin` until the end: every volume but the last
/// records it as unknown, all ones (see THIRD_PARTY_NOTICES.md).
fn rar4_stdin_set(scratch: &Scratch) -> Vec<PathBuf> {
    hex_files(
        scratch,
        include_str!("../../../../../tests/fixtures/rar4-stdin-volumes.hex"),
    )
}

/// A RAR 4 member written from standard input records its size as unknown,
/// all ones, in every volume but the last, as UnRAR reads it. The set opens
/// from any volume and the member extracts whole (#84).
#[test]
fn a_rar4_set_written_from_standard_input_opens_and_extracts() {
    let scratch = Scratch::new();
    let volumes = rar4_stdin_set(&scratch);
    assert_eq!(volumes.len(), 3);
    for volume in &volumes {
        let snapshot = open(volume).unwrap_or_else(|error| panic!("{}: {error}", name(volume)));
        assert_eq!(snapshot.entries.len(), 1);
        assert_eq!(snapshot.entries[0].size, 5_000);
        assert_eq!(
            extracted(&snapshot),
            [(
                "stdin.bin".to_owned(),
                "e9ce086ae75dc73c943de4be920d9387659c3db17d8350210e07d0ec9b66449b".to_owned()
            )]
        );
        assert!(passed(&test_all(&snapshot)));
    }
}

/// RAR 6.24 wrote `tests/fixtures/rar-recovery-volumes.hex`, a RAR 4 and a
/// RAR 5 set of four volumes with two recovery volumes each,
/// `rar a -ma4|-ma5 -m0 -v1k -rv2 revN.rar data.bin`; its own `rar rc`
/// rebuilt a deleted second volume of each from them byte for byte (see
/// THIRD_PARTY_NOTICES.md).
fn recovery_volume_sets(scratch: &Scratch) -> Vec<PathBuf> {
    let files = hex_files(
        scratch,
        include_str!("../../../../../tests/fixtures/rar-recovery-volumes.hex"),
    );
    assert_eq!(files.len(), 12);
    files
}

const RECOVERY_SET_DATA: &str = "360822d9ac30b81ff69fdeb094dce9c80641bb9f79ef27b1f320fbae6f79eea2";

/// A RAR recovery volume holds no files; opening one is refused with that
/// reason, not as "not an archive" and not as a damaged volume, for RAR 3
/// and RAR 5 alike, while the set beside it opens from its first volume
/// and the recovery volumes are not taken for its volumes (#84).
#[test]
fn a_recovery_volume_is_refused_with_its_reason_and_the_set_still_opens() {
    let scratch = Scratch::new();
    let files = recovery_volume_sets(&scratch);
    let recovery: Vec<_> = files
        .iter()
        .filter(|file| file.extension().is_some_and(|extension| extension == "rev"))
        .collect();
    assert_eq!(recovery.len(), 4);
    for file in recovery {
        let error = open(file).unwrap_err();
        assert!(
            matches!(
                error,
                ArchiveError::UnsupportedLayout(UnsupportedLayout::RarRecoveryVolume)
            ),
            "{}: {error:?}",
            name(file)
        );
        let failure = diagnose_open(file, &error).failure;
        assert_eq!(
            failure,
            OpenFailure::UnsupportedLayout {
                layout: UnsupportedLayout::RarRecoveryVolume
            }
        );
        assert!(!failure.can_scan());
        assert_eq!(failure.exit_code(), 7);
        assert_eq!(
            failure.summary(&name(file)),
            format!("“{}” is a RAR recovery volume, not an archive.", name(file))
        );
        assert!(
            failure
                .explanation()
                .contains("rebuild its missing or damaged volumes")
        );
    }
    for first in ["rev3.part1.rar", "rev5.part1.rar"] {
        let snapshot = open(&scratch.0.join(first)).unwrap();
        assert_eq!(
            extracted(&snapshot),
            [("data.bin".to_owned(), RECOVERY_SET_DATA.to_owned())],
            "{first}"
        );
        assert!(passed(&test_all(&snapshot)), "{first}");
    }
}

/// A RAR 3 recovery volume is known by its trailer or its old-style name,
/// which many other files named `.rev` pass too, so it is refused as one
/// only with a volume of its set beside it. Alone, it and a text file named
/// `.rev` are not archives (exit code 6). A RAR 5 recovery volume says what
/// it is by its signature, alone or not.
#[test]
fn a_rar3_recovery_volume_is_recognized_only_beside_a_volume_of_its_set() {
    let scratch = Scratch::new();
    recovery_volume_sets(&scratch);
    let alone = scratch.0.join("alone");
    fs::create_dir(&alone).unwrap();
    for file in ["rev3.part1.rev", "rev5.part1.rev"] {
        fs::copy(scratch.0.join(file), alone.join(file)).unwrap();
    }
    // It ends with counts RAR could write: 66 data volumes and 67
    // recovery volumes, of which this is number 48.
    let notes = alone.join("changes.rev");
    fs::write(&notes, "Release notes\nFixed the layout rules. AB0done").unwrap();
    let not_archive = |file: &Path| {
        let error = open(file).unwrap_err();
        let failure = diagnose_open(file, &error).failure;
        assert!(
            matches!(failure, OpenFailure::NotArchive { .. }),
            "{}: {failure:?}",
            name(file)
        );
        assert_eq!(failure.exit_code(), 6, "{}", name(file));
    };
    let recovery = |file: &Path| {
        assert!(
            matches!(
                open(file).unwrap_err(),
                ArchiveError::UnsupportedLayout(UnsupportedLayout::RarRecoveryVolume)
            ),
            "{}",
            name(file)
        );
    };
    not_archive(&alone.join("rev3.part1.rev"));
    not_archive(&notes);
    recovery(&alone.join("rev5.part1.rev"));
    // Beside a volume of its set, the RAR 3 recovery volume is one. No
    // set named "changes" is there, so the text file is still not.
    fs::copy(
        scratch.0.join("rev3.part3.rar"),
        alone.join("rev3.part3.rar"),
    )
    .unwrap();
    recovery(&alone.join("rev3.part1.rev"));
    not_archive(&notes);
}

/// A set missing a volume still names that volume with recovery volumes
/// beside it: opening rebuilds nothing, Rebuild Volumes does on request, and
/// a recovery volume renamed to the missing volume's name is not read as it.
#[test]
fn a_missing_volume_is_named_although_recovery_volumes_sit_beside_it() {
    for set in ["rev3", "rev5"] {
        let scratch = Scratch::new();
        recovery_volume_sets(&scratch);
        let first = scratch.0.join(format!("{set}.part1.rar"));
        let second = scratch.0.join(format!("{set}.part2.rar"));
        fs::remove_file(&second).unwrap();
        let before: BTreeSet<_> = fs::read_dir(&scratch.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        let error = open(&first).unwrap_err();
        match &error {
            ArchiveError::MissingSidecar {
                kind, reference, ..
            } => {
                assert_eq!(kind, "volume 2", "{set}");
                assert_eq!(reference, &name(&second), "{set}");
            }
            other => panic!("{set}: {other:?}"),
        }
        assert!(matches!(
            diagnose_open(&first, &error).failure,
            OpenFailure::MissingSidecar { .. }
        ));
        let after: BTreeSet<_> = fs::read_dir(&scratch.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(before, after, "{set}: nothing was rebuilt or written");
        fs::copy(scratch.0.join(format!("{set}.part1.rev")), &second).unwrap();
        let error = open(&first).unwrap_err();
        assert!(
            !matches!(error, ArchiveError::UnsupportedLayout(_)),
            "{set}: {error:?}"
        );
        assert!(error.to_string().contains(&name(&second)), "{set}: {error}");
    }
}
