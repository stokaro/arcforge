//! CreateInstall installers.

use super::*;
use crate::archive::installers::lzge::tests::{Token, encode};
use crate::archive::members::test_support::{
    Folder, cancel_inside, change_bytes, copy, detail, entry, extract_refusal, leaves_out, opened,
    reads_damage_once, refused,
};
use crate::archive::{ArchiveError, CancellationToken, FilenamePolicy, StreamLimits};

/// One block of 256 KiB, and what one can refer to before it.
const UNIT: usize = 256 * 1024;

/// A file of a GEA archive.
struct Packed {
    name: String,
    folder: Option<String>,
    data: Vec<u8>,
    /// The order of each block and its bytes.
    blocks: Vec<(u8, Vec<u8>)>,
    /// The index of a password from this file on.
    password: Option<u32>,
}

fn stored(name: &str, data: &[u8]) -> Packed {
    Packed {
        name: name.into(),
        folder: None,
        data: data.to_vec(),
        blocks: if data.is_empty() {
            Vec::new()
        } else {
            vec![(0x80, data.to_vec())]
        },
        password: None,
    }
}

/// Write `literal` and then the byte before it again and again, `size` bytes
/// in all, for a window with `before` bytes.
fn run(literal: u8, size: usize, before: usize) -> Vec<u8> {
    let copy = Token::Copy {
        offset: 1,
        length: size - 1,
    };
    encode(&[Token::Byte(literal), copy], before + size)
}

/// `size` bytes from `offset` bytes back, for a window with `before` bytes.
fn again(offset: usize, size: usize, before: usize) -> Vec<u8> {
    let copy = Token::Copy {
        offset,
        length: size,
    };
    encode(&[copy], before + size)
}

struct Archive {
    files: Vec<Packed>,
    version: u16,
    volumes: u16,
    /// The bytes that are moved to the front.
    moved: usize,
    /// The solid size in units.
    solid: u8,
}

impl Archive {
    fn of(files: Vec<Packed>) -> Self {
        Self {
            files,
            version: 2,
            volumes: 1,
            moved: 0,
            solid: 1,
        }
    }

    fn bytes(&self) -> Vec<u8> {
        let (mut table, mut data) = (Vec::new(), Vec::new());
        for file in &self.files {
            let mut packed = Vec::new();
            for (order, block) in &file.blocks {
                packed.push(*order);
                packed.extend((block.len() as u64).to_le_bytes());
                packed.extend(block);
            }
            let folder = if file.folder.is_some() { 0x10 } else { 0 };
            let password = if file.password.is_some() { 0x80 } else { 0 };
            table.extend((folder | password | 0x20_u16).to_le_bytes());
            table.extend(126_227_808_000_000_000_u64.to_le_bytes());
            table.extend((file.data.len() as u64).to_le_bytes());
            table.extend((packed.len() as u64).to_le_bytes());
            table.extend((!crc32fast::hash(&file.data)).to_le_bytes());
            table.extend([2, 0, 1, 0, 4, 0, 3, 0]);
            table.extend(file.password.into_iter().flat_map(u32::to_le_bytes));
            table.extend(file.name.as_bytes());
            table.push(0);
            if let Some(folder) = &file.folder {
                table.extend(folder.as_bytes());
                table.push(0);
            }
            data.extend(packed);
        }
        data.rotate_right(self.moved);
        let before = b"launcher";
        let base = 0x400 + before.len();
        let header = 73 + 1 + table.len();
        let whole = base + header + data.len();
        let mut archive = b"GEA\0\0\0\x01\0\0\0".to_vec();
        archive.extend(self.version.to_le_bytes());
        archive.extend([0; 12]);
        archive.extend(self.volumes.to_le_bytes());
        archive.extend((header as u32).to_le_bytes());
        archive.extend((data.len() as u64).to_le_bytes());
        archive.extend((table.len() as u32).to_le_bytes());
        archive.extend((whole as u64).to_le_bytes());
        archive.extend([0; 16]);
        archive.extend((self.moved as u32).to_le_bytes());
        archive.extend([1, 1, self.solid, 0]);
        archive.extend(table);
        archive.extend(data);
        let mut record = b"Gentee Launcher\0".to_vec();
        record.extend(0x400_u32.to_le_bytes());
        record.extend((whole as u32).to_le_bytes());
        record.extend([0, 2]);
        record.resize(45, 0);
        record.extend(0x220_u32.to_le_bytes());
        record.extend((before.len() as u64).to_le_bytes());
        record.extend((archive.len() as u64).to_le_bytes());
        record.resize(49 + 64, 0);
        let mut bytes = program(&[vec![0; 0x20], record].concat());
        bytes.extend(before);
        bytes.extend(archive);
        assert_eq!(bytes.len(), whole);
        bytes
    }
}

fn setup(files: Vec<Packed>) -> Vec<u8> {
    Archive::of(files).bytes()
}

#[test]
fn an_installer_has_the_recorded_files() {
    let snapshot = direct("createinstall.exe");
    assert_eq!(snapshot.capabilities.format.id, "createinstall");
    holds_what_is_recorded(&snapshot, "createinstall.exe");
    all_verified(&snapshot);
    let lines = entry(&snapshot, "setup/lines.txt");
    assert_eq!(lines.container.codec.as_deref(), Some("lzge"));
}

#[test]
fn info_has_the_time_and_the_version_of_a_file() {
    let (_folder, snapshot) = opened(&setup(vec![stored("a.txt", b"a")]));
    let file = &snapshot.entries[0];
    assert_eq!(file.modified.as_deref(), Some("2001-01-01 00:00:00"));
    assert_eq!(
        detail(&snapshot, Some(0), "File version").unwrap(),
        "1.2.3.4"
    );
}

/// Four files that go on with one window, with an empty one among them, and
/// a file with blocks of both kinds. Each is read in any order, and the data
/// of the moved part is put back in its place.
#[test]
fn files_that_share_a_solid_block_are_read_in_any_order() {
    let words: Vec<u8> = (0..=255).cycle().take(1_000).collect();
    let first = Packed {
        blocks: vec![(
            0x91 | 4,
            encode(
                &words.iter().copied().map(Token::Byte).collect::<Vec<_>>(),
                1_000,
            ),
        )],
        folder: Some("bin\\tools".into()),
        ..stored("1.bin", &words)
    };
    let second = Packed {
        blocks: vec![(0x90, again(1_000, 900, 1_000))],
        ..stored("2.bin", &words[..900])
    };
    let third = Packed {
        blocks: vec![(0x90, again(1_900, 1_000, 1_900))],
        ..stored("3.bin", &words)
    };
    let mixed = Packed {
        data: [vec![5; UNIT], vec![6; 40]].concat(),
        blocks: vec![(0x91, run(5, UNIT, 0)), (0, vec![6; 40])],
        ..stored("mixed.bin", b"")
    };
    let last = Packed {
        blocks: vec![(0x90, run(9, 500, 0))],
        ..stored("last.bin", &[9; 500])
    };
    let files = vec![first, second, stored("empty.txt", b""), third, mixed, last];
    let contents: Vec<Vec<u8>> = files.iter().map(|file| file.data.clone()).collect();
    let archive = Archive {
        moved: 700,
        ..Archive::of(files)
    };
    let (_folder, snapshot) = opened(&archive.bytes());
    assert_eq!(
        names(&snapshot)[..2],
        ["bin/tools/1.bin", "bin/tools/2.bin"]
    );
    all_verified(&snapshot);
    for (id, content) in contents.iter().enumerate() {
        assert_eq!(whole(&snapshot, id as u64), *content, "{id}");
    }
    assert_eq!(snapshot.session.decoded_before(3), 1_900);
    let policy = FilenamePolicy::default();
    let mut stream = snapshot
        .session
        .begin_stream(
            &policy,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
        )
        .unwrap();
    for id in [0, 2, 3, 1, 4, 5, 3, 3, 0] {
        let mut output = Vec::new();
        stream.copy_entry(id, &mut output, &mut |_| {}).unwrap();
        assert_eq!(output, contents[id as usize], "{id}");
    }
}

/// The files after a damaged one refer to its data, up to the file that starts
/// a window of its own.
#[test]
fn files_that_refer_to_a_damaged_one_are_left_out() {
    let noise: Vec<u8> = (0..60_000_u32).map(|n| ((n * n) >> 7) as u8).collect();
    let tokens: Vec<_> = noise.iter().copied().map(Token::Byte).collect();
    let mut files = vec![Packed {
        blocks: vec![(0x91, encode(&tokens, noise.len()))],
        ..stored("first.bin", &noise)
    }];
    let mut before = noise.len();
    for n in 0..40 {
        files.push(Packed {
            blocks: vec![(0x90, again(before, 1_000, before))],
            ..stored(&format!("{n}.bin"), &noise[..1_000])
        });
        before += 1_000;
    }
    files.push(stored("last.txt", b"last"));
    files[1].blocks[0].1 = vec![0xff; 3];
    let bytes = setup(files);
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(reads_damage_once(&snapshot, bytes.len()), 40);
    leaves_out(&snapshot, &(1..=40).collect::<Vec<_>>());
}

/// The window keeps the solid size when the next block does not fit.
#[test]
fn a_window_slides_over_a_long_file() {
    let size = 5 * UNIT;
    let mut blocks = vec![(0x91, run(3, UNIT, 0))];
    for number in 1..5 {
        blocks.push((0x10, again(UNIT, UNIT, UNIT.min(number * UNIT))));
    }
    let (_folder, snapshot) = opened(&setup(vec![Packed {
        blocks,
        ..stored("long.bin", &vec![3; size])
    }]));
    all_verified(&snapshot);
}

#[test]
fn passwords_ppmd_and_other_methods_are_named() {
    let method = |name: &str, order: u8| Packed {
        blocks: vec![(order, vec![1; 40])],
        ..stored(name, &[1; 400])
    };
    let goes_on = Packed {
        blocks: vec![(0x90, run(1, 400, 0))],
        ..stored("after.bin", &[1; 400])
    };
    let secret = Packed {
        password: Some(1),
        ..stored("secret.bin", b"secret")
    };
    let open = Packed {
        password: Some(0),
        ..stored("open.bin", b"open")
    };
    let (_folder, snapshot) = opened(&setup(vec![
        method("ppmd.bin", 0xa5),
        goes_on,
        method("other.bin", 0xb1),
        secret,
        open,
    ]));
    for (name, reason) in [
        ("ppmd.bin", "PPMd"),
        ("after.bin", "goes on with the data of a file"),
        ("other.bin", "method 3"),
        ("secret.bin", "password"),
    ] {
        let error = read(&snapshot, entry(&snapshot, name).id).unwrap_err();
        assert!(
            matches!(&error, ArchiveError::Unsupported(text) if text.contains(reason)),
            "{name}: {error:?}"
        );
    }
    assert!(entry(&snapshot, "secret.bin").encrypted);
    assert_eq!(
        read(&snapshot, entry(&snapshot, "open.bin").id).unwrap(),
        b"open"
    );
}

#[test]
fn older_archives_and_volumes_are_named() {
    let files = || vec![stored("a.txt", b"a")];
    let version = |version| Archive {
        version,
        ..Archive::of(files())
    };
    let volumes = Archive {
        volumes: 2,
        ..Archive::of(files())
    };
    for (bytes, reason) in [
        (version(1).bytes(), "GEA 1"),
        (version(3).bytes(), "version 0x3"),
        (volumes.bytes(), "more than one volume"),
        (
            [program(b" name=\"Gentee.Installer.Install\" "), vec![2; 90]].concat(),
            "2003",
        ),
    ] {
        let error = refused(&bytes);
        assert!(
            matches!(&error, ArchiveError::Unsupported(text)
                if text.starts_with("CreateInstall installer") && text.contains(reason)),
            "{reason}: {error:?}"
        );
    }
}

/// The record has its own offset, and other programs in the language have
/// no archive.
#[test]
fn a_copy_of_the_record_and_a_program_without_an_archive_stay_programs() {
    let whole = setup(vec![stored("a.txt", b"a")]);
    let mut copied = whole.clone();
    copied[0x220 + 45] ^= 1;
    let mut other = whole;
    other[0x408..0x40b].copy_from_slice(b"ABC");
    for bytes in [copied, other] {
        let (_folder, snapshot) = opened(&bytes);
        assert_eq!(snapshot.capabilities.format.id, "pe");
    }
}

#[test]
fn a_dangerous_name_does_not_leave_the_folder() {
    let (_folder, snapshot) = opened(&setup(vec![Packed {
        folder: Some("..\\..".into()),
        ..stored("evil.txt", b"evil")
    }]));
    let error = extract_refusal(&snapshot);
    assert!(
        matches!(error, ArchiveError::UnsafeEntryPath { .. }),
        "{error:?}"
    );
}

/// A length past the end, in each place that has one.
#[test]
fn lengths_past_the_end_are_refused() {
    let whole = setup(vec![stored("a.txt", b"aaaa")]);
    let archive = 0x408;
    // The header, the data, the table, the end, the moved part, and the
    // sizes of a file.
    for (at, width) in [
        (archive + 26, 4),
        (archive + 30, 8),
        (archive + 38, 4),
        (archive + 42, 8),
        (archive + 66, 4),
        (archive + 74 + 18, 8),
    ] {
        let mut bytes = whole.clone();
        bytes[at..at + width].fill(0x7f);
        let error = refused(&bytes);
        assert!(
            matches!(
                error,
                ArchiveError::InvalidArchive(_) | ArchiveError::LimitExceeded(_)
            ),
            "{at}: {error:?}"
        );
    }
    // The length of a block and the size of a file are reported with it.
    let block = whole.len() - 12;
    for at in [archive + 74 + 10, block] {
        let mut bytes = whole.clone();
        bytes[at + 1] = 0x7f;
        let (_folder, snapshot) = opened(&bytes);
        let error = read(&snapshot, 0).unwrap_err();
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{at}: {error:?}"
        );
    }
    let error = refused(&whole[..whole.len() - 1]);
    assert!(
        error.to_string().contains("a part of it is missing"),
        "{error:?}"
    );
}

#[test]
fn output_is_limited_and_cancel_works_inside_a_large_file() {
    let size = 12 * UNIT;
    let blocks: Vec<_> = (0..12).map(|_| (0x11, run(7, UNIT, 0))).collect();
    let large = Packed {
        blocks,
        ..stored("large.bin", &vec![7; size])
    };
    let plain = stored("plain.bin", &vec![8; size]);
    let (_folder, snapshot) = opened(&setup(vec![large, plain]));
    for id in 0..2 {
        let limits = StreamLimits {
            max_entry_bytes: size as u64 - 1,
            ..StreamLimits::user_started()
        };
        let mut output = Vec::new();
        let error = copy(
            &snapshot,
            id,
            &limits,
            &CancellationToken::new(),
            &mut output,
        );
        assert!(
            matches!(error, Err(ArchiveError::LimitExceeded(_))),
            "{error:?}"
        );
        assert!(output.is_empty());
        cancel_inside(&snapshot, id, 100_000);
    }
}

#[test]
fn changed_and_cut_installers_are_refused_or_read() {
    let bytes = std::fs::read(fixture("createinstall.exe")).unwrap();
    // The record, the archive's header with its table, and some of the data.
    let positions = (0x220..0x220 + 113)
        .chain(0x400..0x540)
        .chain((0x540..bytes.len()).step_by(37));
    assert!(change_bytes(&bytes, positions) > 100);
    let folder = Folder::new();
    for length in (0..bytes.len()).step_by(61) {
        let path = folder.write("cut", &bytes[..length]);
        if let Ok(snapshot) = open_with(&path, &ArchiveLimits::default()) {
            assert_ne!(snapshot.capabilities.format.id, "createinstall", "{length}");
        }
    }
}
