//! Cabinets of InstallShield, `ISc(`: the fixtures, and sets built here.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use flate2::{Compress, Compression, FlushCompress};
use md5::{Digest as _, Md5};

use super::super::{CAB, DEFLATE, PROVIDER, STORED};
use super::{direct, fixture, holds_what_is_recorded};
use crate::archive::members::test_support::{
    Folder, cancel_inside, copy, detail, entry, extract_refusal, names, open_with, read, test,
};
use crate::archive::registry::{builtin_registry, open_archive_for_preview, preview_entry};
use crate::archive::source::{
    OpenRequest, SidecarPolicy, SidecarReference, TraversalBudget, TraversalLimits,
};
use crate::archive::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryVerdict, FilenameChoice,
    FilenameEncoding, FilenamePolicy, OpenProgressSink, StreamLimits, TestOutcome,
};

const SPLIT: u16 = 1;
const OBFUSCATED: u16 = 2;
const COMPRESSED: u16 = 4;
const INVALID: u16 = 8;

/// Where the list or the data of a file of the set starts.
const START: usize = 0x80;

/// A file of a set, with the fields a test changes.
#[derive(Clone)]
struct File {
    folder: u16,
    name: &'static [u8],
    stored: Vec<u8>,
    size: u64,
    flags: u16,
    md5: [u8; 16],
    /// Added to where the data is.
    moved: u64,
    /// The record with the data, counted from 0.
    link: Option<u32>,
    /// The data lies beside the cabinet.
    loose: bool,
}

impl File {
    fn plain(name: &'static [u8], data: &[u8]) -> Self {
        Self {
            folder: 0,
            name,
            stored: data.to_vec(),
            size: data.len() as u64,
            flags: 0,
            md5: Md5::digest(data).into(),
            moved: 0,
            link: None,
            loose: false,
        }
    }

    fn packed(name: &'static [u8], data: &[u8]) -> Self {
        Self {
            stored: chunks(data, 3000, true),
            flags: COMPRESSED,
            ..Self::plain(name, data)
        }
    }
}

/// `size` bytes of `data` in each chunk of Deflate, which is flushed and not
/// finished, with its length before it or without.
fn chunks(data: &[u8], size: usize, lengths: bool) -> Vec<u8> {
    let mut stored = Vec::new();
    for plain in data.chunks(size) {
        let mut chunk = Vec::with_capacity(plain.len() + 1024);
        Compress::new(Compression::best(), false)
            .compress_vec(plain, &mut chunk, FlushCompress::Sync)
            .unwrap();
        if lengths {
            stored.extend(u16::try_from(chunk.len()).unwrap().to_le_bytes());
        }
        stored.extend(chunk);
    }
    stored
}

fn obfuscated(mut file: File) -> File {
    for (byte, seed) in file.stored.iter_mut().zip((0..0x47).cycle()) {
        *byte = byte.wrapping_add(seed).rotate_left(2) ^ 0xd5;
    }
    file.flags |= OBFUSCATED;
    file
}

/// A set of files.
#[derive(Clone)]
struct Set {
    major: u32,
    folders: Vec<&'static [u8]>,
    files: Vec<File>,
    /// The name of a group, its first and its last file.
    groups: Vec<(&'static [u8], u32, u32)>,
    /// The bytes of data in a volume.
    volume: usize,
}

/// Where a file is, in the volume it starts in.
#[derive(Clone, Copy, Default)]
struct At {
    volume: u16,
    offset: u64,
    split: bool,
}

#[derive(Default)]
struct Volume {
    data: Vec<u8>,
    first: u32,
    last: u32,
    first_part: (u64, u64),
    last_part: (u64, u64),
}

impl Set {
    fn new(major: u32, files: Vec<File>) -> Self {
        Self {
            major,
            folders: vec![b"", b"SUB\\DEEP"],
            files,
            groups: Vec::new(),
            volume: usize::MAX,
        }
    }

    /// Sets from before version 5 have the list in the first volume.
    fn own_list(&self) -> bool {
        self.major < 5
    }

    fn word(&self) -> u32 {
        match self.major {
            0 => 0x0100_0004,
            major @ 1..=15 => 0x0100_0000 | major << 12,
            major => 0x0400_0000 | (major * 100),
        }
    }

    fn text(&self, name: &[u8]) -> Vec<u8> {
        if self.major < 17 {
            return [name, b"\0"].concat();
        }
        std::str::from_utf8(name)
            .unwrap()
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    fn common(&self, list: usize) -> Vec<u8> {
        let mut bytes = b"ISc(".to_vec();
        for word in [self.word(), 0, START as u32, list as u32] {
            bytes.extend(word.to_le_bytes());
        }
        bytes
    }

    fn list(&self, places: &[At]) -> Vec<u8> {
        // The names of the groups and their files.
        let lists = 0x15a + 71 * 4;
        let mut bytes = vec![0; lists];
        for (number, &(name, first, last)) in self.groups.iter().enumerate() {
            let text = bytes.len() as u32;
            bytes.extend(self.text(name));
            let group = bytes.len() as u32;
            bytes.extend(text.to_le_bytes());
            bytes.extend(vec![0; if self.major <= 5 { 0x48 } else { 0x12 }]);
            bytes.extend(first.to_le_bytes());
            bytes.extend(last.to_le_bytes());
            let node = bytes.len() as u32;
            for word in [text, group, 0] {
                bytes.extend(word.to_le_bytes());
            }
            let list = 0x3e + 4 * number;
            bytes[list..list + 4].copy_from_slice(&node.to_le_bytes());
        }
        let table = bytes.len();
        let old = self.major <= 5;
        let record = if old { 0x3a } else { 0x57 };
        let slots = self.folders.len() + if old { self.files.len() } else { 0 };
        let records = 4 * slots;
        let names_at = records + record * self.files.len();
        let mut strings = Vec::new();
        let mut string = |name: &[u8]| {
            let at = (names_at + strings.len()) as u32;
            strings.extend(self.text(name));
            at
        };
        let mut rows = Vec::new();
        for folder in &self.folders {
            rows.extend(string(folder).to_le_bytes());
        }
        if old {
            for index in 0..self.files.len() {
                rows.extend(((records + record * index) as u32).to_le_bytes());
            }
        }
        for (file, at) in self.files.iter().zip(places) {
            let name = string(file.name);
            let offset = at.offset.wrapping_add(file.moved);
            let packed = file.stored.len() as u64;
            // Version 5 has no mark on a file that goes on.
            let flags = file.flags
                | if at.split && self.major != 5 {
                    SPLIT
                } else {
                    0
                };
            // 24 December 2026, 13:14:16.
            let (date, time) = (0x5d98_u16, 0x69c8_u16);
            if old {
                rows.extend(name.to_le_bytes());
                rows.extend(u32::from(file.folder).to_le_bytes());
                rows.extend(flags.to_le_bytes());
                rows.extend((file.size as u32).to_le_bytes());
                rows.extend((packed as u32).to_le_bytes());
                rows.extend(0x21_u32.to_le_bytes());
                rows.extend(date.to_le_bytes());
                rows.extend([0; 2]);
                rows.extend(time.to_le_bytes());
                rows.extend([0; 10]);
                rows.extend((offset as u32).to_le_bytes());
                rows.extend(file.md5);
            } else {
                rows.extend(flags.to_le_bytes());
                for word in [file.size, packed, offset] {
                    rows.extend(word.to_le_bytes());
                }
                rows.extend(file.md5);
                rows.extend([0; 16]);
                rows.extend(name.to_le_bytes());
                rows.extend(file.folder.to_le_bytes());
                rows.extend(0x21_u32.to_le_bytes());
                rows.extend(date.to_le_bytes());
                rows.extend(time.to_le_bytes());
                rows.extend([0; 4]);
                rows.extend(file.link.unwrap_or(0).to_le_bytes());
                rows.extend([0; 4]);
                rows.push(u8::from(file.link.is_some()));
                rows.extend(at.volume.to_le_bytes());
            }
        }
        rows.extend(strings);
        for (at, value) in [
            (0x0c, table),
            (0x14, rows.len()),
            (0x18, rows.len()),
            (0x1c, self.folders.len()),
            (0x28, self.files.len()),
            (0x2c, records),
        ] {
            bytes[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
        }
        bytes.extend(rows);
        bytes
    }

    /// The volumes, and where each file is.
    fn volumes(&self) -> (Vec<Volume>, Vec<At>) {
        let list = self
            .own_list()
            .then(|| self.list(&vec![At::default(); self.files.len()]).len());
        let start = |number: usize| (START + list.filter(|_| number == 1).unwrap_or(0)) as u64;
        let mut volumes = vec![Volume::default()];
        let mut places = Vec::new();
        for (index, file) in (0_u32..).zip(&self.files) {
            if let Some(link) = file.link {
                places.push(places[link as usize]);
                continue;
            }
            if volumes.last().unwrap().data.len() >= self.volume && !file.stored.is_empty() {
                volumes.push(Volume {
                    first: index,
                    ..Volume::default()
                });
            }
            let number = volumes.len();
            let mut at = At {
                volume: number as u16,
                offset: start(number) + volumes[number - 1].data.len() as u64,
                split: false,
            };
            let mut left = file.stored.as_slice();
            if file.loose {
                left = &[];
            }
            loop {
                let number = volumes.len();
                let volume = volumes.last_mut().unwrap();
                let count = left.len().min(self.volume - volume.data.len());
                let part = (start(number) + volume.data.len() as u64, count as u64);
                volume.data.extend_from_slice(&left[..count]);
                volume.last = index;
                left = &left[count..];
                if at.split {
                    volume.first_part = part;
                }
                if left.is_empty() {
                    break;
                }
                volume.last_part = part;
                at.split = true;
                volumes.push(Volume {
                    first: index,
                    ..Volume::default()
                });
            }
            places.push(at);
        }
        (volumes, places)
    }

    /// The files of the set, by their names.
    fn build(&self) -> Vec<(String, Vec<u8>)> {
        let (volumes, places) = self.volumes();
        let list = self.list(&places);
        let mut set = Vec::new();
        if !self.own_list() {
            let mut header = self.common(list.len());
            header.resize(START, 0);
            header.extend_from_slice(&list);
            set.push(("data1.hdr".into(), header));
        }
        for (number, volume) in (1..).zip(volumes) {
            let own = self.own_list() && number == 1;
            let mut bytes = self.common(if own { list.len() } else { 0 });
            let data = START + if own { list.len() } else { 0 };
            bytes.extend((data as u64).to_le_bytes());
            bytes.extend(volume.first.to_le_bytes());
            bytes.extend(volume.last.to_le_bytes());
            for part in [volume.first_part, volume.last_part] {
                for value in [part.0, 0, part.1] {
                    if self.major <= 5 {
                        bytes.extend((value as u32).to_le_bytes());
                    } else {
                        bytes.extend(value.to_le_bytes());
                    }
                }
            }
            bytes.resize(START, 0);
            if own {
                bytes.extend_from_slice(&list);
            }
            bytes.extend(volume.data);
            set.push((format!("data{number}.cab"), bytes));
        }
        set
    }

    /// Write the set to a folder of its own, and give the path of the file
    /// with the list.
    fn write(&self) -> (Folder, PathBuf) {
        write(&self.build())
    }

    fn open(&self) -> (Folder, ArchiveSnapshot) {
        let (folder, path) = self.write();
        let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
        (folder, snapshot)
    }
}

fn write(set: &[(String, Vec<u8>)]) -> (Folder, PathBuf) {
    let folder = Folder::new();
    let paths: Vec<PathBuf> = set
        .iter()
        .map(|(name, bytes)| folder.write(name, bytes))
        .collect();
    let first = paths[0].clone();
    (folder, first)
}

fn beside(path: &Path, name: &str) -> PathBuf {
    path.parent().unwrap().join(name)
}

/// Bytes that Deflate makes little smaller.
fn noise(count: usize) -> Vec<u8> {
    let mut state = 0x2545_f491_u32;
    std::iter::repeat_with(|| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as u8
    })
    .take(count)
    .collect()
}

fn invalid_archive(error: &ArchiveError) -> bool {
    matches!(error, ArchiveError::InvalidArchive(_))
}

fn copy_error(snapshot: &ArchiveSnapshot, id: u64) -> ArchiveError {
    copy(
        snapshot,
        id,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut std::io::sink(),
    )
    .unwrap_err()
}

/// A set opens from its header and from each of its volumes, and is the
/// same set each time.
#[test]
fn installshield_cabinets_open_from_any_file_of_the_set() {
    for (version, folder) in [("5 (0x01005000)", "v5"), ("7 (0x01007000)", "v7")]
        .into_iter()
        .chain([("17 (0x040006a4)", "v17")])
    {
        let mut revisions = Vec::new();
        for name in ["data1.hdr", "data1.cab", "data2.cab"] {
            let snapshot = direct(&format!("{folder}/{name}"));
            assert_eq!(snapshot.capabilities.format.id, CAB, "{folder}");
            assert_eq!(snapshot.capabilities.provider, PROVIDER, "{folder}");
            assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
            holds_what_is_recorded(&snapshot, &format!("{folder}/data1.hdr"));
            assert_eq!(
                detail(&snapshot, None, "InstallShield version").as_deref(),
                Some(version)
            );
            assert_eq!(
                detail(&snapshot, None, "Volumes").as_deref(),
                Some("data1.cab, data2.cab")
            );
            assert_eq!(snapshot.source_files().len(), 3);
            let report = test(&snapshot);
            assert!(
                matches!(report.outcome, TestOutcome::Verified),
                "{report:?}"
            );
            revisions.push(snapshot.metadata_revision.clone());
        }
        assert!(
            revisions.iter().all(|revision| *revision == revisions[0]),
            "{folder}: {revisions:?}"
        );
    }
}

#[test]
fn installshield_cabinets_show_groups_folders_and_attributes() {
    let mut hidden = File::plain(b"NO DATA", b"x");
    hidden.flags = INVALID;
    for major in [0, 5, 6, 7, 17] {
        let mut set = Set::new(
            major,
            vec![
                File::packed(b"readme.txt", b"read"),
                hidden.clone(),
                File {
                    folder: 1,
                    ..File::plain(b"readme.txt", b"other")
                },
                File::plain(b"alone", b""),
            ],
        );
        set.groups = vec![
            (b"<Support>English: Files.", 0, 1),
            (b"Program", 0, 2),
            // A group without files, as InstallShield writes it.
            (b"None", u32::MAX, u32::MAX),
        ];
        let (_folder, snapshot) = set.open();
        assert_eq!(
            names(&snapshot),
            [
                "_Support_English_ Files_/readme.txt",
                "Program/SUB/DEEP/readme.txt",
                "alone"
            ],
            "{major}"
        );
        for (id, plain) in [(0, "read"), (1, "other"), (2, "")] {
            assert_eq!(read(&snapshot, id).unwrap(), plain.as_bytes(), "{major}");
        }
        let first = &snapshot.entries[0];
        assert_eq!(first.modified.as_deref(), Some("2026-12-24 13:14:16"));
        assert_eq!(first.container.codec.as_deref(), Some(DEFLATE));
        assert_eq!(snapshot.entries[1].container.codec.as_deref(), Some(STORED));
        let fact = |entry, label| detail(&snapshot, entry, label);
        assert_eq!(
            fact(Some(0), "File group").as_deref(),
            Some("<Support>English: Files.")
        );
        assert_eq!(fact(Some(2), "File group"), None);
        assert_eq!(
            fact(Some(0), "Attributes").as_deref(),
            Some("read-only, archive")
        );
        assert_eq!(fact(Some(0), "Data").as_deref(), Some("Volume 1"));
        assert_eq!(fact(None, "Records without a file").as_deref(), Some("1"));
        // Only sets from before version 5 have no MD5.
        let checked = first.container.checksums.len();
        assert_eq!(checked, usize::from(major >= 5), "{major}");
        let report = test(&snapshot);
        assert_eq!(report.damaged, 0, "{report:?}");
        assert_eq!(report.unverified, if major < 5 { 3 } else { 0 });
    }
}

/// The names of a set before version 17 are bytes in a code page that is
/// not recorded. Later ones are UTF-16.
#[test]
fn installshield_cabinet_names_can_be_read_in_a_chosen_encoding() {
    // "Привет" in CP1251 and in UTF-8.
    let old = Set::new(7, vec![File::plain(b"\xcf\xf0\xe8\xe2\xe5\xf2", b"1")]);
    let (_folder, snapshot) = old.open();
    let policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::Windows1251),
            ..FilenameChoice::default()
        },
        ..FilenamePolicy::default()
    };
    let entries = snapshot
        .session
        .reinterpret(
            &policy,
            &CancellationToken::new(),
            &OpenProgressSink::default(),
        )
        .unwrap();
    assert_eq!(entries[0].name.shown(), "Привет");
    let new = Set::new(17, vec![File::plain("Привет".as_bytes(), b"1")]);
    assert_eq!(names(&new.open().1), ["Привет"]);
}

/// Files that go on in the next volume, one of them over three volumes, with
/// chunks and lengths cut in the middle.
#[test]
fn installshield_cabinet_files_are_joined_over_volumes() {
    let data = noise(9000);
    for major in [0, 5, 7, 17] {
        let mut set = Set::new(
            major,
            vec![
                File::plain(b"first", &data[..500]),
                File::packed(b"packed", &data),
                obfuscated(File::plain(b"plain", &data[..4000])),
                obfuscated(File::packed(b"both", &data[..2000])),
                File::plain(b"last", b"end"),
            ],
        );
        set.volume = 4000;
        let (_folder, path) = set.write();
        assert!(beside(&path, "data4.cab").exists());
        let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
        for (id, plain) in [
            (0, &data[..500]),
            (1, &data),
            (2, &data[..4000]),
            (3, &data[..2000]),
            (4, b"end"),
        ] {
            assert_eq!(read(&snapshot, id).unwrap(), plain, "{major} {id}");
        }
        assert_eq!(
            detail(&snapshot, Some(1), "Data").as_deref(),
            Some("Volumes 1 to 3")
        );
    }
}

/// Some of the oldest sets leave the lengths of the chunks out.
#[test]
fn old_installshield_cabinets_can_have_one_stream_without_lengths() {
    let data = noise(9000);
    let long = vec![b'A'; 1 << 20];
    let set = Set::new(
        0,
        vec![
            File {
                stored: chunks(&data, 3000, false),
                ..File::packed(b"stream", &data)
            },
            File {
                stored: chunks(&long, 1 << 20, false),
                ..File::packed(b"long", &long)
            },
            File::packed(b"chunks", &data),
        ],
    );
    let (_folder, snapshot) = set.open();
    assert_eq!(read(&snapshot, 0).unwrap(), data);
    assert_eq!(read(&snapshot, 2).unwrap(), data);
    let mut output = Vec::new();
    let limits = StreamLimits::user_started();
    copy(
        &snapshot,
        1,
        &limits,
        &CancellationToken::new(),
        &mut output,
    )
    .unwrap();
    assert_eq!(output, long);
}

/// Media with loose files have the packed bytes beside the cabinet, padded
/// to the length of the unpacked file or cut inside the last empty block.
#[test]
fn files_beside_an_installshield_cabinet_are_read_and_named() {
    let text = vec![b'A'; 5000];
    let small = b"xy";
    let mut set = Set::new(
        0,
        vec![
            File {
                loose: true,
                folder: 1,
                ..File::packed(b"TEXT.HLP", &text)
            },
            File {
                loose: true,
                ..File::packed(b"MISSING", &text)
            },
            File {
                loose: true,
                ..File::packed(b"..\\EVIL", &text)
            },
            File {
                loose: true,
                ..File::plain(b"SMALL", small)
            },
        ],
    );
    set.groups = vec![(b"Files", 0, 3)];
    let (_folder, path) = set.write();
    let mut padded = set.files[0].stored.clone();
    padded.resize(text.len(), 0);
    // The folder is written in another case than in the list.
    std::fs::create_dir_all(beside(&path, "Sub/deep")).unwrap();
    std::fs::write(beside(&path, "Sub/deep/text.hlp"), padded).unwrap();
    std::fs::write(beside(&path, "SMALL"), small).unwrap();
    std::fs::write(
        beside(path.parent().unwrap(), "EVIL"),
        b"not a file of the set",
    )
    .unwrap();
    let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
    std::fs::remove_file(beside(path.parent().unwrap(), "EVIL")).unwrap();
    assert_eq!(names(&snapshot)[0], "Files/SUB/DEEP/TEXT.HLP");
    assert_eq!(read(&snapshot, 0).unwrap(), text);
    assert_eq!(read(&snapshot, 3).unwrap(), small);
    assert_eq!(
        detail(&snapshot, Some(0), "Data").as_deref(),
        Some("Beside the cabinet, as “SUB/DEEP/TEXT.HLP”")
    );
    assert_eq!(
        detail(&snapshot, None, "Files beside the cabinet").as_deref(),
        Some("2")
    );
    for (id, reason) in [(1, "“MISSING”, and is missing"), (2, "is not read")] {
        let error = copy_error(&snapshot, id);
        assert!(
            matches!(&error, ArchiveError::Unsupported(text) if text.contains(reason)),
            "{error:?}"
        );
    }
    // They are no part of the set, so nothing moves them with it.
    assert!(snapshot.session.has_shared_inputs());
    // A file that changes is not read as if it were the same.
    std::fs::File::create(beside(&path, "SMALL"))
        .unwrap()
        .write_all(b"changed")
        .unwrap();
    assert!(matches!(
        copy_error(&snapshot, 3),
        ArchiveError::SourceChanged
    ));
}

#[cfg(unix)]
#[test]
fn a_link_beside_an_installshield_cabinet_is_not_followed() {
    let text = vec![b'A'; 100];
    let set = Set::new(
        0,
        vec![File {
            loose: true,
            ..File::packed(b"LINK", &text)
        }],
    );
    let (_folder, path) = set.write();
    std::os::unix::fs::symlink("/etc/hosts", beside(&path, "LINK")).unwrap();
    let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
    let error = copy_error(&snapshot, 0);
    assert!(
        matches!(&error, ArchiveError::Unsupported(text) if text.contains("link")),
        "{error:?}"
    );
}

/// A set asks for what it needs by name, and reads the file the user chose.
#[test]
fn an_installshield_cabinet_names_the_file_that_is_missing() {
    let data = noise(9000);
    for major in [0, 5, 7] {
        let files = vec![File::plain(b"one", &data), File::plain(b"two", b"2")];
        let mut set = Set::new(major, files);
        set.volume = 4000;
        let all = set.build();
        for number in [2, 3] {
            let lost = format!("data{number}.cab");
            let kept: Vec<_> = all
                .iter()
                .filter(|(name, _)| *name != lost)
                .cloned()
                .collect();
            let (_folder, path) = write(&kept);
            let error = open_with(&path, &ArchiveLimits::default()).unwrap_err();
            let ArchiveError::MissingSidecar {
                kind, reference, ..
            } = &error
            else {
                panic!("{major} {lost}: {error:?}");
            };
            assert_eq!(
                (kind.clone(), reference),
                (format!("volume {number}"), &lost)
            );
            // The user has it in another folder and with another name.
            let elsewhere = Folder::new();
            let bytes = &all.iter().find(|(name, _)| *name == lost).unwrap().1;
            let chosen = elsewhere.write("disk", bytes);
            let mut sidecars = SidecarPolicy::siblings_of(&path);
            sidecars.approve(&SidecarReference::Stored(lost), chosen);
            let policy = FilenamePolicy::default();
            let limits = ArchiveLimits::default();
            let budget =
                TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new());
            let mut request = OpenRequest::new(&policy, &limits, &budget);
            request.sidecars = Some(&sidecars);
            let snapshot = builtin_registry().open_request(&path, &request).unwrap();
            assert_eq!(read(&snapshot, 0).unwrap(), data, "{major}");
        }
    }
    // A volume without its header, which older sets do not have.
    let set = Set::new(7, vec![File::plain(b"one", &data)]);
    let volume = set.build().remove(1);
    let (_folder, path) = write(&[volume]);
    let error = open_with(&path, &ArchiveLimits::default()).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::MissingSidecar { kind, reference, .. }
            if kind == "header file" && reference == "data1.hdr"),
        "{error:?}"
    );
    // A file that is no volume of the set.
    let other = Set::new(17, vec![File::plain(b"one", &data)]).build();
    let mut mixed = set.build();
    mixed[1] = other[1].clone();
    let (_folder, path) = write(&mixed);
    let error = open_with(&path, &ArchiveLimits::default()).unwrap_err();
    assert!(invalid_archive(&error), "{error:?}");
}

/// No key and no password is known for these files, and no sample of an
/// encrypted one. What the flags say is not guessed.
#[test]
fn an_installshield_file_with_unknown_flags_is_named_and_not_read() {
    for major in [0, 7] {
        let set = Set::new(
            major,
            vec![
                File {
                    flags: COMPRESSED | 0x10,
                    ..File::packed(b"secret", b"data")
                },
                File::packed(b"open", b"data"),
            ],
        );
        let (_folder, snapshot) = set.open();
        let error = copy_error(&snapshot, 0);
        assert!(
            matches!(&error, ArchiveError::Unsupported(text)
                if text.contains("0x10") && text.contains("encrypted")),
            "{error:?}"
        );
        assert_eq!(read(&snapshot, 1).unwrap(), b"data");
        let report = test(&snapshot);
        assert_eq!(report.damaged, 0, "{report:?}");
        assert!(
            matches!(&report.entries[0].verdict, EntryVerdict::Unsupported { reason }
                if reason.contains("encrypted")),
            "{report:?}"
        );
    }
}

#[test]
fn an_installshield_file_is_compared_with_its_md5() {
    for major in [5, 7, 17] {
        let set = Set::new(
            major,
            vec![
                File {
                    md5: [7; 16],
                    ..File::packed(b"wrong", b"data")
                },
                File {
                    md5: [0; 16],
                    ..File::packed(b"none", b"data")
                },
                File::packed(b"right", b"data"),
            ],
        );
        let (_folder, snapshot) = set.open();
        let error = copy_error(&snapshot, 0);
        assert!(
            matches!(&error, ArchiveError::InvalidArchive(text) if text.contains("MD5")),
            "{error:?}"
        );
        assert_eq!(read(&snapshot, 1).unwrap(), b"data");
        let report = test(&snapshot);
        assert_eq!((report.damaged, report.unverified), (1, 1), "{report:?}");
        assert!(
            snapshot.session.checks()[0].contains("2 of the 3 files"),
            "{:?}",
            snapshot.session.checks()
        );
    }
}

/// A record can point to the data of an earlier one, and only an earlier
/// one, so links end.
#[test]
fn installshield_links_lead_to_earlier_files() {
    let link = |name, to| File {
        link: Some(to),
        ..File::plain(name, b"")
    };
    let mut set = Set::new(
        7,
        vec![
            File::packed(b"data", b"shared"),
            link(b"one", 0),
            link(b"two", 1),
        ],
    );
    let (_folder, snapshot) = set.open();
    for id in 0..3 {
        assert_eq!(read(&snapshot, id).unwrap(), b"shared");
        assert_eq!(snapshot.entries[id as usize].size, 6);
    }
    // One that leads to itself is damage.
    set.files.truncate(2);
    let mut files = set.build();
    let table = {
        let header = &files[0].1;
        START + u32::from_le_bytes(header[START + 0x0c..][..4].try_into().unwrap()) as usize
    };
    let second = table + 8 + 0x57;
    files[0].1[second + 76..second + 80].copy_from_slice(&1_u32.to_le_bytes());
    let (_folder, path) = write(&files);
    let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
    assert_eq!(names(&snapshot), ["data"]);
    assert!(snapshot.warnings[0].contains("links to no earlier one"));
    assert!(matches!(test(&snapshot).outcome, TestOutcome::Damaged));
}

#[test]
fn installshield_cabinet_dangerous_names_are_not_extracted() {
    for (folder, name) in [
        (b"".as_slice(), b"..\\..\\EVIL".as_slice()),
        (b"A\\..\\..\\..", b"EVIL"),
        (b"", b"\\EVIL"),
        (b"C:", b"EVIL"),
        (b"", b"../../EVIL"),
    ] {
        let mut set = Set::new(7, vec![File::plain(name, b"1")]);
        set.folders = vec![folder];
        let (_folder, snapshot) = set.open();
        assert_eq!(read(&snapshot, 0).unwrap(), b"1");
        let error = extract_refusal(&snapshot);
        assert!(
            matches!(error, ArchiveError::UnsafeEntryPath { .. }),
            "{name:?}: {error:?}"
        );
    }
    // The name of a group is one folder, whatever is in it.
    let mut set = Set::new(7, vec![File::plain(b"FILE", b"1")]);
    set.groups = vec![(b"..", 0, 0)];
    assert_eq!(names(&set.open().1), ["__/FILE"]);
    set.groups = vec![(b"/../..\\x", 0, 0)];
    assert_eq!(names(&set.open().1), ["_.._.._x/FILE"]);
}

#[test]
fn installshield_cabinet_offsets_and_lengths_past_the_end() {
    for major in [0, 5, 7, 17] {
        let data = noise(5000);
        let good = File::packed(b"good", &data);
        let cut = |by: usize| File {
            stored: good.stored[..good.stored.len() - by].to_vec(),
            ..good.clone()
        };
        let mut set = Set::new(
            major,
            vec![
                File {
                    moved: 1 << 30,
                    ..good.clone()
                },
                File {
                    size: 4999,
                    ..good.clone()
                },
                File {
                    size: 5001,
                    ..good.clone()
                },
                File {
                    size: u32::MAX.into(),
                    ..good.clone()
                },
                cut(1),
                File {
                    stored: vec![0xff; 40],
                    ..good.clone()
                },
                File {
                    stored: Vec::new(),
                    ..good.clone()
                },
                good.clone(),
            ],
        );
        // Data that starts at the end of the volume is a loose file in the
        // oldest sets.
        set.files.push(File::plain(b"end", b"end"));
        let (_folder, snapshot) = set.open();
        for id in 0..7 {
            let error = copy_error(&snapshot, id);
            assert!(invalid_archive(&error), "{major} {id}: {error:?}");
        }
        assert_eq!(read(&snapshot, 7).unwrap(), data);
        let report = test(&snapshot);
        assert_eq!(report.damaged, 7, "{report:?}");
    }
}

/// The fields of the header, one after another, with the highest number.
#[test]
fn installshield_cabinet_headers_are_checked_against_the_file() {
    for major in [0, 5, 7, 17] {
        let mut set = Set::new(major, vec![File::packed(b"good", b"data")]);
        set.groups = vec![(b"Group", 0, 0)];
        let files = set.build();
        for (at, opens) in [
            (12, false),
            (16, false),
            (START + 0x0c, false),
            (START + 0x14, false),
            (START + 0x1c, false),
            (START + 0x28, false),
            // Damaged groups leave the files where they are.
            (START + 0x3e, true),
        ] {
            let mut changed = files.clone();
            changed[0].1[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
            let (_folder, path) = write(&changed);
            match open_with(&path, &ArchiveLimits::default()) {
                Ok(snapshot) => {
                    assert!(opens, "{major} {at:#x}");
                    assert_eq!(names(&snapshot), ["good"]);
                    assert!(snapshot.warnings[0].contains("file groups"));
                }
                Err(error) => {
                    assert!(!opens, "{major} {at:#x}: {error:?}");
                    assert!(invalid_archive(&error), "{major} {at:#x}: {error:?}");
                }
            }
        }
        // A list of groups that leads back to itself.
        let mut looped = files.clone();
        let head = START + 0x3e;
        let node = u32::from_le_bytes(looped[0].1[head..head + 4].try_into().unwrap());
        let next = START + node as usize + 8;
        looped[0].1[next..next + 4].copy_from_slice(&node.to_le_bytes());
        let (_folder, path) = write(&looped);
        let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
        assert!(snapshot.warnings[0].contains("file groups"));
    }
}

#[test]
fn installshield_cabinet_limits_stop_the_list_and_the_output() {
    let path = fixture("v7/data1.hdr");
    for limits in [
        ArchiveLimits {
            max_entries: 1,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_read_bytes: 24,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_metadata_bytes: 1000,
            ..ArchiveLimits::default()
        },
        // The list itself fits, and what it says about the files does not.
        ArchiveLimits {
            max_metadata_bytes: 1250,
            ..ArchiveLimits::default()
        },
    ] {
        let error = open_with(&path, &limits).unwrap_err();
        assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    }
    let snapshot = direct("v7/data1.hdr");
    let lines = entry(&snapshot, "Program_Files/lines.txt").id;
    for limits in [
        StreamLimits {
            max_entry_bytes: 5049,
            ..StreamLimits::user_started()
        },
        StreamLimits {
            max_total_bytes: 5049,
            ..StreamLimits::user_started()
        },
    ] {
        let cancel = CancellationToken::new();
        let error = copy(&snapshot, lines, &limits, &cancel, &mut Vec::new()).unwrap_err();
        assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    }
}

/// A chunk of at most 64 KiB can unpack to 64 MiB.
#[test]
fn an_installshield_file_that_unpacks_to_much_respects_the_limits() {
    const SIZE: usize = 32 << 20;
    let data = vec![b'A'; SIZE];
    let set = Set::new(
        7,
        vec![File {
            stored: chunks(&data, SIZE, true),
            ..File::packed(b"BOMB", &data)
        }],
    );
    assert!(set.files[0].stored.len() < SIZE / 900);
    let (_folder, snapshot) = set.open();
    let limits = ArchiveLimits {
        max_preview_bytes: 1 << 20,
        ..ArchiveLimits::default()
    };
    let error = preview_entry(&snapshot, 0, &limits, &CancellationToken::new()).unwrap_err();
    assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    let needed = snapshot.session.copy_workspace(0).unwrap();
    assert!(needed <= 512 * 1024, "{needed}");
    // The same data with a small size in the list stops at that size.
    let mut small = set;
    small.files[0].size = 1000;
    let (_folder, snapshot) = small.open();
    assert!(invalid_archive(&copy_error(&snapshot, 0)));
}

#[test]
fn installshield_cabinet_cancel_stops_inside_one_file() {
    const SIZE: usize = 16 << 20;
    let data = vec![b'A'; SIZE];
    let set = Set::new(
        7,
        vec![
            File::plain(b"stored", &data),
            obfuscated(File::plain(b"obfuscated", &data)),
            File {
                stored: chunks(&data, SIZE, true),
                ..File::packed(b"packed", &data)
            },
        ],
    );
    let (_folder, snapshot) = set.open();
    for id in 0..3 {
        cancel_inside(&snapshot, id, 1 << 20);
    }
}

/// A preview host lends one file and no folder.
#[test]
fn an_installshield_cabinet_in_one_file_needs_no_other() {
    let set = Set::new(0, vec![File::packed(b"file", b"data")]);
    let (_folder, path) = set.write();
    let snapshot = open_archive_for_preview(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(snapshot.capabilities.provider, PROVIDER);
    // The name does not matter then.
    let renamed = beside(&path, "bundle.bin");
    std::fs::rename(&path, &renamed).unwrap();
    let snapshot = open_with(&renamed, &ArchiveLimits::default()).unwrap();
    assert_eq!(read(&snapshot, 0).unwrap(), b"data");
}

/// The fixtures with single bytes changed: each is refused or read within
/// the limits, and nothing panics or runs on.
#[test]
fn installshield_cabinet_changed_bytes_never_panic_or_hang() {
    let limits = ArchiveLimits {
        max_preview_bytes: 1 << 20,
        ..ArchiveLimits::default()
    };
    let old = Set::new(
        0,
        vec![File::packed(b"one", &noise(300)), File::plain(b"two", b"2")],
    );
    let fixtures = ["v5", "v7", "v17"].map(|folder| {
        ["data1.hdr", "data1.cab", "data2.cab"].map(|name| {
            let bytes = std::fs::read(fixture(&format!("{folder}/{name}"))).unwrap();
            (name.to_owned(), bytes)
        })
    });
    let mut opened = 0;
    for set in fixtures.map(Vec::from).into_iter().chain([old.build()]) {
        let (folder, path) = write(&set);
        for (name, original) in &set {
            let positions = 0..original.len();
            for at in positions.filter(|at| *at < 100 || *at >= 512 && at % 3 == 0) {
                let mut bytes = original.clone();
                bytes[at] ^= [0x01, 0x80, 0xff][at / 3 % 3];
                folder.write(name, &bytes);
                let Ok(snapshot) = open_with(&path, &limits) else {
                    continue;
                };
                opened += 1;
                for entry in &snapshot.entries {
                    let _ = preview_entry(&snapshot, entry.id, &limits, &CancellationToken::new());
                }
            }
            folder.write(name, original);
        }
    }
    assert!(opened > 500, "only {opened} copies opened");
}

#[test]
fn a_cut_installshield_cabinet_never_reads_as_complete() {
    let read_all = |snapshot: &ArchiveSnapshot| {
        (0..snapshot.entries.len() as u64).all(|id| read(snapshot, id).is_ok())
    };
    let set = ["data1.hdr", "data1.cab", "data2.cab"].map(|name| {
        let bytes = std::fs::read(fixture(&format!("v7/{name}"))).unwrap();
        (name.to_owned(), bytes)
    });
    let (folder, path) = write(&set);
    assert!(read_all(
        &open_with(&path, &ArchiveLimits::default()).unwrap()
    ));
    for (name, original) in &set {
        for length in (0..original.len()).filter(|l| *l < 100 || l % 7 == 0) {
            folder.write(name, &original[..length]);
            if let Ok(snapshot) = open_with(&path, &ArchiveLimits::default()) {
                assert!(!read_all(&snapshot), "{name} {length}");
            }
        }
        folder.write(name, original);
    }
}
