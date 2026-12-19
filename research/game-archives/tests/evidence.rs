//! Every fixture against the inputs it was made from, then hostile cases.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use arcforge_game_archives_research::{Archive, Body, Error, Limits, Result};

const INPUTS: [&str; 4] = [
    "text/readme.txt",
    "art/pixels.tga",
    "sound/tone.wav",
    "data/big.bin",
];

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name)
}

fn open(name: &str) -> Result<Archive> {
    Archive::open(&fixture(name), Limits::default())
}

fn extract(archive: &Archive, index: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    archive.extract(index, &mut out, &AtomicBool::new(false))?;
    Ok(out)
}

/// A new directory in the system's temporary folder, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "game-archives-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn every_readable_fixture_gives_the_input_bytes() {
    let names = [
        "sample.vp",
        "quake.pak",
        "quake.wad",
        "goldsrc.wad",
        "v1_dir.vpk",
        "v2_dir.vpk",
        "single.vpk",
        "x3.cat",
        "x4.cat",
        "homeworld.big",
        "homeworld2.big",
        "zanzarah.pak",
        "xp.rgssad",
        "ace.rgss3a",
        "v1.rpi",
        "v2.rpa",
        "v3.rpa",
        "tool/official.rpa",
        "tool/rpatool.rpa",
        "unityfs-stored.bundle",
        "unityfs-lz4.bundle",
        "unityfs-lzma.bundle",
        "unityfs-v9.bundle",
        "old.unityraw",
        "old.unity3d",
        "tool/godot3.6.pck",
        "tool/godot4.0.pck",
        "tool/godot4.4.1.pck",
        "tool/godot4.6.pck",
        "tool/godot4.8.pck",
        "tool/v1-zlib.mpq",
        "tool/v1-nolist.mpq",
        "tool/v1-crypt.mpq",
        "tool/v2-bzip2.mpq",
        "tool/v2-single.mpq",
        "tool/v3-sparse.mpq",
        "tool/v4-zlib.mpq",
    ];
    for name in names {
        let archive = open(name).unwrap_or_else(|e| panic!("{name}: {e}"));
        let all: Vec<_> = (0..archive.entries.len())
            .map(|i| extract(&archive, i).unwrap_or_else(|e| panic!("{name} entry {i}: {e}")))
            .collect();
        for input in INPUTS {
            let want = fs::read(fixture("inputs").join(input)).unwrap();
            assert!(
                all.contains(&want),
                "{name}: no entry has the bytes of {input}"
            );
        }
    }
}

#[test]
fn a_masked_pck_holds_one_file() {
    let archive = open("masked.pck").unwrap();
    assert_eq!(
        extract(&archive, 0).unwrap(),
        fs::read(fixture("inputs/text/readme.txt")).unwrap()
    );
}

#[test]
fn an_embedded_pakfile_is_a_zip() {
    let archive = open("source.bsp").unwrap();
    let at = archive
        .entries
        .iter()
        .position(|e| e.name.as_deref() == Some("lump-40-pakfile.zip"))
        .unwrap();
    assert!(extract(&archive, at).unwrap().starts_with(b"PK\x03\x04"));
}

#[test]
fn a_godot_pck_is_found_at_the_end_of_a_program() {
    let scratch = Scratch::new();
    // From version 3 (and with a flag in 2) offsets count from the PCK's
    // start. Older ones count from the start of the whole file.
    let pck = fs::read(fixture("tool/godot4.6.pck")).unwrap();
    let mut program = vec![0x90; 4096];
    program.extend_from_slice(&pck);
    program.extend_from_slice(&(pck.len() as u64).to_le_bytes());
    program.extend_from_slice(b"GDPC");
    let path = scratch.0.join("game.exe");
    fs::write(&path, program).unwrap();
    let archive = Archive::open(&path, Limits::default()).unwrap();
    assert_eq!(archive.entries.len(), 4);
    assert_eq!(
        extract(&archive, 0).unwrap(),
        fs::read(fixture("inputs/art/pixels.tga")).unwrap()
    );
}

#[test]
fn unity_web_data_holds_plain_files() {
    let scratch = Scratch::new();
    let bundle = fs::read(fixture("unityfs-lz4.bundle")).unwrap();
    let name = b"data.unity3d";
    let end = 16 + 4 + 12 + name.len() as u32;
    let mut data = b"UnityWebData1.0\0".to_vec();
    for field in [end, end, bundle.len() as u32, name.len() as u32] {
        data.extend_from_slice(&field.to_le_bytes());
    }
    data.extend_from_slice(name);
    data.extend_from_slice(&bundle);
    let path = scratch.0.join("game.data");
    fs::write(&path, data).unwrap();
    let archive = Archive::open(&path, Limits::default()).unwrap();
    assert_eq!(archive.entries[0].name.as_deref(), Some("data.unity3d"));
    assert_eq!(extract(&archive, 0).unwrap(), bundle);
}

#[test]
fn an_extension_is_not_an_identity() {
    let scratch = Scratch::new();
    for name in [
        "a.pak", "a.big", "a.dat", "a.pck", "a.vpk", "a.wad", "a.mpq", "a.bundle",
    ] {
        let path = scratch.0.join(name);
        fs::write(
            &path,
            b"Text that only has the extension of a game archive.",
        )
        .unwrap();
        assert!(
            matches!(Archive::open(&path, Limits::default()), Err(Error::Unknown)),
            "{name}"
        );
    }
    // The content decides, whatever the name.
    let path = scratch.0.join("renamed.dat");
    fs::copy(fixture("quake.pak"), &path).unwrap();
    assert_eq!(
        Archive::open(&path, Limits::default()).unwrap().format,
        "Quake PAK"
    );
}

#[test]
fn entries_without_names_or_keys_are_listed_and_say_so() {
    let archive = open("tool/v1-nolist.mpq").unwrap();
    assert!(
        archive
            .entries
            .iter()
            .all(|e| e.name.is_none() && e.size.is_some())
    );
    assert!(!archive.notes.is_empty());

    let archive = open("tool/v1-crypt-nolist.mpq").unwrap();
    assert!(
        archive
            .entries
            .iter()
            .all(|e| matches!(e.body, Body::KeyNeeded(_)))
    );
    assert!(matches!(extract(&archive, 0), Err(Error::KeyNeeded(_))));

    assert!(matches!(
        open("tool/godot4.6-encrypted.pck"),
        Err(Error::KeyNeeded(_))
    ));
    for name in ["tool/v1-pkware.mpq", "tool/v1-huffman.mpq", "v3-start.rpa"] {
        assert!(
            matches!(extract(&open(name).unwrap(), 0), Err(Error::Unsupported(_))),
            "{name}"
        );
    }
}

#[test]
fn sidecars_may_be_missing_and_may_not_be_links() {
    let archive = open("lonely_dir.vpk").unwrap();
    assert_eq!(archive.entries.len(), 4);
    assert!(extract(&archive, 0).is_err());

    let scratch = Scratch::new();
    let path = scratch.0.join("x3.cat");
    fs::copy(fixture("x3.cat"), &path).unwrap();
    assert!(matches!(
        Archive::open(&path, Limits::default()),
        Err(Error::MissingSidecar(_))
    ));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(fixture("x3.dat"), scratch.0.join("x3.dat")).unwrap();
        assert!(matches!(
            Archive::open(&path, Limits::default()),
            Err(Error::SidecarDenied(_))
        ));
    }
}

#[test]
fn malformed_archives_fail_within_bounds() {
    assert!(matches!(open("bad-vp-offset.vp"), Err(Error::Malformed(_))));
    assert!(matches!(open("bad-pak-size.pak"), Err(Error::Malformed(_))));
    // The pickle names a function. It is not called, and nothing is printed.
    assert!(matches!(
        open("bad-rpa-reduce.rpa"),
        Err(Error::Malformed(_))
    ));
    // 20 MiB of index from 20 KB of file.
    assert!(matches!(
        open("bad-rpa-bomb.rpa"),
        Err(Error::Limit("metadata"))
    ));
    // An LZ4 block that writes past the size in the block list.
    let archive = open("bad-unityfs-lz4.bundle").unwrap();
    assert!(matches!(extract(&archive, 0), Err(Error::Malformed(_))));
}

#[test]
fn a_changed_byte_is_found_where_the_format_has_a_checksum() {
    let scratch = Scratch::new();
    for name in ["single.vpk", "tool/godot4.0.pck"] {
        let mut data = fs::read(fixture(name)).unwrap();
        let big = fs::read(fixture("inputs/data/big.bin")).unwrap();
        let at = data
            .windows(64)
            .position(|window| window == &big[1000..1064])
            .unwrap();
        data[at] ^= 1;
        let path = scratch.0.join(Path::new(name).file_name().unwrap());
        fs::write(&path, data).unwrap();
        let archive = Archive::open(&path, Limits::default()).unwrap();
        let failed = (0..archive.entries.len())
            .filter(|i| matches!(extract(&archive, *i), Err(Error::Checksum)))
            .count();
        assert_eq!(failed, 1, "{name}");
    }
}

/// Cancels after the first piece.
struct CancelAfterOne<'a>(&'a AtomicBool, usize);

impl Write for CancelAfterOne<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.store(true, Ordering::Relaxed);
        self.1 += data.len();
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn extraction_stops_when_cancelled() {
    for name in ["tool/v1-zlib.mpq", "tool/v2-bzip2.mpq"] {
        let archive = open(name).unwrap();
        let big = archive
            .entries
            .iter()
            .position(|e| e.size == Some(5000))
            .unwrap();
        let cancel = AtomicBool::new(false);
        let mut out = CancelAfterOne(&cancel, 0);
        assert!(matches!(
            archive.extract(big, &mut out, &cancel),
            Err(Error::Cancelled)
        ));
        assert_eq!(out.1, 1024, "one sector, then nothing");
    }
}

/// No input may panic, hang or use memory without a bound. The results are
/// not checked: a changed byte of plain data is still a valid archive.
#[test]
fn truncated_and_changed_files_do_not_panic() {
    let scratch = Scratch::new();
    for folder in ["", "tool"] {
        for file in fs::read_dir(fixture(folder)).unwrap() {
            let file = file.unwrap().path();
            if file.is_file() {
                fs::copy(&file, scratch.0.join(file.file_name().unwrap())).unwrap();
            }
        }
    }
    let files: Vec<_> = fs::read_dir(&scratch.0)
        .unwrap()
        .map(|f| f.unwrap().path())
        .collect();
    let mut seed = 1_u64;
    let mut random = |below: usize| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % below
    };
    let mut runs = 0;
    for path in files {
        let good = fs::read(&path).unwrap();
        for round in 0..300 {
            let mut data = good.clone();
            match round % 3 {
                0 => data.truncate(random(good.len())),
                1 => data[random(good.len().min(256))] = random(256) as u8,
                _ => {
                    (0..4).for_each(|_| data[random(good.len())] = [0, 0xFF, 0x80, 0x7F][random(4)])
                }
            }
            fs::write(&path, data).unwrap();
            runs += 1;
            if let Ok(archive) = Archive::open(&path, Limits::default()) {
                for index in 0..archive.entries.len().min(16) {
                    let _ = archive.extract(index, &mut io::sink(), &AtomicBool::new(false));
                }
            }
        }
        fs::write(&path, good).unwrap();
    }
    println!("{runs} changed files");
}
