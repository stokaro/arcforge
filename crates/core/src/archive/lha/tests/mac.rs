//! Files that MacLHA packed as MacBinary: archives of MacLHA itself, and
//! archives built here for both forks, names and files that only look alike.

use super::methods::open;
use super::*;
use crate::archive::apple_double;

/// A MacBinary file as MacLHA writes one: version I, each fork padded.
struct MacFile<'a> {
    name: &'a [u8],
    data: &'a [u8],
    resource: &'a [u8],
}

impl MacFile<'_> {
    fn bytes(&self) -> Vec<u8> {
        let mut bytes = vec![0; 128];
        bytes[1] = u8::try_from(self.name.len()).unwrap();
        bytes[2..2 + self.name.len()].copy_from_slice(self.name);
        bytes[65..73].copy_from_slice(b"TEXTttxt");
        for (at, fork) in [(83, self.data), (87, self.resource)] {
            let length = u32::try_from(fork.len()).unwrap();
            bytes[at..at + 4].copy_from_slice(&length.to_be_bytes());
        }
        for fork in [self.data, self.resource] {
            bytes.extend_from_slice(fork);
            bytes.resize(bytes.len().next_multiple_of(128), 0);
        }
        bytes
    }
}

const FILE: MacFile<'_> = MacFile {
    name: b"Read Me",
    data: b"123456789",
    resource: &[7; 300],
};

fn member(level: u8, os: u8, name: &[u8], extra: &[u8], data: &[u8]) -> Vec<u8> {
    archive(&[Packed {
        method: b"-lh0-",
        level,
        os,
        name,
        extra,
        packed: data,
        size: data.len(),
        crc: crc16(data),
    }
    .member()])
}

fn names(snapshot: &ArchiveSnapshot) -> Vec<&str> {
    snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect()
}

#[test]
fn both_forks_of_a_mac_file_are_entries() {
    let folder = Folder::new();
    // Level 0 does not name the system.
    for (level, os) in [(0, 0), (1, b'm')] {
        let bytes = member(level, os, FILE.name, &[], &FILE.bytes());
        let snapshot = open_bytes(&folder, &bytes).unwrap();
        assert_eq!(names(&snapshot), ["Read Me", "._Read Me"]);
        assert_eq!(copied(&snapshot, 0).unwrap(), FILE.data);
        assert_eq!(preview(&snapshot, "Read Me"), FILE.data);
        let sidecar = copied(&snapshot, 1).unwrap();
        assert_eq!(preview(&snapshot, "._Read Me"), sidecar);
        assert_eq!(snapshot.entries[1].size, sidecar.len() as u64);
        let parsed = apple_double::parse(&sidecar).unwrap();
        assert_eq!(parsed.resource_fork, Some(FILE.resource));
        assert_eq!(&sidecar[0x32..0x32 + 8], b"TEXTttxt");

        // The CRC-16 of the header is that of the MacBinary file, so it is
        // not shown as the checksum of an entry.
        assert!(snapshot.entries[0].container.checksums.is_empty());
        assert!(snapshot.entries[1].container.checksums.is_empty());
        let note = detail(&snapshot, Some(0), "Packed as").unwrap();
        let crc = format!("{:04x}", crc16(&FILE.bytes()));
        assert!(note.contains("MacBinary") && note.contains(&crc), "{note}");
        assert!(detail(&snapshot, Some(1), "Mac metadata").is_some());

        let mut damaged = bytes.clone();
        let at = damaged.len() - 100;
        damaged[at] ^= 1;
        // The CRC-16 covers both forks, so neither of them is sure.
        let snapshot = open_bytes(&folder, &damaged).unwrap();
        assert_eq!(names(&snapshot), ["Read Me", "._Read Me"]);
        for read in read_all(&snapshot) {
            is_damage(&read, "CRC-16");
        }
    }
}

/// The checksum covers the header and both forks, so that reading one fork
/// takes all of them.
#[test]
fn reading_one_fork_decodes_and_checks_the_whole_file() {
    let folder = Folder::new();
    let whole = FILE.bytes();
    let bytes = member(1, b'm', FILE.name, &[], &whole);
    let snapshot = open_bytes(&folder, &bytes).unwrap();
    for (id, fork) in [(0, FILE.data), (1, FILE.resource)] {
        let policy = FilenamePolicy::default();
        let mut stream = snapshot
            .session
            .begin_stream(
                &policy,
                &StreamLimits::user_started(),
                &CancellationToken::new(),
            )
            .unwrap();
        stream
            .copy_entry(id, &mut std::io::sink(), &mut |_| {})
            .unwrap();
        let totals = stream.finish().unwrap();
        assert_eq!(totals.bytes_discarded as usize, whole.len() - fork.len());
    }
}

#[test]
fn archives_of_maclha_show_folders_and_finder_information() {
    let level1 = open("maclha-level1.lzh");
    assert_eq!(
        names(&level1),
        ["subdir/subdir2/hello.txt", "subdir/subdir2/._hello.txt"]
    );
    assert_eq!(copied(&level1, 0).unwrap(), b"hello world");
    let level0 = open("maclha-level0.lzh");
    assert_eq!(names(&level0), ["gpl-2", "._gpl-2"]);
    assert_eq!(level0.entries[0].size, 18092);
}

#[test]
fn a_file_that_only_looks_like_one_of_maclha_stays_whole() {
    let folder = Folder::new();
    let whole = FILE.bytes();
    let mut checked = whole.clone();
    checked[122] = 129;
    let mut comment = whole.clone();
    comment[99] = 1;
    let long = [whole.as_slice(), &[0; 128]].concat();
    let short = &whole[..whole.len() - 256];
    for (what, level, os, name, data) in [
        ("another system", 1, b'U', FILE.name, whole.as_slice()),
        ("another name", 1, b'm', b"Font.bin", &whole),
        ("another name at level 0", 0, 0, b"Font.bin", &whole),
        ("more than the forks", 1, b'm', FILE.name, &long),
        ("less than the forks", 1, b'm', FILE.name, short),
        ("a wrong checksum", 1, b'm', FILE.name, &checked),
        ("a byte that has to be zero", 1, b'm', FILE.name, &comment),
        ("no header", 1, b'm', FILE.name, b"123456789"),
    ] {
        let snapshot = open_bytes(&folder, &member(level, os, name, &[], data)).unwrap();
        assert_eq!(
            names(&snapshot),
            [std::str::from_utf8(name).unwrap()],
            "{what}"
        );
        assert_eq!(copied(&snapshot, 0).unwrap(), data, "{what}");
        assert_eq!(snapshot.entries[0].container.checksums.len(), 1, "{what}");
    }
}

#[test]
fn mac_names_are_read_as_japanese_or_western_text() {
    let folder = Folder::new();
    for (raw, shown) in [
        (b"\x8a\xbf\x8e\x9a".as_slice(), "漢字"),
        // The second byte of this one is a backslash.
        (b"\x95\x5c.txt", "表.txt"),
        (b"R\x8esum\x8e", "Résumé"),
        (b"\xa9 1995", "© 1995"),
        // A slash is part of a name, and a colon stands for it elsewhere.
        (b"1/2", "1:2"),
    ] {
        let file = MacFile { name: raw, ..FILE };
        let bytes = member(1, b'm', raw, &[], &file.bytes());
        let snapshot = open_bytes(&folder, &bytes).unwrap();
        let sidecar = format!("._{shown}");
        assert_eq!(names(&snapshot), [shown, sidecar.as_str()]);
        assert_eq!(copied(&snapshot, 0).unwrap(), FILE.data);
        let hex: String = raw.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(snapshot.entries[0].raw_name_hex, hex);
    }
}

/// A folder is in an extended header, with 0xff between its parts.
#[test]
fn the_folder_of_a_mac_file_comes_from_its_own_header() {
    let folder = Folder::new();
    let extra = b"\x02one\xfftwo\xff\0\0";
    let bytes = member(1, b'm', FILE.name, extra, &FILE.bytes());
    let snapshot = open_bytes(&folder, &bytes).unwrap();
    assert_eq!(names(&snapshot), ["one/two/Read Me", "one/two/._Read Me"]);

    // A full path begins with the name of the disk.
    let extra = b"\x02\xffDisk\xffone\xff\0\0";
    let bytes = member(1, b'm', FILE.name, extra, &FILE.bytes());
    let snapshot = open_bytes(&folder, &bytes).unwrap();
    assert_eq!(names(&snapshot), ["Disk/one/Read Me", "Disk/one/._Read Me"]);
    assert_eq!(
        snapshot.entries[0].raw_name_hex,
        "ff4469736bff6f6e65ff52656164204d65"
    );

    // Nothing but the separator names no folder.
    let root = Packed {
        method: b"-lhd-",
        level: 1,
        os: b'm',
        name: b"",
        extra: b"\x02\xff\0\0",
        packed: &[],
        size: 0,
        crc: 0,
    };
    let bytes = archive(&[root.member()]);
    let snapshot = open_bytes(&folder, &bytes).unwrap();
    assert!(snapshot.entries.is_empty());
    assert_eq!(snapshot.warnings.len(), 1);
}

#[test]
fn a_file_without_finder_information_or_resource_fork_is_one_entry() {
    let folder = Folder::new();
    let mut bytes = MacFile {
        resource: &[],
        ..FILE
    }
    .bytes();
    bytes[65..73].fill(0);
    let bytes = member(1, b'm', FILE.name, &[], &bytes);
    let snapshot = open_bytes(&folder, &bytes).unwrap();
    assert_eq!(names(&snapshot), ["Read Me"]);
    assert_eq!(copied(&snapshot, 0).unwrap(), FILE.data);
}
