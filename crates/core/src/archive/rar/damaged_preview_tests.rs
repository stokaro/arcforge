//! A preview of one file of a solid RAR archive goes on past the damaged
//! files before it, as an extraction and a test do, and the checksum of the
//! file says whether it is right (#1068).

use std::fs;
use std::path::{Path, PathBuf};

use rars::{ArchiveReadOptions, ArchiveReader, ArchiveVersion, Builder};

use super::super::members::test_support::{leaves_out, leaves_out_what_a_test_finds, read, test};
use super::super::{
    ArchiveError, ArchiveLimits, ArchivePassword, ArchiveSnapshot, CancellationToken,
    FilenamePolicy, PasswordEvidence, StreamLimits, begin_stream, open_archive_with_password,
    preview_entry,
};
use super::tests::{Scratch, open, read_vint, with_file_headers};
use super::volume_tests::noise;

const PASSWORD: &str = "solid";
const VERSIONS: [ArchiveVersion; 2] = [ArchiveVersion::Rar29, ArchiveVersion::Rar50];

/// Bytes that pack to about half. Each `set` has 16 characters of its own, so
/// files of different sets have nothing in common.
fn text(length: usize, set: u8) -> Vec<u8> {
    noise(length, set.into())
        .iter()
        .map(|byte| b'0' + 16 * set + byte % 16)
        .collect()
}

/// Files of which only `copy.txt` needs the data of `shared.txt`. The two of
/// random bytes are stored, so damage in them stays in them.
fn files() -> Vec<(&'static str, Vec<u8>)> {
    let shared = text(9_000, 1);
    vec![
        ("first.bin", noise(3_000, 8)),
        ("shared.txt", shared.clone()),
        ("other.txt", text(5_000, 0)),
        ("copy.txt", shared),
        ("noise.bin", noise(3_000, 9)),
        ("last.txt", text(6_000, 2)),
    ]
}

/// A solid archive of [`files`], in volumes if it is a set.
struct Solid {
    _folder: Scratch,
    volumes: Vec<PathBuf>,
    password: Option<&'static str>,
}

impl Solid {
    fn new(version: ArchiveVersion, volume: Option<usize>, password: Option<&'static str>) -> Self {
        let mut builder = Builder::new(version)
            .solid(true)
            .password(password.map(|text| text.as_bytes().to_vec()))
            .volume_size(volume);
        for (name, data) in files() {
            builder.add_bytes(name.into(), data, None, None).unwrap();
        }
        let volumes = if volume.is_some() {
            builder.build_volumes(None).unwrap()
        } else {
            vec![builder.to_bytes().unwrap()]
        };
        assert_eq!(volumes.len() > 2, volume.is_some());
        let folder = Scratch::new();
        let naming = rars::volume_name::VolumeNaming::of(version);
        let base = folder.0.join("set.rar");
        let count = volumes.len();
        let volumes = volumes
            .iter()
            .enumerate()
            .map(|(index, bytes)| {
                let path = if count == 1 {
                    base.clone()
                } else {
                    rars::volume_name::for_writing(&base, naming, index, count).unwrap()
                };
                fs::write(&path, bytes).unwrap();
                path
            })
            .collect();
        Self {
            _folder: folder,
            volumes,
            password,
        }
    }

    /// Change one byte in the middle of the packed data of `name`, in the
    /// first volume that has some of it.
    fn damage(&self, name: &str) {
        for path in &self.volumes {
            let mut bytes = fs::read(path).unwrap();
            let options =
                ArchiveReadOptions::with_optional_password(self.password.map(str::as_bytes));
            let archive = ArchiveReader::read_with_options(&bytes, options).unwrap();
            let range = archive
                .member_refs()
                .find(|member| member.name_bytes() == name.as_bytes())
                .map(|member| member.packed_range());
            if let Some(range) = range {
                let middle = usize::try_from(range.start.midpoint(range.end)).unwrap();
                bytes[middle] ^= 0x10;
                return fs::write(path, bytes).unwrap();
            }
        }
        panic!("{name} is in the archive");
    }

    fn open(&self) -> ArchiveSnapshot {
        open_with(&self.volumes[0], self.password)
    }
}

fn open_with(path: &Path, password: Option<&str>) -> ArchiveSnapshot {
    let password = password.and_then(|text| ArchivePassword::new(text.into()));
    open_archive_with_password(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
        password.as_ref(),
    )
    .unwrap()
}

/// Preview each file of `snapshot`. A file is shown as it was packed or
/// reported as damaged, as a test of the archive finds it. Returns the names
/// of the damaged ones.
fn damaged_previews(snapshot: &ArchiveSnapshot, case: &str) -> Vec<&'static str> {
    let tested = test(snapshot);
    let mut damaged = Vec::new();
    for ((entry, (name, data)), result) in snapshot.entries.iter().zip(files()).zip(&tested.entries)
    {
        assert_eq!(entry.name.display, name);
        match read(snapshot, entry.id) {
            Ok(bytes) => {
                assert!(bytes == data, "{case}: {name} is shown with other data");
                assert!(result.verdict.verified(), "{case}: {name} {result:?}");
            }
            Err(error) => {
                assert!(
                    matches!(error, ArchiveError::InvalidArchive(_)),
                    "{case}: {name} {error:?}"
                );
                assert!(result.verdict.damaged(), "{case}: {name} {result:?}");
                damaged.push(name);
            }
        }
    }
    damaged
}

#[test]
fn a_preview_goes_on_past_damaged_files_of_a_solid_archive() {
    for version in VERSIONS {
        for volume in [None, Some(6 * 1024)] {
            for password in [None, Some(PASSWORD)] {
                for changed in [
                    &[][..],
                    &["other.txt"],
                    &["noise.bin"],
                    &["shared.txt"],
                    &["shared.txt", "other.txt", "noise.bin"],
                    &["last.txt"],
                ] {
                    let case = format!("{version:?} {volume:?} {password:?} {changed:?}");
                    let solid = Solid::new(version, volume, password);
                    for name in changed {
                        solid.damage(name);
                    }
                    let snapshot = solid.open();
                    let mut damaged = damaged_previews(&snapshot, &case);
                    // Damage of the file that it repeats is in the copy too.
                    let copy = damaged.contains(&"copy.txt");
                    assert!(copy || !changed.contains(&"shared.txt"), "{case}");
                    if changed.iter().any(|name| name.ends_with(".txt")) {
                        // A compressed file with a wrong byte can end early,
                        // and then the copy does not find the data either.
                        damaged.retain(|&name| name != "copy.txt");
                        // After decryption it is a random block, which can
                        // also change how the next files are decoded.
                        if password.is_some() {
                            damaged.retain(|name| changed.contains(name));
                        }
                    }
                    assert_eq!(damaged, changed, "{case}");
                    if !changed.is_empty() {
                        leaves_out_what_a_test_finds(&snapshot);
                    }
                }
            }
        }
    }
}

/// A RAR 4 archive has nothing to check the password with but the files. A
/// damaged file before the wanted one does not make the password wrong, and
/// a wrong password is still reported as one.
#[test]
fn a_preview_after_a_damaged_first_file_takes_the_password() {
    for version in VERSIONS {
        for volume in [None, Some(6 * 1024)] {
            let solid = Solid::new(version, volume, Some(PASSWORD));
            solid.damage("first.bin");
            assert_eq!(read(&solid.open(), 1).unwrap(), files()[1].1);
            assert!(read(&solid.open(), 0).is_err());

            if version == ArchiveVersion::Rar29 {
                let error = read(&open_with(&solid.volumes[0], Some("another")), 1).unwrap_err();
                let evidence = PasswordEvidence::Checksum;
                let entry_id = Some(1);
                assert_eq!(error, ArchiveError::WrongPassword { entry_id, evidence });
            }
        }
    }
}

/// A file after one in a method that rars does not read has the data that it
/// needs from it missing, which is no damage.
#[test]
fn a_preview_after_a_file_in_an_unknown_method_names_the_method() {
    let solid = Solid::new(ArchiveVersion::Rar50, None, None);
    let path = &solid.volumes[0];
    let bytes = fs::read(path).unwrap();
    let changed = with_file_headers(&bytes, |file, _, info| {
        if file == 1 {
            // The version of the algorithm.
            *info |= 0x3f;
        }
    });
    fs::write(path, changed).unwrap();
    let snapshot = open(path).unwrap();
    for (id, (name, data)) in files().into_iter().enumerate() {
        let read = read(&snapshot, id as u64);
        if ["shared.txt", "copy.txt"].contains(&name) {
            assert!(
                matches!(read, Err(ArchiveError::Unsupported(_))),
                "{name} {read:?}"
            );
        } else if name.ends_with(".bin") {
            assert_eq!(read.unwrap(), data);
        }
    }
}

/// A RAR 5 file can have no checksum. After damage in a solid archive nothing
/// says that such a file is right.
#[test]
fn a_file_without_a_checksum_after_a_damaged_one_is_damaged() {
    let solid = Solid::new(ArchiveVersion::Rar50, None, None);
    let path = &solid.volumes[0];
    let mut bytes = fs::read(path).unwrap();
    let headers: Vec<_> = ArchiveReader::read(&bytes)
        .unwrap()
        .member_refs()
        .map(|member| usize::try_from(member.header_offset().unwrap()).unwrap())
        .collect();
    let last = headers.len() - 1;
    for index in [0, last] {
        // The checksum, the size of the header, its type and its flags.
        let mut at = headers[index] + 4;
        read_vint(&bytes, &mut at);
        read_vint(&bytes, &mut at);
        let flags = read_vint(&bytes, &mut at);
        // The sizes of the extra area and of the data.
        for flag in [1, 2] {
            if flags & flag != 0 {
                read_vint(&bytes, &mut at);
            }
        }
        // The file has a CRC-32, and now a time in place of it.
        assert_eq!(bytes[at], 4);
        bytes[at] = 2;
    }
    // This writes the checksum of each header again.
    fs::write(path, with_file_headers(&bytes, |_, _, _| {})).unwrap();

    let (first, last) = (0, last as u64);
    let copy = |snapshot: &ArchiveSnapshot, id| {
        let limits = StreamLimits::user_started();
        let mut stream = begin_stream(snapshot, &limits, &CancellationToken::new()).unwrap();
        stream.copy_entry(id, &mut Vec::new(), &mut |_| {})
    };
    let snapshot = open(path).unwrap();
    for id in [first, last] {
        assert_eq!(read(&snapshot, id).unwrap(), files()[id as usize].1);
        assert!(!copy(&snapshot, id).unwrap().crc32_verified);
    }
    #[cfg(target_os = "macos")]
    for id in [first, 1, 3, last] {
        let payload = super::super::preview_entry_payload(
            &snapshot,
            id,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(*payload.bytes, files()[id as usize].1);
        assert_eq!(
            payload.crc32_verified,
            copy(&snapshot, id).unwrap().crc32_verified
        );
    }
    assert_eq!(test(&snapshot).damaged, 0);

    solid.damage("other.txt");
    let snapshot = open(path).unwrap();
    assert_eq!(read(&snapshot, first).unwrap(), files()[0].1);
    assert_eq!(read(&snapshot, 3).unwrap(), files()[3].1);
    let error = read(&snapshot, last).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::InvalidArchive(problem) if problem.contains("no checksum")),
        "{error:?}"
    );
    let report = leaves_out(&snapshot, &[2, last]);
    assert_eq!(report.warnings.len(), 2, "{:?}", report.warnings);
    leaves_out_what_a_test_finds(&snapshot);
    assert_eq!(copy(&snapshot, last), Err(error));
}

/// The files before the wanted one keep to the size limit of the preview,
/// also after damage.
#[test]
fn a_preview_after_damage_keeps_to_its_limit() {
    for version in VERSIONS {
        for volume in [None, Some(6 * 1024)] {
            let solid = Solid::new(version, volume, None);
            solid.damage("first.bin");
            let snapshot = solid.open();
            let tight = ArchiveLimits {
                max_preview_bytes: 8_000,
                ..ArchiveLimits::default()
            };
            let refused = preview_entry(&snapshot, 2, &tight, &CancellationToken::new());
            assert!(
                matches!(refused, Err(ArchiveError::LimitExceeded(_))),
                "{refused:?}"
            );
        }
    }
}
