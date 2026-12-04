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
    OpenFailure, StreamLimits, TestReport, archive_properties, builtin_registry, diagnose_open,
    entry_properties, extract_archive, open_archive_with_password, preview_entry, test_archive,
};
use super::tests::{Scratch, fixture, names, open, sha256};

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
fn noise(length: usize, seed: u32) -> Vec<u8> {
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
        ["set.part1.rar", "set.part1.exe", "set.part1.sfx"]
    );
    assert_eq!(
        names("set.part03.rar")[..3],
        ["set.part01.rar", "set.part01.exe", "set.part01.sfx"]
    );
    // A set past nine volumes may have started as part1 or part01.
    let wide = names("set.part12.rar");
    assert!(wide.contains(&"set.part01.rar".to_owned()), "{wide:?}");
    assert!(wide.contains(&"set.part1.rar".to_owned()), "{wide:?}");
    assert_eq!(names("old.r04"), ["old.rar", "old.exe", "old.sfx"]);
    assert_eq!(names("OLD.R04"), ["OLD.RAR", "OLD.EXE", "OLD.SFX"]);
}

#[test]
fn rar4_sets_fail_on_a_swapped_duplicated_or_cut_volume() {
    let damage: [(&str, fn(&[PathBuf], &Path)); 3] = [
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
