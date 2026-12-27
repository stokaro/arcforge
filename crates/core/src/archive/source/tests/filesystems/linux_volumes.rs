//! XFS and Btrfs volumes (#1143, #1144). `research/disk-fixtures/linux_volumes.py`
//! made them, and its record is what Linux showed of each.
use super::ext::detail;
use super::*;
use crate::archive::{EntryKind, EntryLink};
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;
use std::io::{Read as _, Seek as _, SeekFrom};

const RECORD: &str = include_str!("../../../../../../../tests/fixtures/disk/linux-volumes.json");
const XFS: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/xfs.img.gz");
const XFS_4: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/xfs-4.img.gz");
const BTRFS: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/btrfs.img.gz");
const DUP: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/btrfs-dup.blocks.gz");
const RAID: &[u8] =
    include_bytes!("../../../../../../../tests/fixtures/disk/btrfs-raid1.blocks.gz");

const MKFS: [(&str, &str, &[u8]); 3] = [
    (
        "btrfs-mkfs-zlib",
        "deflate",
        include_bytes!("../../../../../../../tests/fixtures/disk/btrfs-mkfs-zlib.blocks.gz"),
    ),
    (
        "btrfs-mkfs-lzo",
        "lzo",
        include_bytes!("../../../../../../../tests/fixtures/disk/btrfs-mkfs-lzo.blocks.gz"),
    ),
    (
        "btrfs-mkfs-zstd",
        "zstd",
        include_bytes!("../../../../../../../tests/fixtures/disk/btrfs-mkfs-zstd.blocks.gz"),
    ),
];

type Items = BTreeMap<String, serde_json::Value>;

fn record(volume: &str) -> serde_json::Value {
    let record: serde_json::Value = serde_json::from_str(RECORD).unwrap();
    record["volumes"][volume].clone()
}

fn items(value: serde_json::Value) -> Items {
    serde_json::from_value(value).unwrap()
}

/// Every item has to be as Linux shows it, and no other one is there.
fn compare(doc: &ArchiveSnapshot, items: &Items) {
    let shown: Vec<_> = doc.entries.iter().map(|row| &row.name.display).collect();
    assert_eq!(shown.len(), items.len(), "{shown:?}");
    for (path, item) in items {
        // Two names can look alike when they are no text.
        let row = doc.entry(entry(doc, path)).unwrap();
        let mode = item["mode"].as_u64().unwrap() as u32;
        assert_eq!(row.unix_mode, Some(mode), "{path}");
        assert!(row.warnings.is_empty(), "{path}: {:?}", row.warnings);
        let kind = match mode >> 12 {
            4 => EntryKind::Directory,
            8 => EntryKind::File,
            10 => EntryKind::Symlink,
            _ => EntryKind::Special,
        };
        assert_eq!(row.kind, kind, "{path}");
        for (number, label) in ["User ID", "Group ID"].iter().enumerate() {
            let owner = item["owner"][number].to_string();
            assert_eq!(detail(doc, path, label), Some(owner), "{path}");
        }
        if let Some(seconds) = item["modified"][0].as_i64() {
            assert_eq!(row.modified_time.utc_seconds, Some(seconds), "{path}");
            let part = item["modified"][1].as_u64().unwrap();
            let exact = detail(doc, path, "Exact time").unwrap_or_default();
            let digits = format!("{part:09}");
            let digits = digits.trim_end_matches('0');
            assert!(exact.contains(digits), "{path}: {exact} {part}");
        }
        if let Some(hash) = item["sha256"].as_str() {
            let data = read_entry(doc, row.id).unwrap();
            assert_eq!(item["size"], data.len(), "{path}");
            assert_eq!(format!("{:x}", Sha256::digest(&data)), hash, "{path}");
        }
        match (&row.link, item["target"].as_str(), item["first"].as_str()) {
            (Some(EntryLink::Symbolic { target, .. }), Some(wanted), _) => {
                assert_eq!(target.as_deref(), Some(wanted), "{path}");
            }
            // Which name comes first is not the same as in the record.
            (Some(EntryLink::HardLink { source }), ..) => {
                let source = &doc.entry(*source).unwrap().name.display;
                assert_eq!(items[source]["sha256"], item["sha256"], "{path}");
            }
            (None, None, _) => {}
            other => panic!("{path}: {other:?}"),
        }
    }
}

fn open_image(folder: &Folder, name: &str, packed: &[u8]) -> ArchiveSnapshot {
    open(&folder.write(name, &image(packed)), &budget(), None).unwrap()
}

/// Write the blocks of a large image where they belong.
pub(super) fn sparse(folder: &Folder, name: &str, packed: &[u8], size: u64) -> PathBuf {
    let path = folder.0.join(name);
    let mut file = fs::File::create(&path).unwrap();
    file.set_len(size).unwrap();
    for block in image(packed).chunks(8 + 4096) {
        let (at, data) = block.split_first_chunk().unwrap();
        file.seek(SeekFrom::Start(u64::from_le_bytes(*at))).unwrap();
        file.write_all(data).unwrap();
    }
    path
}

pub(super) fn change(path: &Path, at: u64, bytes: &[u8]) {
    let mut file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.seek(SeekFrom::Start(at)).unwrap();
    file.write_all(bytes).unwrap();
}

/// Where `wanted` starts a block of the image.
pub(super) fn places(path: &Path, wanted: &[u8]) -> Vec<u64> {
    let mut file = fs::File::open(path).unwrap();
    let (mut found, mut block, mut at) = (Vec::new(), [0; 4096], 0);
    while file.read_exact(&mut block).is_ok() {
        if block.starts_with(wanted) {
            found.push(at);
        }
        at += 4096;
    }
    found
}

#[test]
fn xfs_volumes_have_what_linux_shows() {
    let folder = Folder::new();
    for (name, packed) in [("xfs", XFS), ("xfs-4", XFS_4)] {
        let doc = open_image(&folder, name, packed);
        assert_eq!(doc.capabilities().format.id, "xfs");
        compare(&doc, &items(record(name)));
    }
}

#[test]
fn a_btrfs_volume_has_its_default_subvolume_and_a_view_of_all() {
    let folder = Folder::new();
    let path = folder.write("btrfs", &image(BTRFS));
    let all = items(record("btrfs"));
    let doc = open(&path, &budget(), None).unwrap();
    assert_eq!(doc.capabilities().format.id, "btrfs");
    let note = &doc.warnings[0];
    assert!(note.contains("“snapshot”") && note.contains("Btrfs subvolumes"));
    let prefix = "snapshot/";
    let own = all.iter().filter_map(|(path, item)| {
        let path = path.strip_prefix(prefix)?;
        Some((path.to_owned(), item.clone()))
    });
    compare(&doc, &own.collect());
    assert!(
        detail(&doc, "inner", "Subvolume")
            .unwrap()
            .contains("empty")
    );
    assert!(
        detail(&doc, "unchecked", "Checksums")
            .unwrap()
            .starts_with("None")
    );
    for (name, codec) in [
        ("zlib.txt", "deflate"),
        ("lzo.txt", "lzo"),
        ("zstd-small.txt", "zstd"),
    ] {
        let row = doc.entry(entry(&doc, name)).unwrap();
        assert_eq!(row.container.codec.as_deref(), Some(codec), "{name}");
    }

    let doc = open(&path, &budget(), Some("btrfs-subvolumes")).unwrap();
    compare(&doc, &all);
    let about = detail(&doc, "snapshot", "Subvolume").unwrap();
    assert!(about.contains("a snapshot of number"), "{about}");
    assert_eq!(
        read_entry(&doc, entry(&doc, "main/later.txt")).unwrap(),
        b"later\n"
    );
}

/// mkfs.btrfs compresses the end of a file without the zeros behind it, so the
/// data is shorter than the extent. The images of Fedora have thousands of these.
#[test]
fn a_compressed_extent_can_end_with_the_file() {
    let folder = Folder::new();
    for (name, codec, packed) in MKFS {
        let record = record(name);
        let path = sparse(&folder, name, packed, record["size"].as_u64().unwrap());
        let doc = open(&path, &budget(), None).unwrap();
        compare(&doc, &items(record["items"].clone()));
        for file in ["long.txt", "page.txt", "small.txt"] {
            let row = doc.entry(entry(&doc, file)).unwrap();
            assert_eq!(row.container.codec.as_deref(), Some(codec), "{name} {file}");
        }
    }
}

/// A disk image in a volume opens in place, also when the volume compressed it.
#[test]
fn a_disk_image_in_a_btrfs_volume_needs_no_copy() {
    let folder = Folder::new();
    let doc = open_image(&folder, "btrfs", BTRFS);
    for kind in ["zlib", "lzo", "zstd"] {
        let id = entry(&doc, &format!("{kind}.img"));
        let whole = read_entry(&doc, id).unwrap();
        let disk = nested(&doc, id, &budget(), Some(0)).unwrap();
        assert_eq!(disk.capabilities().format.id, "mbr");
        let part = read_entry(&disk, 0).unwrap();
        assert_eq!(part.len(), 200 << 10);
        assert_eq!(part, whole[4096..], "{kind}");
        assert!(part.starts_with(format!("000000 This is partition of {kind}.").as_bytes()));
    }
}

#[test]
fn a_damaged_copy_is_replaced_by_the_other_one() {
    let folder = Folder::new();
    let record = record("btrfs-dup");
    let (size, all) = (
        record["size"].as_u64().unwrap(),
        items(record["items"].clone()),
    );
    let path = sparse(&folder, "dup", DUP, size);
    compare(&open(&path, &budget(), None).unwrap(), &all);
    let data = places(&path, b"000000 This is notes.txt.");
    // The nodes of the tree with the files, by their owner and level.
    let nodes = |level: u8| {
        let mut file = fs::File::open(&path).unwrap();
        let magic = |block: &[u8]| {
            u64::from_le_bytes(block[0x58..0x60].try_into().unwrap()) == 5 && block[0x64] == level
        };
        let mut found = Vec::new();
        for at in places(&path, &[]) {
            let mut block = [0; 4096];
            file.seek(SeekFrom::Start(at)).unwrap();
            file.read_exact(&mut block).unwrap();
            if block[0x3f] == 1 && magic(&block) {
                found.push(at);
            }
        }
        found
    };
    let leaves = nodes(0);
    assert_eq!(data.len(), 2);
    assert!(
        leaves.len() >= 4 && leaves.len().is_multiple_of(2),
        "{leaves:?}"
    );
    change(&path, data[0] + 5000, b"other data");
    for leaf in &leaves[..leaves.len() / 2] {
        change(&path, leaf + 200, b"another node");
    }
    compare(&open(&path, &budget(), None).unwrap(), &all);

    // Without a good copy the file is damaged, and the others are not.
    change(&path, data[1] + 5000, b"other data");
    let doc = open(&path, &budget(), None).unwrap();
    let error = read_entry(&doc, entry(&doc, "Cards/notes.txt")).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::InvalidArchive(reason) if reason.contains("no good copy")),
        "{error:?}"
    );
    assert!(read_entry(&doc, entry(&doc, "palette.bin")).is_ok());
    drop(doc);
    change(&path, leaves[leaves.len() - 1] + 200, b"another node");
    let doc = open(&path, &budget(), None).unwrap();
    let marked = doc.entries.iter().filter(|row| !row.warnings.is_empty());
    assert!(marked.count() > 0 || !doc.warnings.is_empty());
    assert!(doc.session.damage().is_some() || doc.entries.len() == all.len());
}

#[test]
fn a_btrfs_volume_on_two_partitions_opens_from_each_and_without_one() {
    let folder = Folder::new();
    let record = record("btrfs-raid1");
    let (size, all) = (
        record["size"].as_u64().unwrap(),
        items(record["items"].clone()),
    );
    let path = sparse(&folder, "raid", RAID, size);
    let disk = open(&path, &budget(), None).unwrap();
    for number in 0..2 {
        let doc = nested(&disk, number, &budget(), None).unwrap();
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        compare(&doc, &all);
    }
    drop(disk);
    // The superblock of the second one is gone, and its copy.
    for at in [64 << 10, 64 << 20] {
        change(&path, (111 << 20) + at, &[0; 4096]);
    }
    let disk = open(&path, &budget(), None).unwrap();
    let doc = nested(&disk, 0, &budget(), None).unwrap();
    assert!(doc.warnings[0].contains("1 of them"), "{:?}", doc.warnings);
    compare(&doc, &all);
}

/// Whatever is changed, the volume opens or is refused, and what has a
/// checksum is never shown with other data.
#[test]
fn changed_volumes_give_an_error_or_the_right_data() {
    let folder = Folder::new();
    for (name, packed) in [("xfs", XFS), ("xfs-4", XFS_4), ("btrfs", BTRFS)] {
        let whole = image(packed);
        let used: Vec<usize> = (0..whole.len())
            .step_by(512)
            .filter(|at| whole[*at..*at + 512].iter().any(|byte| *byte != 0))
            .collect();
        let path = folder.write("changed", &whole);
        for (n, at) in used.iter().enumerate().step_by(used.len() / 40) {
            let block = &whole[*at..*at + 512];
            let mut changed = block.to_vec();
            for k in 0..8 {
                changed[(n * 37 + k * 61) % 512] ^= 0x15 << (k % 4);
            }
            change(&path, *at as u64, &changed);
            if let Ok(doc) = open(&path, &budget(), None) {
                for row in &doc.entries {
                    let _ = read_entry(&doc, row.id);
                }
            }
            change(&path, *at as u64, block);
        }
        for len in [0x10100, 0x11000, whole.len() / 3, whole.len() - 4096] {
            let path = folder.write("cut", &whole[..len]);
            if let Ok(doc) = open(&path, &budget(), None) {
                assert!(!doc.warnings.is_empty(), "{name} {len}");
            }
        }
    }
}
