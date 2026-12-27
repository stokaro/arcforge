//! Volume groups of LVM (#1143). `research/disk-fixtures/lvm.py` made the disk,
//! and its hashes are what Linux read from the volumes.
use super::linux_volumes::{change, places, sparse};
use super::*;
use sha2::{Digest as _, Sha256};

const DISK: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/lvm-disk.img.gz");
const HASHES: &str = include_str!("../../../../../../../tests/fixtures/disk/lvm.json");
const PART: usize = 3 << 20;

fn names(doc: &ArchiveSnapshot) -> Vec<&str> {
    let rows = doc.entries.iter();
    rows.map(|row| &*row.name.display).collect()
}

fn partition(folder: &Folder, image: &[u8], number: u64) -> ArchiveSnapshot {
    let parent = open(&folder.write("disk.img", image), &budget(), None).unwrap();
    nested(&parent, number, &budget(), None).unwrap()
}

#[test]
fn the_volumes_of_a_group_on_three_partitions_open_from_each_of_them() {
    let folder = Folder::new();
    let image = image(DISK);
    let hashes: serde_json::Value = serde_json::from_str(HASHES).unwrap();
    for number in 0..3 {
        let group = partition(&folder, &image, number);
        assert_eq!(group.capabilities().format.id, "lvm");
        assert_eq!(names(&group), ["root.img", "only-first.img", "striped.img"]);
        assert!(group.warnings.is_empty(), "{:?}", group.warnings);
        for row in &group.entries {
            let data = read_entry(&group, row.id).unwrap();
            let wanted = &hashes[row.name.display.trim_end_matches(".img")];
            assert_eq!(wanted["size"], data.len(), "{}", row.name.display);
            let hash = format!("{:x}", Sha256::digest(&data));
            assert_eq!(wanted["sha256"], hash, "{number} {}", row.name.display);
        }
        let root = nested(&group, 0, &budget(), None).unwrap();
        assert_eq!(root.capabilities().format.id, "ext4");
        let notes = root
            .entries
            .iter()
            .find(|row| row.name.display == "notes.txt");
        let notes = read_entry(&root, notes.unwrap().id).unwrap();
        assert!(notes.starts_with(b"000000 The volume root has this line."));
    }
}

#[test]
fn a_volume_without_its_physical_volume_is_named_and_the_others_open() {
    let folder = Folder::new();
    let mut image = image(DISK);
    // The label of the second one is gone.
    let at = (1 << 20) + PART;
    image[at..at + 4096].fill(0);
    let group = partition(&folder, &image, 0);
    assert!(
        group.warnings[0].contains("1 of them"),
        "{:?}",
        group.warnings
    );
    assert!(read_entry(&group, 1).is_ok());
    for id in [0, 2] {
        let reason = &group.entry(id).unwrap().warnings[0];
        assert!(
            reason.contains("pv1") && reason.contains("not in this image"),
            "{reason}"
        );
        assert!(matches!(
            read_entry(&group, id),
            Err(ArchiveError::Unsupported(_))
        ));
    }
}

#[test]
fn a_damaged_description_is_taken_from_another_physical_volume() {
    let folder = Folder::new();
    let mut image = image(DISK);
    let area = (1 << 20) + 4096;
    image[area + 512..area + 8192].fill(b'x');
    let group = partition(&folder, &image, 0);
    assert_eq!(names(&group), ["root.img", "only-first.img", "striped.img"]);
    assert!(read_entry(&group, 0).is_ok());
}

/// A physical volume of one MiB with a description.
fn physical(text: &str) -> Vec<u8> {
    let checksum = |bytes: &[u8]| {
        let mut hasher = crc32fast::Hasher::new_with_initial(!0xf597_a6cf);
        hasher.update(bytes);
        (!hasher.finalize()).to_le_bytes()
    };
    let mut image = vec![0; 1 << 20];
    let label = &mut image[512..1024];
    label[..8].copy_from_slice(b"LABELONE");
    label[8] = 1;
    label[20] = 32;
    label[24..32].copy_from_slice(b"LVM2 001");
    label[32..64].copy_from_slice(&[b'a'; 32]);
    for (at, value) in [(72, 1 << 16), (104, 4096), (112, 60 << 10)] {
        label[at..at + 8].copy_from_slice(&u64::to_le_bytes(value));
    }
    let sum = checksum(&label[20..]);
    label[16..20].copy_from_slice(&sum);
    let header = &mut image[4096..4608];
    header[4..20].copy_from_slice(b" LVM2 x[5A%r0N*>");
    header[20] = 1;
    for (at, value) in [
        (24, 4096),
        (32, 60 << 10),
        (40, 512),
        (48, text.len() as u64),
    ] {
        header[at..at + 8].copy_from_slice(&u64::to_le_bytes(value));
    }
    header[56..60].copy_from_slice(&checksum(text.as_bytes()));
    let sum = checksum(&header[4..]);
    header[..4].copy_from_slice(&sum);
    image[4608..4608 + text.len()].copy_from_slice(text.as_bytes());
    image
}

fn group(volumes: &str) -> Vec<u8> {
    physical(&format!(
        "vg {{ seqno = 1 extent_size = 8 physical_volumes {{ pv0 {{ id = \"{}\" pe_start = 128 pe_count = 240 }} }} \
         logical_volumes {{ {volumes} }} }}",
        "a".repeat(32)
    ))
}

fn volume(name: &str, segments: &str) -> String {
    format!("{name} {{ status = [\"READ\", \"VISIBLE\"] {segments} }} ")
}

fn segment(first: u64, count: u64, more: &str) -> String {
    format!(
        "segment{} {{ start_extent = {first} extent_count = {count} {more} }} ",
        first + 1
    )
}

/// A volume can be made of others, and a wrong description could lead round.
#[test]
fn wrong_segments_are_told_and_stop() {
    let folder = Folder::new();
    let on = |name: &str, first: u64| {
        format!("type = \"striped\" stripe_count = 1 stripes = [ \"{name}\", {first} ]")
    };
    let volumes = [
        volume(
            "sound",
            &(segment(0, 2, &on("pv0", 3)) + &segment(2, 1, "type = \"zero\"")),
        ),
        volume("above", &segment(0, 1, &on("sound", 1))),
        volume("round", &segment(0, 1, &on("round", 0))),
        volume("long", &segment(0, 4, &on("sound", 0))),
        volume("behind", &segment(0, 2, &on("pv0", 239))),
        volume("cut", &segment(0, 1, &on("pv0", 239))),
        volume("gap", &segment(1, 1, &on("pv0", 0))),
        volume("empty", ""),
        volume("nobody", &segment(0, 1, &on("other", 0))),
        volume("kind", &segment(0, 1, "type = \"vdo\"")),
        volume(
            "stripes",
            &segment(
                0,
                1,
                "type = \"striped\" stripes = [ \"pv0\", 0, \"pv0\", 1 ]",
            ),
        ),
        volume(
            "list",
            &segment(0, 1, "type = \"striped\" stripes = [ \"pv0\" ]"),
        ),
        volume("huge", &segment(0, u64::MAX / 2, &on("pv0", 0))),
    ];
    let mut image = group(&volumes.concat());
    // The last extents are past the end of a cut image.
    image[(128 << 9) + 3 * 4096..][..8192].fill(b'x');
    let whole = open(&folder.write("whole", &image), &budget(), None).unwrap();
    let doc = open(&folder.write("cut", &image[..900 << 10]), &budget(), None).unwrap();
    assert!(read_entry(&whole, 5).is_ok());
    assert_eq!(
        read_entry(&doc, 0).unwrap(),
        [vec![b'x'; 8192], vec![0; 4096]].concat()
    );
    assert_eq!(read_entry(&doc, 1).unwrap(), vec![b'x'; 4096]);
    for row in &doc.entries[2..] {
        let result = read_entry(&doc, row.id);
        let name = &row.name.display;
        let count = usize::from(name != "empty.img");
        assert_eq!(row.warnings.len(), count, "{name}");
        match name.as_str() {
            "empty.img" => assert!(result.is_ok(), "{name}"),
            "kind.img" => assert!(
                matches!(result, Err(ArchiveError::Unsupported(_))),
                "{name}"
            ),
            _ => assert!(
                matches!(result, Err(ArchiveError::InvalidArchive(_))),
                "{name}"
            ),
        }
    }
}

/// Every byte of the headers and of the text is under a checksum.
#[test]
fn a_changed_byte_never_shows_other_volumes() {
    let folder = Folder::new();
    let on = "type = \"striped\" stripe_count = 1 stripes = [ \"pv0\", 3 ]";
    let image = group(&volume("sound", &segment(0, 2, on)));
    let places = (512..640).chain(4096..4200).chain((4608..5000).step_by(7));
    for at in places {
        let mut changed = image.clone();
        changed[at] ^= 0x11;
        if let Ok(doc) = open(&folder.write("disk", &changed), &budget(), None) {
            assert_eq!(names(&doc), ["sound.img"], "{at}");
        }
    }
}

/// The volumes of `research/disk-fixtures/lvm_kinds.sh`, whose hashes were
/// compared with Linux as a whole. The fixture has the start of each.
const KINDS: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/lvm-kinds.blocks.gz");
const KINDS_SIZE: u64 = 202 << 20;

/// The lines that the script writes to a volume.
fn lines(name: &str) -> Vec<u8> {
    let lines = (0..5000).map(|n| format!("{n:07} {name} has this line.\n"));
    lines.collect::<String>().into_bytes()
}

#[test]
fn volumes_of_every_kind_have_their_data() {
    let folder = Folder::new();
    let path = sparse(&folder, "disk", KINDS, KINDS_SIZE);
    let disk = open(&path, &budget(), None).unwrap();
    let group = nested(&disk, 3, &budget(), None).unwrap();
    assert!(group.warnings.is_empty(), "{:?}", group.warnings);
    let sizes = [
        ("r1", 2, 16),
        ("r1sync", 2, 16),
        ("mir", 2, 16),
        ("r0", 2, 32),
        ("r0m", 2, 32),
        ("r4", 2, 32),
        ("r5", 3, 80),
        ("r5la", 3, 120),
        ("r5ra", 3, 120),
        ("r5rs", 3, 120),
        ("r6", 3, 120),
        ("r6nr", 3, 120),
        ("r6nc", 3, 120),
        ("r10", 2, 32),
        ("cached", 2, 16),
    ];
    assert_eq!(group.entries.len(), sizes.len() + 4);
    for (name, size, known) in sizes {
        let row = group.entry(entry(&group, &format!("{name}.img"))).unwrap();
        assert!(row.warnings.is_empty(), "{name}: {:?}", row.warnings);
        let data = read_entry(&group, row.id).unwrap();
        assert_eq!(data.len(), size << 20, "{name}");
        assert!(data.starts_with(&lines(name)[..known << 10]), "{name}");
    }
    let read = |name: &str| read_entry(&group, entry(&group, name)).unwrap();
    // The original changed after its snapshot, and the snapshot did, too.
    let (origin, snapshot) = (read("origin.img"), read("snap.img"));
    let written_first = lines("origin");
    for volume in [&origin, &snapshot] {
        assert!(volume.starts_with(&written_first[..16 << 10]));
    }
    // From here on the original has other lines, and the snapshot kept these.
    let changed = 10 * 4096..90 << 10;
    assert_eq!(snapshot[changed.clone()], written_first[changed]);
    assert!(snapshot[200 * 4096..].starts_with(&lines("snap after")[..50_000]));
    // Of each block of 64 KiB the fixture has the first four.
    let (thin, before) = (read("thin.img"), read("thinsnap.img"));
    assert_eq!((thin.len(), before.len()), (20 << 20, 20 << 20));
    let block = |data: &[u8], n: usize| data[n << 16..][..4096].to_vec();
    let written = |name: &str, n: usize| lines(name)[n << 16..][..4096].to_vec();
    for n in [0, 1, 2] {
        assert_eq!(block(&thin, n), written("thin", n), "{n}");
        assert_eq!(block(&before, n), written("thin", n), "{n}");
        assert_eq!(block(&thin, 200 + n), written("thin far", n), "{n}");
    }
    assert_eq!(block(&thin, 3), written("thin after", 0));
    assert_ne!(block(&before, 3), written("thin after", 0));
    assert_eq!(block(&thin, 100), [0; 4096]);
}

/// Mirrors and RAID with copies are read without one of their devices, and the
/// others are marked.
#[test]
fn a_missing_device_leaves_what_has_another_copy() {
    let folder = Folder::new();
    let path = sparse(&folder, "disk", KINDS, KINDS_SIZE);
    // The label of the first physical volume is gone.
    change(&path, 1 << 20, &[0; 4096]);
    let disk = open(&path, &budget(), None).unwrap();
    let group = nested(&disk, 1, &budget(), None).unwrap();
    assert!(group.warnings[0].contains("1 of them"));
    let mut read = 0;
    for row in &group.entries {
        let name = row.name.display.trim_end_matches(".img");
        match read_entry(&group, row.id) {
            Ok(data) => {
                read += 1;
                assert!(data.starts_with(&lines(name)[..16 << 10]), "{name}");
            }
            Err(error) => {
                assert!(
                    matches!(error, ArchiveError::Unsupported(_)),
                    "{name}: {error:?}"
                );
                assert_eq!(row.warnings.len(), 1, "{name}");
            }
        }
        if matches!(name, "r1" | "r1sync" | "r10") {
            assert!(row.warnings.is_empty(), "{name}: {:?}", row.warnings);
        }
        if name == "mir" {
            assert!(row.warnings[0].contains("first copy"), "{:?}", row.warnings);
        }
    }
    assert!((4..group.entries.len()).contains(&read), "{read}");
}

#[test]
fn a_copy_that_was_not_filled_is_not_used() {
    let folder = Folder::new();
    let path = sparse(&folder, "disk", KINDS, KINDS_SIZE);
    // Every state of an image says that its second half is not done yet.
    for at in places(&path, b"DmRd") {
        change(&path, at + 32, &1024_u64.to_le_bytes());
    }
    let disk = open(&path, &budget(), None).unwrap();
    let group = nested(&disk, 0, &budget(), None).unwrap();
    for name in ["r1.img", "r10.img", "r5.img"] {
        let row = group.entry(entry(&group, name)).unwrap();
        assert!(
            row.warnings[0].contains("not complete"),
            "{name}: {:?}",
            row.warnings
        );
    }
    assert!(
        group
            .entry(entry(&group, "mir.img"))
            .unwrap()
            .warnings
            .is_empty()
    );
}
