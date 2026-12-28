//! New archives in several parts (#1125): what the parts hold, that they
//! open and test as one archive, and that a create that does not end leaves
//! none of them.

use super::super::creation::volumes::MOST_SPLIT_ZIP_VOLUMES;
use super::super::free_space::{FREE_SPACE_RESERVE, test_space};
use super::super::rar::{RarVersion, RarWriteOptions};
use super::super::sevenz::SevenZipWriteOptions;
use super::super::stream::{StreamFormat, StreamWriteOptions};
use super::super::tar::{TarVariant, TarWriteOptions};
use super::super::wim::{WimCompression, WimWriteOptions};
use super::no_hard_links::{holds_only, plan, tests_clean};
use super::*;
use crate::archive::{
    CreateCompression, CreatedArchive, CreatedFiles, MIN_VOLUME_SIZE, NewArchiveEncryption,
    NotOpened, VolumeKind, VolumeOptions, ZipSizeMode, check_creation, create_and_open_archive,
    create_archive_encrypted, create_archive_files, earlier_volumes,
};

const PART: u64 = MIN_VOLUME_SIZE;

struct Place(PathBuf);

impl Place {
    fn new() -> Self {
        let path = fs::canonicalize(std::env::temp_dir())
            .unwrap()
            .join(format!(
                "arcforge-parts-{}-{}",
                std::process::id(),
                NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
            ));
        fs::create_dir_all(path.join("out")).unwrap();
        Self(path)
    }

    fn out(&self) -> PathBuf {
        self.0.join("out")
    }

    /// A folder with small files, an empty one, a folder, and one file that
    /// does not compress and needs several parts.
    fn tree(&self) -> NewArchiveInputs {
        let folder = self.0.join("input");
        if folder.exists() {
            return plan(&[folder]);
        }
        fs::create_dir_all(folder.join("docs/empty")).unwrap();
        for index in 0..60_u32 {
            let text = format!("note {index}\n").repeat(200 + index as usize);
            fs::write(folder.join(format!("docs/note-{index:02}.txt")), text).unwrap();
        }
        fs::write(folder.join("docs/nothing"), b"").unwrap();
        fs::write(folder.join("noise.bin"), noise(5, 200_000)).unwrap();
        plan(&[folder])
    }

    fn file(&self, name: &str, bytes: &[u8]) -> NewArchiveInputs {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        plan(&[path])
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn noise(seed: u64, length: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64 ^ seed;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u8
        })
        .collect()
}

fn options(format: CreateFormat, kind: VolumeKind) -> CreateOptions {
    CreateOptions {
        format,
        volumes: Some(VolumeOptions { size: PART, kind }),
        ..CreateOptions::default()
    }
}

fn tar(compression: Option<StreamFormat>) -> CreateFormat {
    CreateFormat::Tar(TarWriteOptions {
        variant: TarVariant::Pax,
        compression: compression.map(stream),
    })
}

fn stream(format: StreamFormat) -> StreamWriteOptions {
    StreamWriteOptions { format, level: 1 }
}

fn create(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &CreateOptions,
    password: Option<(&str, bool)>,
) -> Result<CreatedArchive, ArchiveError> {
    let encryption = password.map(|(text, encrypt_names)| NewArchiveEncryption {
        password: ArchivePassword::new(text.into()).unwrap(),
        encrypt_names,
    });
    create_archive_encrypted(
        inputs,
        destination,
        options,
        encryption.as_ref(),
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

/// The files the report lists: their names, checked to be all that is in
/// the folder, and their bytes, checked against the size of a part.
fn parts(place: &Place, created: &CreatedArchive, case: &str) -> (Vec<String>, Vec<Vec<u8>>) {
    let volumes = &created.report.volumes;
    let names: Vec<String> = volumes
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    let listed: Vec<&str> = names.iter().map(String::as_str).collect();
    holds_only(&place.out(), &listed, case);
    let bytes: Vec<Vec<u8>> = volumes.iter().map(|path| fs::read(path).unwrap()).collect();
    for (name, part) in names.iter().zip(&bytes) {
        assert!(!part.is_empty(), "{case} {name}");
        assert!(part.len() as u64 <= PART, "{case} {name} {}", part.len());
    }
    assert_eq!(
        created.report.bytes_written,
        bytes.iter().map(|part| part.len() as u64).sum::<u64>(),
        "{case}"
    );
    (names, bytes)
}

fn clear(place: &Place) {
    let output = place.out();
    // Windows can briefly report ERROR_SHARING_VIOLATION after the last
    // part was closed. Retry only removal of this test's disposable files.
    let mut delays = [10, 20, 40, 80, 160, 320].into_iter();
    while let Err(error) = fs::remove_dir_all(&output) {
        if cfg!(windows)
            && error.raw_os_error() == Some(32)
            && let Some(ms) = delays.next()
        {
            std::thread::sleep(std::time::Duration::from_millis(ms));
            continue;
        }
        panic!("could not clear {}: {error}", output.display());
    }
    fs::create_dir(output).unwrap();
}

fn u16_at(bytes: &[u8], at: usize) -> usize {
    usize::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]))
}

fn u32_at(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

/// Numbered parts are the archive that is written as one file, cut: each
/// part but the last is full, and joined they are the same bytes.
#[test]
fn numbered_parts_join_into_the_one_file() {
    let place = Place::new();
    let tree = place.tree();
    let single = place.file("single.bin", &noise(9, 150_000));
    let stored = CreateOptions {
        compression: CreateCompression::Stored,
        ..options(CreateFormat::Zip, VolumeKind::Numbered)
    };
    let classic = CreateOptions {
        size_mode: ZipSizeMode::Classic,
        ..options(CreateFormat::Zip, VolumeKind::Numbered)
    };
    let lzma = CreateOptions {
        compression: CreateCompression::Lzma { level: 1 },
        ..options(CreateFormat::Zip, VolumeKind::Numbered)
    };
    let numbered = |format| options(format, VolumeKind::Numbered);
    let solid = SevenZipWriteOptions {
        solid: true,
        ..SevenZipWriteOptions::level(5)
    };
    let cases = [
        ("a.zip", &tree, numbered(CreateFormat::Zip)),
        ("stored.zip", &tree, stored),
        ("classic.zip", &tree, classic),
        ("lzma.zip", &tree, lzma),
        (
            "a.7z",
            &tree,
            numbered(CreateFormat::SevenZip(SevenZipWriteOptions::level(5))),
        ),
        (
            "copy.7z",
            &tree,
            numbered(CreateFormat::SevenZip(SevenZipWriteOptions::level(0))),
        ),
        ("solid.7z", &tree, numbered(CreateFormat::SevenZip(solid))),
        ("a.tar", &tree, numbered(tar(None))),
        ("a.tar.gz", &tree, numbered(tar(Some(StreamFormat::Gzip)))),
        ("a.tar.zst", &tree, numbered(tar(Some(StreamFormat::Zstd)))),
        ("a.cab", &single, numbered(CreateFormat::Cab)),
        (
            "single.bin.gz",
            &single,
            numbered(CreateFormat::Stream(stream(StreamFormat::Gzip))),
        ),
        (
            "single.bin.xz",
            &single,
            numbered(CreateFormat::Stream(stream(StreamFormat::Xz))),
        ),
        (
            "single.bin.zst",
            &single,
            numbered(CreateFormat::Stream(stream(StreamFormat::Zstd))),
        ),
    ];
    for (name, inputs, options) in cases {
        let created = create(inputs, &place.out().join(name), &options, None)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let (names, bytes) = parts(&place, &created, name);
        let expected: Vec<String> = (1..=names.len())
            .map(|number| format!("{name}.{number:03}"))
            .collect();
        assert_eq!(names, expected);
        assert!(names.len() > 2, "{name}");
        for part in &bytes[..bytes.len() - 1] {
            assert_eq!(part.len() as u64, PART, "{name}");
        }
        assert_eq!(
            Path::new(&created.report.destination),
            place.out().join(&expected[0])
        );
        tests_clean(&created.snapshot, name);
        assert_eq!(
            created
                .snapshot
                .entries
                .iter()
                .filter(|entry| !entry.is_directory)
                .count(),
            created.report.files,
            "{name}"
        );
        drop(created);
        clear(&place);
        let one = CreateOptions {
            volumes: None,
            ..options
        };
        let file = place.out().join(name);
        create(inputs, &file, &one, None).unwrap();
        assert_eq!(fs::read(&file).unwrap(), bytes.concat(), "{name}");
        clear(&place);
    }
}

/// A WIM has an identifier of its own each time, so its parts are only
/// opened and tested.
#[test]
fn a_wim_is_cut_into_parts_too() {
    let place = Place::new();
    let options = options(
        CreateFormat::Wim(WimWriteOptions::default()),
        VolumeKind::Numbered,
    );
    let created = create(&place.tree(), &place.out().join("a.wim"), &options, None).unwrap();
    let (names, _) = parts(&place, &created, "wim");
    assert_eq!(names[..2], ["a.wim.001", "a.wim.002"]);
    tests_clean(&created.snapshot, "wim");
}

/// Follow every record of a split ZIP by what the records say, as a reader
/// that has no code in common with the writer: nothing but data goes over
/// the end of a part, and each entry starts where the directory says.
fn check_split(parts: &[Vec<u8>], case: &str) -> Vec<(String, usize, usize)> {
    assert_eq!(parts[0][..8], *b"PK\x07\x08PK\x03\x04", "{case}");
    let last = parts.last().unwrap();
    let end = last.len() - 22;
    assert_eq!(last[end..end + 4], *b"PK\x05\x06", "{case}");
    assert_eq!(u16_at(last, end + 4), parts.len() - 1, "{case}");
    let count = u16_at(last, end + 10);
    let size = u32_at(last, end + 12);
    let (mut disk, mut at) = (u16_at(last, end + 6), u32_at(last, end + 16));
    let mut on_last = 0;
    let mut read = 0;
    let mut entries = Vec::new();
    for _ in 0..count {
        if parts[disk].len() - at < 46 || parts[disk][at..at + 4] != *b"PK\x01\x02" {
            assert_eq!(at, parts[disk].len(), "{case}: a cut directory record");
            (disk, at) = (disk + 1, 0);
        }
        let part = &parts[disk];
        let record = &part[at..];
        assert_eq!(record[..4], *b"PK\x01\x02", "{case}");
        let name = u16_at(record, 28);
        let length = 46 + name + u16_at(record, 30) + u16_at(record, 32);
        assert!(length <= record.len(), "{case}: a cut directory record");
        let text = String::from_utf8(record[46..46 + name].to_vec()).unwrap();
        let place = (u16_at(record, 34), u32_at(record, 42));
        let local = &parts[place.0][place.1..];
        assert_eq!(local[..4], *b"PK\x03\x04", "{case} {text}");
        let header = 30 + u16_at(local, 26) + u16_at(local, 28);
        assert!(header <= local.len(), "{case} {text}: a cut header");
        assert_eq!(local[30..30 + name], record[46..46 + name], "{case}");
        // The descriptor after the data, over the ends of the parts.
        if u16_at(local, 6) & 8 != 0 {
            let compressed = u32_at(record, 20);
            let (mut part, mut left) = (place.0, compressed);
            let mut from = place.1 + header;
            while left > parts[part].len() - from {
                // `zip -s 0` loses the rest of an entry after such a part.
                assert_ne!((parts[part].len() - from) % 16_384, 0, "{case} {text}");
                left -= parts[part].len() - from;
                (part, from) = (part + 1, 0);
            }
            from += left;
            if parts[part].len() - from < 16 {
                assert_eq!(from, parts[part].len(), "{case} {text}: a cut descriptor");
                (part, from) = (part + 1, 0);
            }
            let descriptor = &parts[part][from..from + 16];
            assert_eq!(descriptor[..4], *b"PK\x07\x08", "{case} {text}");
            assert_eq!(u32_at(descriptor, 8), compressed, "{case} {text}");
            assert_eq!(descriptor[4..8], record[16..20], "{case} {text}");
        }
        entries.push((text, place.0, place.1));
        on_last += usize::from(disk == parts.len() - 1);
        at += length;
        read += length;
    }
    assert_eq!(read, size, "{case}: the size of the directory");
    assert_eq!(
        u16_at(last, end + 8),
        on_last,
        "{case}: the records on the last part"
    );
    if on_last > 0 {
        assert_eq!((disk, at), (parts.len() - 1, end), "{case}");
    }
    entries
}

#[test]
fn a_split_zip_places_every_record_whole_and_opens_from_any_part() {
    let place = Place::new();
    let tree = place.tree();
    let native = options(CreateFormat::Zip, VolumeKind::Native);
    let cases = [
        ("deflate", native.clone(), None),
        (
            "stored",
            CreateOptions {
                compression: CreateCompression::Stored,
                ..native.clone()
            },
            None,
        ),
        (
            "classic",
            CreateOptions {
                size_mode: ZipSizeMode::Classic,
                ..native.clone()
            },
            None,
        ),
        (
            "bzip2",
            CreateOptions {
                compression: CreateCompression::Bzip2 { level: 1 },
                ..native.clone()
            },
            None,
        ),
        (
            "lzma",
            CreateOptions {
                compression: CreateCompression::Lzma { level: 1 },
                ..native.clone()
            },
            None,
        ),
        ("password", native, Some(("Пароль 1", false))),
    ];
    for (case, options, password) in cases {
        let created = create(&tree, &place.out().join("Set.zip"), &options, password).unwrap();
        let (names, bytes) = parts(&place, &created, case);
        let mut expected: Vec<String> = (1..names.len())
            .map(|number| format!("Set.z{number:02}"))
            .collect();
        expected.push("Set.zip".into());
        assert_eq!(names, expected, "{case}");
        assert!(names.len() > 2, "{case}");
        assert_eq!(
            Path::new(&created.report.destination),
            place.out().join("Set.zip")
        );
        let entries = check_split(&bytes, case);
        assert_eq!(
            entries
                .iter()
                .map(|(name, ..)| name.as_str())
                .collect::<Vec<_>>(),
            created
                .snapshot
                .entries
                .iter()
                .map(|entry| entry.name.display.as_str())
                .collect::<Vec<_>>(),
            "{case}"
        );
        tests_clean(&created.snapshot, case);
        if password.is_none() {
            let first = open_archive(
                &created.report.volumes[0],
                &FilenamePolicy::default(),
                &ArchiveLimits::default(),
                &CancellationToken::new(),
            )
            .unwrap();
            assert_eq!(first.entries.len(), entries.len(), "{case}");
        }
        drop(created);
        clear(&place);
    }
}

/// Headers of many lengths meet the end of a part at every distance, in the
/// entries and in a directory that needs several parts itself.
#[test]
fn a_directory_over_several_parts_has_no_cut_record() {
    let place = Place::new();
    let folder = place.0.join("many");
    fs::create_dir(&folder).unwrap();
    for index in 0..1_500_usize {
        let name = format!("{index:04}-{}", "n".repeat(index * 7 % 180));
        fs::write(folder.join(name), noise(index as u64, index * 13 % 400)).unwrap();
    }
    let inputs = plan(&[folder]);
    let options = options(CreateFormat::Zip, VolumeKind::Native);
    let created = create(&inputs, &place.out().join("many.zip"), &options, None).unwrap();
    let (_, bytes) = parts(&place, &created, "many");
    let entries = check_split(&bytes, "many");
    assert_eq!(entries.len(), 1_501);
    let last = bytes.last().unwrap();
    let directory = u16_at(last, last.len() - 22 + 6);
    assert!(
        directory + 2 < bytes.len(),
        "the directory is in {directory} and on"
    );
    tests_clean(&created.snapshot, "many");
}

#[test]
fn a_seven_zip_in_parts_keeps_its_password_and_hidden_names() {
    let place = Place::new();
    let tree = place.tree();
    for (case, solid, names) in [("data", false, false), ("names", true, true)] {
        let format = CreateFormat::SevenZip(SevenZipWriteOptions {
            solid,
            ..SevenZipWriteOptions::level(1)
        });
        let options = options(format, VolumeKind::Numbered);
        let path = place.out().join("a.7z");
        let created = create(&tree, &path, &options, Some(("secret", names))).unwrap();
        parts(&place, &created, case);
        tests_clean(&created.snapshot, case);
        let first = created.report.volumes[0].clone();
        drop(created);
        let opened = open_archive(
            &first,
            &FilenamePolicy::default(),
            &ArchiveLimits::user_started(),
            &CancellationToken::new(),
        );
        assert_eq!(
            matches!(opened, Err(ArchiveError::PasswordRequired { .. })),
            names,
            "{case}"
        );
        drop(opened);
        clear(&place);
    }
}

/// What fits into one part keeps the names the user was shown: a split ZIP
/// is then `name.zip`, an ordinary one without a mark in front.
#[test]
fn an_archive_that_needs_one_part_has_one() {
    let place = Place::new();
    let small = place.file("small.txt", b"a few words");
    let zeros = place.file("zeros.bin", &vec![0; 1_000_000]);
    let zip = |kind| options(CreateFormat::Zip, kind);
    for inputs in [&small, &zeros] {
        let path = place.out().join("one.zip");
        let created = create(inputs, &path, &zip(VolumeKind::Native), None).unwrap();
        let (names, bytes) = parts(&place, &created, "native");
        assert_eq!(names, ["one.zip"]);
        assert_eq!(bytes[0][..4], *b"PK\x03\x04");
        assert_eq!(Path::new(&created.report.destination), path);
        tests_clean(&created.snapshot, "native");
        assert!(
            created
                .snapshot
                .capabilities()
                .supports(ArchiveCapability::Rename)
        );
        let mut other = zip::ZipArchive::new(File::open(&path).unwrap()).unwrap();
        for index in 0..other.len() {
            std::io::copy(&mut other.by_index(index).unwrap(), &mut std::io::sink()).unwrap();
        }
        drop(created);
        clear(&place);
    }
    let path = place.out().join("one.zip");
    let created = create(&small, &path, &zip(VolumeKind::Numbered), None).unwrap();
    assert_eq!(parts(&place, &created, "numbered").0, ["one.zip.001"]);
    tests_clean(&created.snapshot, "numbered");
    drop(created);
    clear(&place);
    // An archive of nothing.
    let nothing = plan(&[]);
    for (kind, name) in [
        (VolumeKind::Native, "one.zip"),
        (VolumeKind::Numbered, "one.zip.001"),
    ] {
        let created = create(&nothing, &path, &zip(kind), None).unwrap();
        assert_eq!(parts(&place, &created, name).0, [name]);
        assert!(created.snapshot.entries.is_empty());
        drop(created);
        clear(&place);
    }
}

/// The records of a split ZIP by what `zip -s 0` needs: the data of an
/// entry starts in the part of its header, also when the header would fill
/// the part to its end, and no part but the last one of an entry has a
/// multiple of 16 KiB of it.
#[test]
fn the_data_of_a_split_zip_starts_beside_its_header() {
    let place = Place::new();
    let stored = CreateOptions {
        compression: CreateCompression::Stored,
        ..options(CreateFormat::Zip, VolumeKind::Native)
    };
    for password in [None, Some(("Пароль 1", false))] {
        // The header of `b` ends at the end of the first part, and some
        // bytes before and after it.
        let mut at_the_end = 0;
        for short in 0..60 {
            let (a, b) = (place.0.join("a"), place.0.join("b"));
            fs::write(&a, vec![0; PART as usize - 100 - short]).unwrap();
            fs::write(&b, b"twenty bytes of text").unwrap();
            let created = create(
                &plan(&[a, b]),
                &place.out().join("x.zip"),
                &stored,
                password,
            )
            .unwrap();
            let (_, bytes) = parts(&place, &created, "border");
            check_split_data(&bytes, &format!("short by {short}"));
            at_the_end += usize::from(bytes[0].len() < PART as usize);
            tests_clean(&created.snapshot, "border");
            drop(created);
            clear(&place);
        }
        assert!(at_the_end > 0);
    }
}

fn check_split_data(parts: &[Vec<u8>], case: &str) {
    let last = parts.last().unwrap();
    let end = last.len() - 22;
    let (mut disk, mut at) = (u16_at(last, end + 6), u32_at(last, end + 16));
    for _ in 0..u16_at(last, end + 10) {
        if parts[disk].len() - at < 46 {
            (disk, at) = (disk + 1, 0);
        }
        let record = &parts[disk][at..];
        let (part, offset) = (u16_at(record, 34), u32_at(record, 42));
        let local = &parts[part][offset..];
        let mut from = offset + 30 + u16_at(local, 26) + u16_at(local, 28);
        let mut left = u32_at(record, 20);
        let mut part = part;
        while left > 0 {
            let here = left.min(parts[part].len() - from);
            assert!(
                here == left || !here.is_multiple_of(16 * 1024),
                "{case}: {here} bytes of {left} in part {part}"
            );
            left -= here;
            (part, from) = (part + 1, 0);
        }
        at += 46 + u16_at(record, 28) + u16_at(record, 30) + u16_at(record, 32);
    }
}

/// A part of an earlier archive with the same name is named before anything
/// is written, also one that the new archive would not replace.
#[test]
fn a_part_that_is_left_of_another_archive_stops_the_create() {
    let place = Place::new();
    let tree = place.tree();
    let cases = [
        (
            "a.7z",
            "a.7z.040",
            options(
                CreateFormat::SevenZip(SevenZipWriteOptions::level(1)),
                VolumeKind::Numbered,
            ),
        ),
        (
            "a.tar",
            "a.tar.001",
            options(tar(None), VolumeKind::Numbered),
        ),
        (
            "a.zip",
            "a.z77",
            options(CreateFormat::Zip, VolumeKind::Native),
        ),
        (
            "a.zip",
            "a.zip",
            options(CreateFormat::Zip, VolumeKind::Native),
        ),
        (
            "a.zip",
            "a.zip.002",
            options(CreateFormat::Zip, VolumeKind::Numbered),
        ),
    ];
    for (name, left, options) in cases {
        let earlier = place.out().join(left);
        fs::write(&earlier, b"earlier").unwrap();
        let path = place.out().join(name);
        assert_eq!(
            earlier_volumes(&path, &options).unwrap(),
            std::slice::from_ref(&earlier)
        );
        let refused = ArchiveError::EarlierVolumes {
            paths: vec![earlier.to_string_lossy().into_owned()],
        };
        assert!(refused.to_string().contains(left), "{refused}");
        assert_eq!(
            check_creation(
                &tree,
                &path,
                &options,
                false,
                &StreamLimits::user_started(),
                &CancellationToken::new(),
            ),
            Err(refused.clone()),
            "{name}"
        );
        assert_eq!(create(&tree, &path, &options, None).unwrap_err(), refused);
        assert_eq!(fs::read(&earlier).unwrap(), b"earlier");
        holds_only(&place.out(), &[left], name);
        fs::remove_file(earlier).unwrap();
    }
    // The archive itself, as one file, is not one of its numbered parts.
    fs::write(place.out().join("a.zip"), b"one file").unwrap();
    let options = options(CreateFormat::Zip, VolumeKind::Numbered);
    let created = create(&tree, &place.out().join("a.zip"), &options, None).unwrap();
    assert!(created.report.volumes.len() > 1);
    assert_eq!(fs::read(place.out().join("a.zip")).unwrap(), b"one file");
}

/// The largest file in `folder` and in the folders in it.
fn largest_in(folder: &Path) -> u64 {
    fs::read_dir(folder)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            // A name in the stage can go between the listing and this.
            match entry.metadata() {
                Ok(metadata) if metadata.is_dir() => largest_in(&entry.path()),
                Ok(metadata) => metadata.len(),
                Err(_) => 0,
            }
        })
        .max()
        .unwrap_or(0)
}

/// A volume that takes no file larger than a part, such as FAT32, takes the
/// whole archive: nothing larger is there at any time. A WIM is one file
/// first, and says so before it writes.
#[test]
fn no_file_is_larger_than_a_part_while_an_archive_is_written() {
    let place = Place::new();
    let mut ways = each_way(&place);
    ways.push((
        "a.tar.gz",
        place.tree(),
        options(tar(Some(StreamFormat::Gzip)), VolumeKind::Numbered),
    ));
    ways.push((
        "a.tar.zst",
        place.tree(),
        options(tar(Some(StreamFormat::Zstd)), VolumeKind::Numbered),
    ));
    for (name, inputs, options) in ways {
        let mut largest = 0;
        create_archive(
            &inputs,
            &place.out().join(name),
            &options,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| largest = largest.max(largest_in(&place.out())),
        )
        .unwrap();
        if name == "a.wim" {
            assert!(largest > PART);
        } else {
            assert!((1..=PART).contains(&largest), "{name}: {largest}");
        }
        clear(&place);
    }
}

#[test]
fn a_wim_asks_for_room_for_the_whole_file_before_it_writes() {
    let place = Place::new();
    let destination = place.out().join("a.wim");
    let compressed = options(
        CreateFormat::Wim(WimWriteOptions::default()),
        VolumeKind::Numbered,
    );
    let stored = options(
        CreateFormat::Wim(WimWriteOptions {
            compression: WimCompression::Stored,
        }),
        VolumeKind::Numbered,
    );
    let check = |inputs: &NewArchiveInputs, options: &CreateOptions| {
        let limits = StreamLimits::user_started();
        let cancel = CancellationToken::new();
        let checked = check_creation(inputs, &destination, options, false, &limits, &cancel);
        let mut started = false;
        let created = create_archive(inputs, &destination, options, &limits, &cancel, &mut |_| {
            started = true
        })
        .map(|_| ());
        assert_eq!(checked, created);
        if created.is_err() {
            assert!(!started);
            holds_only(&place.out(), &[], "a.wim");
        } else {
            clear(&place);
        }
        created
    };
    test_space::LARGEST_FILE.set(Some(PART));
    let error = check(&place.tree(), &stored).unwrap_err().to_string();
    // How large it gets compressed is not known before it is written.
    check(&place.tree(), &compressed).unwrap();
    test_space::LARGEST_FILE.set(None);
    assert!(
        error.contains("holds no file over 64 KiB")
            && error.contains("written as one file before it is cut"),
        "{error}"
    );
    // Stored files need their size, and one part that is there twice.
    let files = place.0.join("files");
    fs::create_dir(&files).unwrap();
    let size = 3 * PART;
    for (name, seed) in [("a.bin", 1), ("b.bin", 2)] {
        fs::write(files.join(name), noise(seed, size as usize)).unwrap();
    }
    fs::write(files.join("c.bin"), noise(3, size as usize + 1)).unwrap();
    let least = 2 * size + 1;
    {
        let _space = test_space::set(FREE_SPACE_RESERVE + least + PART - 1);
        assert!(matches!(
            check(&plan(std::slice::from_ref(&files)), &stored).unwrap_err(),
            ArchiveError::InsufficientSpace { needed: Some(needed), .. } if needed == least + PART
        ));
    }
    // Equal files are stored once.
    for name in ["b.bin", "c.bin"] {
        fs::copy(files.join("a.bin"), files.join(name)).unwrap();
    }
    let _space = test_space::set(FREE_SPACE_RESERVE + size + 2 * PART);
    check(&plan(&[files]), &stored).unwrap();
}

/// The records of a split ZIP number its parts. Stored files that need more
/// than there are numbers are refused before anything is written, and
/// compressed ones once they are too many.
#[test]
fn a_split_zip_with_more_parts_than_it_can_number_is_refused() {
    let place = Place::new();
    let inputs = place.file("n.bin", &noise(3, 200_000));
    let destination = place.out().join("a.zip");
    MOST_SPLIT_ZIP_VOLUMES.set(Some(3));
    for (compression, starts) in [
        (CreateCompression::Stored, false),
        (CreateCompression::Deflate { level: 6 }, true),
    ] {
        let options = CreateOptions {
            compression,
            ..options(CreateFormat::Zip, VolumeKind::Native)
        };
        let limits = StreamLimits::user_started();
        let cancel = CancellationToken::new();
        let checked = check_creation(&inputs, &destination, &options, false, &limits, &cancel);
        assert_eq!(checked.is_ok(), starts);
        let mut started = false;
        let error = create_archive(
            &inputs,
            &destination,
            &options,
            &limits,
            &cancel,
            &mut |_| started = true,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("at most 3"), "{error}");
        assert_eq!(started, starts);
        holds_only(&place.out(), &[], &error);
    }
    MOST_SPLIT_ZIP_VOLUMES.set(Some(4));
    let options = CreateOptions {
        compression: CreateCompression::Stored,
        ..options(CreateFormat::Zip, VolumeKind::Native)
    };
    let created = create(&inputs, &destination, &options, None).unwrap();
    assert_eq!(created.report.volumes.len(), 4);
    MOST_SPLIT_ZIP_VOLUMES.set(None);
}

/// The formats that are written in different ways.
fn each_way(place: &Place) -> Vec<(&'static str, NewArchiveInputs, CreateOptions)> {
    vec![
        (
            "a.zip",
            place.tree(),
            options(CreateFormat::Zip, VolumeKind::Native),
        ),
        (
            "a.zip",
            place.tree(),
            options(CreateFormat::Zip, VolumeKind::Numbered),
        ),
        (
            "a.7z",
            place.tree(),
            options(
                CreateFormat::SevenZip(SevenZipWriteOptions::level(1)),
                VolumeKind::Numbered,
            ),
        ),
        (
            "a.tar",
            place.tree(),
            options(tar(None), VolumeKind::Numbered),
        ),
        (
            "a.cab",
            place.file("c.bin", &noise(4, 200_000)),
            options(CreateFormat::Cab, VolumeKind::Numbered),
        ),
        (
            "a.wim",
            place.tree(),
            options(
                CreateFormat::Wim(WimWriteOptions::default()),
                VolumeKind::Numbered,
            ),
        ),
        (
            "n.bin.gz",
            place.file("n.bin", &noise(3, 200_000)),
            options(
                CreateFormat::Stream(stream(StreamFormat::Gzip)),
                VolumeKind::Numbered,
            ),
        ),
    ]
}

#[test]
fn cancel_leaves_no_part_in_any_phase() {
    let place = Place::new();
    for (name, inputs, options) in each_way(&place) {
        let mut phases = Vec::new();
        for phase in [
            CreatePhase::Writing,
            CreatePhase::Verifying,
            CreatePhase::Splitting,
            CreatePhase::Publishing,
        ] {
            let cancel = CancellationToken::new();
            let result = create_archive(
                &inputs,
                &place.out().join(name),
                &options,
                &StreamLimits::user_started(),
                &cancel,
                &mut |at| {
                    if at.phase == phase {
                        phases.push(phase);
                        cancel.cancel();
                    }
                },
            );
            if phases.last() == Some(&phase) {
                assert_eq!(
                    result.unwrap_err(),
                    ArchiveError::Cancelled,
                    "{name} {phase:?}"
                );
                holds_only(&place.out(), &[], name);
            } else {
                assert_eq!(phase, CreatePhase::Splitting, "{name}");
                drop(result);
                clear(&place);
            }
        }
        assert_eq!(phases.contains(&CreatePhase::Splitting), name == "a.wim");
    }
}

/// A file that takes the name of a part while the others get theirs keeps
/// it, and no part stays.
#[test]
fn a_name_that_is_taken_late_leaves_no_part() {
    let place = Place::new();
    for (name, inputs, options) in each_way(&place) {
        let taken = place
            .out()
            .join(options.volume_name(Path::new(name), 2, 9).unwrap());
        let result = create_archive(
            &inputs,
            &place.out().join(name),
            &options,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |at| {
                if at.phase == CreatePhase::Publishing {
                    fs::write(&taken, b"another program").unwrap();
                }
            },
        );
        assert!(
            matches!(result, Err(ArchiveError::EarlierVolumes { .. })),
            "{name}"
        );
        assert_eq!(fs::read(&taken).unwrap(), b"another program");
        holds_only(
            &place.out(),
            &[&taken.file_name().unwrap().to_string_lossy()],
            name,
        );
        fs::remove_file(&taken).unwrap();
    }
}

/// A file system without hard links, as FAT and exFAT are, keeps none of
/// many parts either when a later name is taken. A part that something else
/// replaced meanwhile is not ours any more: it stays, and is named.
#[test]
fn many_parts_leave_again_where_there_are_no_hard_links() {
    use super::super::provider::BEFORE_PLACE;
    use super::super::provider::test_file_system::{Lacks, lack};
    let place = Place::new();
    let inputs = place.file("n.bin", &noise(3, 80 * PART as usize));
    let options = options(tar(None), VolumeKind::Numbered);
    for lacks in [Lacks::HardLinks, Lacks::HardLinksAndExclusiveRename] {
        for replaced in [false, true] {
            let _lacking = lack(lacks);
            BEFORE_PLACE.set(Some(Box::new(move |path| {
                if path.extension().unwrap() == "070" {
                    fs::write(path, b"another program").unwrap();
                    if replaced {
                        let ours = path.with_extension("050");
                        let mut bytes = fs::read(&ours).unwrap();
                        bytes[100] ^= 1;
                        fs::remove_file(&ours).unwrap();
                        fs::write(&ours, bytes).unwrap();
                    }
                }
            })));
            let error = create(&inputs, &place.out().join("a.tar"), &options, None).unwrap_err();
            BEFORE_PLACE.set(None);
            let error = error.to_string();
            assert!(error.contains("a.tar.070"), "{error}");
            if replaced {
                holds_only(&place.out(), &["a.tar.050", "a.tar.070"], "replaced");
                assert!(error.contains("a.tar.050"), "{error}");
                assert!(!error.contains("a.tar.051"), "{error}");
            } else {
                holds_only(&place.out(), &["a.tar.070"], "taken");
            }
            assert_eq!(
                fs::read(place.out().join("a.tar.070")).unwrap(),
                b"another program"
            );
            clear(&place);
        }
    }
}

#[test]
fn a_set_keeps_the_reserve_of_its_volume_free() {
    let place = Place::new();
    for (name, inputs, options) in each_way(&place) {
        let _space = test_space::set(FREE_SPACE_RESERVE);
        let error = create(&inputs, &place.out().join(name), &options, None).unwrap_err();
        assert!(
            matches!(error, ArchiveError::InsufficientSpace { .. }),
            "{name}: {error}"
        );
        holds_only(&place.out(), &[], name);
    }
    // Stored files say what they need before anything is written.
    let (tree, single) = (place.tree(), place.file("s.bin", &noise(8, 200_000)));
    let _space = test_space::set(FREE_SPACE_RESERVE + 100_000);
    let zip = CreateOptions {
        compression: CreateCompression::Stored,
        ..options(CreateFormat::Zip, VolumeKind::Native)
    };
    let sevenz = CreateFormat::SevenZip(SevenZipWriteOptions::level(0));
    for (name, options) in [
        ("a.zip", zip),
        ("a.7z", options(sevenz, VolumeKind::Numbered)),
        ("a.tar", options(tar(None), VolumeKind::Numbered)),
        ("a.cab", options(CreateFormat::Cab, VolumeKind::Numbered)),
    ] {
        // A CAB has no empty folder.
        let inputs = if name == "a.cab" { &single } else { &tree };
        let error = create(inputs, &place.out().join(name), &options, None).unwrap_err();
        assert!(
            matches!(error, ArchiveError::InsufficientSpace { needed: Some(needed), .. } if needed > 200_000),
            "{name}: {error}"
        );
        holds_only(&place.out(), &[], name);
    }
}

#[test]
fn a_part_size_or_kind_that_cannot_be_is_refused_before_writing() {
    let place = Place::new();
    let tree = place.tree();
    let refused = |name: &str, options: &CreateOptions| {
        let error = create(&tree, &place.out().join(name), options, None).unwrap_err();
        holds_only(&place.out(), &[], name);
        error.to_string()
    };
    let mut small = options(CreateFormat::Zip, VolumeKind::Native);
    small.volumes = Some(VolumeOptions {
        size: PART - 1,
        kind: VolumeKind::Native,
    });
    assert!(refused("a.zip", &small).contains("at least 64 KiB"));
    let seven = CreateFormat::SevenZip(SevenZipWriteOptions::level(1));
    assert!(refused("a.7z", &options(seven, VolumeKind::Native)).contains("choose numbered parts"));
    let program = CreateFormat::SevenZip(SevenZipWriteOptions {
        self_extracting: true,
        ..SevenZipWriteOptions::level(1)
    });
    assert!(refused("a.exe", &options(program, VolumeKind::Numbered)).contains("one program"));
    let split = options(CreateFormat::Zip, VolumeKind::Native);
    assert!(refused("a.jar", &split).contains(".zip"));
}

/// FAT32 has no file of 4 GiB, and a TAR is one file before it is cut.
#[cfg(unix)]
#[test]
fn a_file_too_large_for_its_file_system_says_so() {
    let error = ArchiveError::from(std::io::Error::from(std::io::ErrorKind::FileTooLarge));
    assert!(error.to_string().contains("FAT32 ends at 4 GiB"), "{error}");
}

/// Each way to write a set, and the archive in volumes that the options of
/// its format ask for.
fn every_set(place: &Place) -> Vec<(&'static str, NewArchiveInputs, CreateOptions)> {
    let rar = CreateFormat::Rar(RarWriteOptions {
        version: RarVersion::Rar5,
        level: 1,
        solid: false,
        volume_size: Some(PART),
        recovery_record: None,
        recovery_volumes: None,
    });
    let mut sets = each_way(place);
    sets.extend([
        (
            "a.tar.gz",
            place.tree(),
            options(tar(Some(StreamFormat::Gzip)), VolumeKind::Numbered),
        ),
        (
            "a.rar",
            place.tree(),
            CreateOptions {
                format: rar,
                ..CreateOptions::default()
            },
        ),
    ]);
    sets
}

fn create_and_open(
    (name, inputs, options): &(&'static str, NewArchiveInputs, CreateOptions),
    place: &Place,
    cancel: &CancellationToken,
    opening: &mut dyn FnMut(CreateProgress),
) -> CreatedFiles {
    create_and_open_archive(
        inputs,
        &place.out().join(name),
        options,
        None,
        &StreamLimits::user_started(),
        cancel,
        &mut |at| {
            if at.phase == CreatePhase::Opening {
                opening(at);
            }
        },
    )
    .unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// The files of a set are read where they are: its limits allow no private
/// copy of them.
#[test]
fn a_new_set_opens_from_its_own_files() {
    let place = Place::new();
    for set in every_set(&place) {
        let name = set.0;
        let mut samples = Vec::new();
        let created = create_and_open(&set, &place, &CancellationToken::new(), &mut |at| {
            samples.push(at);
        });
        assert_eq!(
            samples[0].bytes_total, created.report.bytes_written,
            "{name}"
        );
        let volumes = &created.report.volumes;
        assert!(volumes.len() > 2, "{name}");
        let snapshot = created
            .snapshot
            .unwrap_or_else(|reason| panic!("{name}: {reason}"));
        assert_eq!(
            snapshot.path(),
            created.report.file_to_open(Path::new("elsewhere")),
            "{name}"
        );
        assert_eq!(&snapshot.source_files(), volumes, "{name}");
        tests_clean(&snapshot, name);
        let out = place.0.join("extracted");
        extract_archive(
            &snapshot,
            &ExtractionSelection::All,
            &out,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(
            largest_in(&out),
            200_000,
            "{name}: the file that needs several parts"
        );
        fs::remove_dir_all(&out).unwrap();
        let again = revalidate_archive(
            &snapshot,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        );
        let again = again.unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(again.entries.len(), snapshot.entries.len(), "{name}");
        // A change of a file that is read is noticed.
        let changed = fs::File::options().append(true).open(&volumes[1]).unwrap();
        (&changed).write_all(b"more").unwrap();
        let result = test_archive(
            &snapshot,
            &BTreeSet::new(),
            IntegrityMode::Test,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        );
        assert!(
            matches!(result, Err(ArchiveError::SourceChanged)),
            "{name}: {result:?}"
        );
        // Windows removes no file that is open.
        drop((snapshot, again, changed));
        clear(&place);
    }
}

/// After the files have their names there is an archive, whatever happens to
/// opening it.
#[test]
fn a_set_that_does_not_open_is_reported_as_created() {
    let place = Place::new();
    for set in every_set(&place) {
        let name = set.0;
        let cancel = CancellationToken::new();
        let created = create_and_open(&set, &place, &cancel, &mut |_| cancel.cancel());
        assert_eq!(created.snapshot.unwrap_err(), NotOpened::Canceled, "{name}");
        let volumes = &created.report.volumes;
        let names: Vec<_> = volumes
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        assert!(names.len() > 2, "{name}");
        holds_only(&place.out(), &names, name);
        clear(&place);

        let gone = volumes[1].clone();
        let created = create_and_open(&set, &place, &CancellationToken::new(), &mut |_| {
            let _ = fs::remove_file(&gone);
        });
        let reason = created.snapshot.unwrap_err();
        assert!(
            matches!(
                &reason,
                NotOpened::Failed(ArchiveError::MissingSidecar { .. })
            ),
            "{name}: {reason:?}"
        );
        assert_eq!(created.report.volumes.len(), names.len(), "{name}");
        clear(&place);
    }
}

/// A caller that needs only the files gets them checked, and no private
/// copy of all parts is made.
#[test]
fn files_alone_are_not_opened_again() {
    let place = Place::new();
    for (name, inputs, options) in each_way(&place) {
        let created = create_archive_files(
            &inputs,
            &place.out().join(name),
            &options,
            None,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(created.snapshot.unwrap_err(), NotOpened::NotAsked, "{name}");
        assert!(created.report.volumes.len() > 2, "{name}");
        clear(&place);
    }
}

/// A pass over a set checks the files that hold each entry, not all of
/// them for each entry, and finds a change of any at its end.
#[test]
fn a_volume_that_changes_while_others_are_read_is_found() {
    let place = Place::new();
    let split = options(CreateFormat::Zip, VolumeKind::Native);
    let created = create(&place.tree(), &place.out().join("a.zip"), &split, None).unwrap();
    // The entries of the folder `docs` are on the first volume.
    let last = created.report.volumes[created.report.volumes.len() - 2].clone();
    let mut changed = false;
    let result = test_archive(
        &created.snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {
            if !changed {
                changed = true;
                let mut bytes = fs::read(&last).unwrap();
                bytes[0] ^= 1;
                fs::write(&last, bytes).unwrap();
            }
        },
    );
    assert!(changed);
    assert!(
        !matches!(&result, Ok(report) if report.damaged == 0),
        "{result:?}"
    );
}

/// A part starts with any bytes, also with those that start a split ZIP.
/// The part that is missing is still the one that is named.
#[test]
fn a_missing_part_is_named_from_a_part_that_looks_like_a_split_zip() {
    let place = Place::new();
    let marks = b"PK\x07\x08PK\x03\x04".repeat(30_000);
    let created = create(
        &place.file("marks.bin", &marks),
        &place.out().join("a.tar"),
        &options(tar(None), VolumeKind::Numbered),
        None,
    )
    .unwrap();
    let volumes = created.report.volumes.clone();
    drop(created);
    assert!(fs::read(&volumes[2]).unwrap().starts_with(&marks[..8]));
    fs::remove_file(&volumes[1]).unwrap();
    for part in [&volumes[0], &volumes[2]] {
        let error = open_archive(
            part,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap_err();
        assert!(
            matches!(&error, ArchiveError::MissingSidecar { reference, .. } if reference == "a.tar.002"),
            "{error}"
        );
    }
}

/// Without its last part an archive goes on after what is there, and its own
/// header or its missing end says so. The error names that part, from
/// whichever part the set is opened.
#[test]
fn a_missing_last_part_is_named() {
    let place = Place::new();
    for (name, inputs, options) in each_way(&place) {
        // A TAR and a compressed stream open as far as they go.
        if options.volumes.unwrap().kind == VolumeKind::Native
            || matches!(
                options.format,
                CreateFormat::Tar(_) | CreateFormat::Stream(_)
            )
        {
            continue;
        }
        let created = create(&inputs, &place.out().join(name), &options, None).unwrap();
        let mut volumes = created.report.volumes;
        drop(created.snapshot);
        while volumes.len() > 1 {
            let gone = volumes.pop().unwrap();
            fs::remove_file(&gone).unwrap();
            for part in [volumes.first().unwrap(), volumes.last().unwrap()] {
                let error = open_archive(
                    part,
                    &FilenamePolicy::default(),
                    &ArchiveLimits::default(),
                    &CancellationToken::new(),
                )
                .unwrap_err();
                let ArchiveError::MissingSidecar { reference, .. } = error else {
                    panic!("{name}: {error:?}");
                };
                assert_eq!(Some(reference.as_ref()), gone.file_name().unwrap().to_str());
            }
        }
        clear(&place);
    }
}

/// A last part that is cut is damage: no part after it is missing.
#[test]
fn a_last_part_that_is_cut_is_not_a_missing_one() {
    let place = Place::new();
    let seven = CreateFormat::SevenZip(SevenZipWriteOptions::level(1));
    let options = options(seven, VolumeKind::Numbered);
    let created = create(&place.tree(), &place.out().join("a.7z"), &options, None).unwrap();
    let last = created.report.volumes.last().unwrap();
    let length = fs::metadata(last).unwrap().len();
    let file = fs::File::options().write(true).open(last).unwrap();
    file.set_len(length - 1).unwrap();
    let error = open_archive(
        &created.report.volumes[0],
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap_err();
    assert!(
        matches!(error, ArchiveError::InvalidArchive(_)),
        "{error:?}"
    );
}

/// A whole compressed file whose name only looks like a part's opens alone
/// when the parts that its name asks for are not there. One that is cut asks
/// for them.
#[test]
fn a_whole_stream_named_as_a_part_opens_alone() {
    let place = Place::new();
    let data = noise(8, 50_000);
    for (format, extension) in [
        (StreamFormat::Gzip, "gz"),
        (StreamFormat::Xz, "xz"),
        (StreamFormat::Zstd, "zst"),
    ] {
        let one = CreateOptions {
            format: CreateFormat::Stream(stream(format)),
            ..CreateOptions::default()
        };
        let whole = place.out().join(format!("app.log.{extension}"));
        create(&place.file("app.log", &data), &whole, &one, None).unwrap();
        let bytes = fs::read(&whole).unwrap();
        fs::remove_file(&whole).unwrap();
        let open = |number: &str| {
            open_archive(
                &place.out().join(format!("app.log.{extension}.{number}")),
                &FilenamePolicy::default(),
                &ArchiveLimits::default(),
                &CancellationToken::new(),
            )
        };
        let write = |number: &str, bytes: &[u8]| {
            fs::write(
                place.out().join(format!("app.log.{extension}.{number}")),
                bytes,
            )
            .unwrap();
        };
        write("002", &bytes);
        tests_clean(&open("002").unwrap(), extension);
        // Another one, and none between them.
        write("004", &bytes);
        tests_clean(&open("004").unwrap(), extension);
        write("001", &bytes[..bytes.len() - 1]);
        fs::remove_file(place.out().join(format!("app.log.{extension}.002"))).unwrap();
        for (number, missing) in [("001", "002"), ("004", "002")] {
            if number == "004" {
                write("004", &bytes[..bytes.len() / 2]);
            }
            let error = open(number).unwrap_err();
            let ArchiveError::MissingSidecar { reference, .. } = &error else {
                panic!("{extension}.{number}: {error:?}");
            };
            assert_eq!(
                reference.as_ref() as &str,
                format!("app.log.{extension}.{missing}")
            );
        }
        clear(&place);
    }
}

/// Every format that can be written in parts, with inputs that need one.
fn one_part_of_each(place: &Place) -> Vec<(String, NewArchiveInputs, CreateOptions)> {
    place.file("small.bin", &noise(6, 9_000));
    let small = || plan(&[place.0.join("small.bin")]);
    let wide = |format, kind| CreateOptions {
        volumes: Some(VolumeOptions {
            size: 64 * PART,
            kind,
        }),
        ..options(format, kind)
    };
    let numbered = |format| wide(format, VolumeKind::Numbered);
    let seven = CreateFormat::SevenZip(SevenZipWriteOptions::level(1));
    let rar = |version| CreateOptions {
        format: CreateFormat::Rar(RarWriteOptions {
            version,
            level: 1,
            solid: false,
            volume_size: Some(64 * PART),
            recovery_record: None,
            recovery_volumes: None,
        }),
        ..CreateOptions::default()
    };
    let mut sets = vec![
        (
            "a.zip".to_owned(),
            place.tree(),
            wide(CreateFormat::Zip, VolumeKind::Native),
        ),
        ("a.zip".into(), place.tree(), numbered(CreateFormat::Zip)),
        ("a.7z".into(), place.tree(), numbered(seven)),
        ("a.tar".into(), place.tree(), numbered(tar(None))),
        ("a.cab".into(), small(), numbered(CreateFormat::Cab)),
        (
            "a.wim".into(),
            place.tree(),
            numbered(CreateFormat::Wim(WimWriteOptions::default())),
        ),
        ("a.rar".into(), place.tree(), rar(RarVersion::Rar5)),
        ("b.rar".into(), place.tree(), rar(RarVersion::Rar4)),
    ];
    for format in StreamFormat::ALL {
        let Some(create) = CreateFormat::stream(format) else {
            continue;
        };
        let suffix = format.extension();
        sets.push((format!("small.bin.{suffix}"), small(), numbered(create)));
        let compressed = numbered(tar(Some(format)));
        if compressed.volumes_problem().is_none() {
            sets.push((format!("a.tar.{suffix}"), place.tree(), compressed));
        }
    }
    sets
}

/// A set can need only one part. That part is the archive, whose format some
/// files say only by their name, before the number of the part.
#[test]
fn a_set_of_one_part_opens_and_can_be_changed() {
    let place = Place::new();
    let mut formats = 0;
    for set in one_part_of_each(&place) {
        let (name, inputs, options) = &set;
        let limits = StreamLimits::user_started();
        let cancel = CancellationToken::new();
        let created = create_and_open_archive(
            inputs,
            &place.out().join(name),
            options,
            None,
            &limits,
            &cancel,
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        created
            .snapshot
            .unwrap_or_else(|reason| panic!("{name}, new: {reason}"));
        let path = created
            .report
            .file_to_open(&place.out().join(name))
            .to_owned();
        let open = || {
            open_archive(
                &path,
                &FilenamePolicy::default(),
                &ArchiveLimits::default(),
                &cancel,
            )
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        };
        let snapshot = open();
        tests_clean(&snapshot, name);
        let files = |snapshot: &ArchiveSnapshot| {
            let files = snapshot.entries.iter().filter(|entry| !entry.is_directory);
            files.count()
        };
        assert_eq!(files(&snapshot), created.report.files, "{name}");
        let out = place.0.join("extracted");
        extract_archive(
            &snapshot,
            &ExtractionSelection::All,
            &out,
            &ExtractionLimits::default(),
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        if name.starts_with("small.bin") || name == "a.cab" {
            assert_eq!(
                fs::read(out.join("small.bin")).unwrap(),
                noise(6, 9_000),
                "{name}"
            );
        } else {
            assert_eq!(largest_in(&out), 200_000, "{name}");
        }
        fs::remove_dir_all(&out).unwrap();

        // It is one file, so a change is saved over it.
        let changes = snapshot
            .capabilities()
            .supports(ArchiveCapability::ReplaceArchive);
        let writes = matches!(
            options.format,
            CreateFormat::Zip
                | CreateFormat::SevenZip(_)
                | CreateFormat::Tar(_)
                | CreateFormat::Wim(_)
        ) && !name.ends_with(".tar.br");
        // A RAR volume is not changed, whether it is alone or not, nor is a
        // TAR in Brotli, which has no checksum of its data.
        assert_eq!(changes, writes, "{name}");
        if changes {
            let removed = snapshot
                .entries
                .iter()
                .filter(|entry| entry.name.display.ends_with("noise.bin"))
                .map(|entry| entry.id)
                .collect();
            let staged = StagedFiles::new();
            let saved = save_archive(
                &snapshot,
                super::add_files::no_edits(&removed, &staged),
                SaveTarget::ReplaceSource,
                &limits,
                &cancel,
            )
            .unwrap_or_else(|error| panic!("{name}, saved: {error}"));
            assert_eq!(saved.snapshot.path(), path, "{name}");
            drop(saved);
            let again = open();
            tests_clean(&again, name);
            assert_eq!(files(&again), created.report.files - 1, "{name}");
        }
        drop(snapshot);
        formats += 1;
        clear(&place);
    }
    assert!(formats > 20, "{formats}");
}

/// Linux gives a file on FAT or exFAT another inode number once it has
/// forgotten the first one, which it does with closed files when memory is
/// short. A set is written, checked, published, opened and read all the same.
#[test]
fn a_file_that_gets_another_identity_while_it_is_closed_is_still_the_same() {
    use super::super::stamp::{Forgetting, Identities};
    let place = Place::new();
    for (index, set) in every_set(&place).into_iter().enumerate() {
        let (name, inputs, options) = &set;
        // With and without a change time, which each rename moves.
        let _volume = Forgetting::on(match index % 2 {
            0 => Identities::MadeUp,
            _ => Identities::Unsure,
        });
        let mut last = None;
        let created = create_and_open_archive(
            inputs,
            &place.out().join(name),
            options,
            None,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |at| {
                if last.replace(at.phase) != Some(at.phase) {
                    Forgetting::forget();
                }
            },
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(created.report.volumes.len() > 2, "{name}");
        let snapshot = open_archive(
            &created.report.volumes[0],
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        tests_clean(&snapshot, name);
        drop((snapshot, created));
        clear(&place);
    }
}

/// The same for the reader of a set with more files than it keeps open, and
/// for the one that was opened first. Another file with that length and time
/// is found out.
#[test]
fn the_files_of_a_long_set_are_known_again_after_they_were_closed() {
    use super::super::source::MAX_OPEN_PARTS;
    use super::super::stamp::Forgetting;
    let place = Place::new();
    let inputs = place.file("n.bin", &noise(3, 40 * PART as usize));
    let split = options(CreateFormat::Zip, VolumeKind::Native);
    let created = create(&inputs, &place.out().join("a.zip"), &split, None).unwrap();
    let volumes = created.report.volumes.clone();
    drop(created);
    assert!(volumes.len() > MAX_OPEN_PARTS + 1);
    let _volume = Forgetting::start();
    let snapshot = open_archive(
        &volumes[0],
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let test = || {
        test_archive(
            &snapshot,
            &BTreeSet::new(),
            IntegrityMode::Test,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
    };
    assert_eq!(test().unwrap().damaged, 0);
    Forgetting::forget();
    let known = test();
    let changed = &volumes[1];
    let time = fs::metadata(changed).unwrap().modified().unwrap();
    let mut bytes = fs::read(changed).unwrap();
    bytes[5] ^= 1;
    fs::remove_file(changed).unwrap();
    fs::write(changed, bytes).unwrap();
    let file = fs::File::options().write(true).open(changed).unwrap();
    file.set_modified(time).unwrap();
    Forgetting::forget();
    let other = test();
    assert_eq!(known.unwrap().damaged, 0);
    assert!(
        matches!(other, Err(ArchiveError::SourceChanged)),
        "{other:?}"
    );
}

/// The files and folders to add can be on such a disk too, and there can be
/// more of them than the system remembers until each is read.
#[test]
fn inputs_that_get_another_identity_are_still_the_ones_that_were_chosen() {
    use super::super::stamp::{Forgetting, Identities};
    let place = Place::new();
    #[cfg(unix)]
    {
        fs::create_dir_all(place.0.join("input")).unwrap();
        std::os::unix::fs::symlink("docs/nothing", place.0.join("input/a link")).unwrap();
    }
    fs::create_dir_all(place.0.join("input/more")).unwrap();
    fs::write(place.0.join("input/more/last.txt"), b"the last one").unwrap();
    let seven = CreateFormat::SevenZip(SevenZipWriteOptions::level(1));
    let rar = CreateFormat::Rar(RarWriteOptions {
        version: RarVersion::Rar5,
        level: 1,
        solid: false,
        volume_size: None,
        recovery_record: None,
        recovery_volumes: None,
    });
    let changed = place.0.join("input/more/last.txt");
    let was = fs::metadata(&changed).unwrap().modified().unwrap();
    for (name, format, identities) in [
        ("a.zip", CreateFormat::Zip, Identities::MadeUp),
        ("a.7z", seven, Identities::MadeUp),
        ("a.tar", tar(None), Identities::MadeUp),
        (
            "a.tar.gz",
            tar(Some(StreamFormat::Gzip)),
            Identities::Unsure,
        ),
        (
            "a.wim",
            CreateFormat::Wim(WimWriteOptions::default()),
            Identities::Unsure,
        ),
        ("a.rar", rar, Identities::Unsure),
        ("b.zip", CreateFormat::Zip, Identities::Unsure),
    ] {
        let _volume = Forgetting::on(identities);
        let options = CreateOptions {
            format,
            ..CreateOptions::default()
        };
        let write = |inputs: &NewArchiveInputs, destination: &str| {
            create_and_open_archive(
                inputs,
                &place.out().join(destination),
                &options,
                None,
                &StreamLimits::user_started(),
                &CancellationToken::new(),
                &mut |_| Forgetting::forget(),
            )
        };
        let inputs = plan(&[place.0.join("input")]);
        Forgetting::forget();
        let created = write(&inputs, name).unwrap_or_else(|error| panic!("{name}: {error}"));
        tests_clean(&created.snapshot.unwrap(), name);

        // A file with another length or another time is another file, and so
        // is one that was made at another time. macOS moves the time of the
        // creation back with the other one, and NTFS can give a file the one
        // of the file that had its name just before. So there only the change
        // time tells, and Windows does not say it.
        let tells = cfg!(target_os = "linux") || cfg!(unix) && identities == Identities::Unsure;
        for (bytes, time) in [
            (b"the last one, changed".as_slice(), was),
            (b"the last one", was + std::time::Duration::from_secs(60)),
            (b"another file", was),
        ]
        .into_iter()
        .take(if tells { 3 } else { 2 })
        {
            fs::remove_file(&changed).unwrap();
            fs::write(&changed, bytes).unwrap();
            let file = fs::File::options().write(true).open(&changed).unwrap();
            file.set_modified(time).unwrap();
            drop(file);
            Forgetting::forget();
            let again = place.out().join(format!("b-{name}"));
            let created = write(&inputs, &format!("b-{name}"))
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            // The archive has it as it is now, and says so (#1154).
            let found: Vec<_> = created.report.changed().collect();
            assert_eq!(found, ["input/more/last.txt"], "{name}");
            tests_clean(&created.snapshot.unwrap(), name);
            fs::remove_file(again).unwrap();
            fs::write(&changed, b"the last one").unwrap();
            let file = fs::File::options().write(true).open(&changed).unwrap();
            file.set_modified(was).unwrap();
        }

        // One with other contents and all of the times that a program can set
        // is found by the change time, where the volume has one. Windows says
        // that it is the same file, as it is.
        let planned = plan(&[place.0.join("input")]);
        fs::write(&changed, b"another file").unwrap();
        let file = fs::File::options().write(true).open(&changed).unwrap();
        file.set_modified(was).unwrap();
        drop(file);
        Forgetting::forget();
        let written = write(&planned, &format!("e-{name}"));
        let written = written.unwrap_or_else(|error| panic!("{name}: {error}"));
        // Another way of opening the file can tell more, but not less.
        if cfg!(unix) && matches!(identities, Identities::Unsure) {
            assert!(!written.report.is_complete(), "{name}");
        }

        // So is a folder that was made at another time. A link to the folder
        // that was chosen is not followed, and nothing in it is packed.
        let (folder, aside) = (place.0.join("input/more"), place.0.join("aside"));
        fs::rename(&folder, &aside).unwrap();
        for link in [false, true] {
            if link && cfg!(not(unix)) {
                continue;
            }
            #[cfg(unix)]
            if link {
                std::os::unix::fs::symlink(&aside, &folder).unwrap();
            }
            if !link {
                fs::create_dir(&folder).unwrap();
                fs::copy(aside.join("last.txt"), folder.join("last.txt")).unwrap();
            }
            Forgetting::forget();
            let created = write(&inputs, &format!("c-{name}"))
                .unwrap_or_else(|error| panic!("{name}, link {link}: {error}"));
            fs::remove_file(place.out().join(format!("c-{name}"))).unwrap();
            assert!(!created.report.is_complete(), "{name}, link {link}");
            let inside = (created.snapshot.unwrap().entries.iter())
                .filter(|entry| entry.name.display.starts_with("input/more"))
                .count();
            assert_eq!(inside, if link { 0 } else { 2 }, "{name}, link {link}");
            if link {
                fs::remove_file(&folder).unwrap();
            } else {
                fs::remove_dir_all(&folder).unwrap();
            }
        }
        fs::rename(&aside, &folder).unwrap();
        // A folder has another length and time once something is put into it.
        let inputs = plan(&[place.0.join("input")]);
        fs::write(folder.join("since.txt"), b"not planned").unwrap();
        Forgetting::forget();
        write(&inputs, &format!("d-{name}")).unwrap_or_else(|error| panic!("{name}: {error}"));
        fs::remove_file(folder.join("since.txt")).unwrap();
    }
}
