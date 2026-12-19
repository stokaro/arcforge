use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use arcforge_installers_eval as readers;
use readers::sink::Sink;
use readers::{Error, Result};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures");
const GIB: u64 = 1 << 30;

fn sink(limit: u64) -> Sink {
    Sink::new(None, limit, Arc::new(AtomicBool::new(false)))
}

fn read(folder: &str, data: &[u8], sink: &mut Sink) -> Result<()> {
    match folder {
        "is-z" => readers::is_z::unpack(data, sink),
        "is-exe" => readers::is_exe::unpack(data, sink),
        "install4j" => readers::install4j::unpack(data, sink),
        "wise" => readers::wise::unpack(data, sink),
        "setup-factory" => readers::setup_factory::unpack(data, sink),
        "createinstall" => readers::gea::unpack(data, sink),
        other => panic!("no reader for {other}"),
    }
}

fn run(fixture: &str, sink: &mut Sink) -> Result<()> {
    let path = Path::new(FIXTURES).join(fixture);
    match fixture.split_once('/') {
        Some(("is-cab", _)) => readers::is_cab::unpack(&path, sink),
        Some((folder, _)) => read(folder, &std::fs::read(path).unwrap(), sink),
        None => panic!("{fixture}"),
    }
}

/// `(fixture, SHA-256, size, path)`, written by `make_fixtures.py` from its
/// own input, not from a reader's output.
fn expected() -> Vec<(String, String, u64, String)> {
    let text = std::fs::read_to_string(format!("{FIXTURES}/expected.txt")).unwrap();
    let rows = text.lines().map(|line| {
        let fields: Vec<&str> = line.split('\t').collect();
        (
            fields[0].into(),
            fields[1].into(),
            fields[2].parse().unwrap(),
            fields[3].into(),
        )
    });
    rows.collect()
}

fn fixtures() -> Vec<String> {
    let mut names: Vec<String> = expected().into_iter().map(|row| row.0).collect();
    names.dedup();
    names
}

#[test]
fn generated_fixtures_give_back_their_input() {
    for fixture in fixtures() {
        let mut out = sink(GIB);
        run(&fixture, &mut out).unwrap_or_else(|e| panic!("{fixture}: {e}"));
        let mut found: Vec<_> = out
            .members
            .into_iter()
            .map(|m| (m.name, m.size, m.sha256))
            .collect();
        let mut wanted: Vec<_> = expected()
            .into_iter()
            .filter(|row| row.0 == fixture)
            .map(|(_, sha256, size, name)| (name, size, sha256))
            .collect();
        found.sort();
        wanted.sort();
        assert_eq!(found, wanted, "{fixture}");
    }
}

/// Archives made by InstallShield 3 itself. The stored and the compressed
/// archive hold the same three files.
#[test]
fn installshield_3_archives() {
    for (fixture, wanted) in [
        (
            "is-z/demo.z",
            &[
                (
                    "hello.txt",
                    "315f5bdb76d078c43b8ac0064e4a0164612b1fce77c869345bfc94c75894edd3",
                ),
                (
                    "subdir/test.txt",
                    "20dd5ea141e2f5e6fd9e409e44e1f916691d4ca5d0fe198e3349978c2d8b33f2",
                ),
            ][..],
        ),
        ("is-z/medium.Z", TEST_ARCHIVE),
        ("is-z/stored.Z", TEST_ARCHIVE),
    ] {
        let mut out = sink(GIB);
        run(fixture, &mut out).unwrap_or_else(|e| panic!("{fixture}: {e}"));
        let mut found: Vec<_> = out
            .members
            .iter()
            .map(|m| (&m.name[..], &m.sha256[..]))
            .collect();
        found.sort_unstable();
        assert_eq!(found, wanted, "{fixture}");
    }
}

const TEST_ARCHIVE: &[(&str, &str)] = &[
    (
        "Images/Apache-icon.png",
        "b800ccc137e6dd27e188b47858480b3f26a28e84f448d12eed3aeda070abd6f7",
    ),
    (
        "README.txt",
        "adb119b6ba6c576b92ab318cfadd735b92a2bbdb0d9298f5746ccb8ea64f8bef",
    ),
    (
        "Text/APACHE-LICENSE-2.0.txt",
        "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30",
    ),
];

/// Every cut and every changed byte ends in a result, within the limit.
#[test]
fn damaged_input_ends_within_the_limit() {
    const LIMIT: u64 = 64 * 1024;
    let mut fixtures = fixtures();
    fixtures.push("is-z/demo.z".into());
    for fixture in fixtures.iter().filter(|name| !name.starts_with("is-cab/")) {
        let folder = fixture.split('/').next().unwrap();
        let data = std::fs::read(Path::new(FIXTURES).join(fixture)).unwrap();
        let accepted = (0..data.len())
            .filter(|&length| read(folder, &data[..length], &mut sink(LIMIT)).is_ok())
            .count();
        // The two lists have neither a count nor a checksum, so a file that is
        // cut exactly between two members looks complete. Install4j media end
        // with zero bytes that no table covers.
        let wanted = match &fixture[..] {
            "is-exe/list.exe" => 2,
            "is-exe/coded-list.exe" => 3,
            "install4j/media.exe" => 20,
            _ => 0,
        };
        assert_eq!(accepted, wanted, "{fixture}");
        for position in 0..data.len() {
            let mut changed = data.clone();
            changed[position] ^= 0xff;
            let mut out = sink(LIMIT);
            let _ = read(folder, &changed, &mut out);
            assert!(out.members.iter().map(|m| m.size).sum::<u64>() <= LIMIT);
        }
    }
}

/// A copy of one InstallShield set, with a change made to it.
fn changed_set(test: &str, version: &str, change: impl Fn(&Path)) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{test}-{version}"));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    for name in ["data1.hdr", "data1.cab", "data2.cab"] {
        let from = Path::new(FIXTURES).join("is-cab").join(version).join(name);
        std::fs::copy(from, folder.join(name)).unwrap();
    }
    change(&folder);
    folder.join("data1.hdr")
}

#[test]
fn installshield_cabinet_damage() {
    for version in ["v5", "v7", "v17"] {
        let missing = changed_set("missing", version, |folder| {
            std::fs::remove_file(folder.join("data2.cab")).unwrap();
        });
        let mut out = sink(GIB);
        let error = readers::is_cab::unpack(&missing, &mut out).unwrap_err();
        assert!(
            error.to_string().contains("data2.cab is missing"),
            "{error}"
        );
        // The file that lies whole in the first volume is still good.
        assert_eq!(out.members.len(), 1);

        let payload = changed_set("payload", version, |folder| {
            let path = folder.join("data1.cab");
            let mut data = std::fs::read(&path).unwrap();
            data[0x300] ^= 0x10;
            std::fs::write(path, data).unwrap();
        });
        let mut out = sink(GIB);
        let error = readers::is_cab::unpack(&payload, &mut out).unwrap_err();
        assert!(matches!(error, Error::Damaged(_)), "{error}");
        assert!(out.members.is_empty());

        let header = std::fs::read(
            Path::new(FIXTURES)
                .join("is-cab")
                .join(version)
                .join("data1.hdr"),
        )
        .unwrap();
        for position in 0..header.len() {
            let path = changed_set("header", version, |folder| {
                let mut header = header.clone();
                header[position] ^= 0xff;
                std::fs::write(folder.join("data1.hdr"), header).unwrap();
            });
            let mut out = sink(64 * 1024);
            let _ = readers::is_cab::unpack(&path, &mut out);
            assert!(out.members.iter().map(|m| m.size).sum::<u64>() <= 64 * 1024);
        }
    }
}

/// The directory `Program_Files` becomes `..\gram_Files`.
#[test]
fn unsafe_names_are_refused() {
    let path = changed_set("unsafe", "v5", |folder| {
        let path = folder.join("data1.hdr");
        let mut data = std::fs::read(&path).unwrap();
        let at = data
            .windows(13)
            .position(|text| text == b"Program_Files")
            .unwrap();
        data[at..at + 3].copy_from_slice(b"..\\");
        std::fs::write(path, data).unwrap();
    });
    let mut out = sink(GIB);
    let error = readers::is_cab::unpack(&path, &mut out).unwrap_err();
    assert!(error.to_string().contains("unsafe name"), "{error}");
    assert!(out.members.is_empty());
}

/// A stray copy of the install4j magic number is not a table: the search for
/// one would find it, the checked mapping does not.
#[test]
fn a_magic_number_alone_is_not_install4j_media() {
    let data = std::fs::read(Path::new(FIXTURES).join("install4j/media.exe")).unwrap();
    let mut moved = data[..0x400].to_vec();
    moved.extend_from_slice(b"padding!");
    moved.extend_from_slice(&data[0x400..]);
    let error = read("install4j", &moved, &mut sink(GIB)).unwrap_err();
    assert!(error.to_string().contains("no install4j table"), "{error}");
}

#[test]
fn the_output_limit_holds() {
    for fixture in fixtures() {
        let error = run(&fixture, &mut sink(100)).unwrap_err();
        assert!(matches!(error, Error::Limit), "{fixture}: {error}");
    }
}

#[test]
fn cancellation_stops_every_reader() {
    for fixture in fixtures() {
        let mut out = Sink::new(None, GIB, Arc::new(AtomicBool::new(true)));
        let error = run(&fixture, &mut out).unwrap_err();
        assert!(matches!(error, Error::Canceled), "{fixture}: {error}");
        assert!(out.members.is_empty());
    }
}

/// An endless member, canceled from outside while it unpacks.
#[test]
fn cancellation_stops_inside_a_member() {
    struct Endless(Arc<AtomicBool>, u32);
    impl Read for Endless {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.1 += 1;
            if self.1 == 5 {
                self.0.store(true, Ordering::Relaxed);
            }
            assert!(self.1 < 7, "read on after the cancellation");
            Ok(buffer.len())
        }
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let mut out = Sink::new(None, GIB, cancel.clone());
    let error = out.decode(Endless(cancel, 0), None).unwrap_err();
    assert!(matches!(error, Error::Canceled));
}
