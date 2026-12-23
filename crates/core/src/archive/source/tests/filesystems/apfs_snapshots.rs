//! APFS snapshots that tmutil made on macOS 27, with the files macOS read
//! from each and the images of them that macOS mounted, recorded in
//! tests/fixtures/disk/apfs-snapshots.json.
use super::apple::{APFS, changed, le32, objects, seal};
use super::*;
use crate::archive::EntryKind;
use serde_json::Value;
use sha2::{Digest as _, Sha256};

const IMAGE: &[u8] =
    include_bytes!("../../../../../../../tests/fixtures/disk/apfs-snapshots.img.gz");
const VOLUMES: &[u8] =
    include_bytes!("../../../../../../../tests/fixtures/disk/apfs-snapshots-volumes.img.gz");
const DMG: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/apfs-snapshots.dmg");
const RECORD: &str = include_str!("../../../../../../../tests/fixtures/disk/apfs-snapshots.json");
const VIEW: &str = "apfs-snapshots";
const LENGTH: u64 = 16 << 20;

/// Kinds of APFS objects.
const CONTAINER: usize = 0x01;
const TREE: usize = 0x02;
const VOLUME: usize = 0x0d;
const SNAPSHOT_TREE: usize = 0x10;
/// Fields of a volume superblock.
const FLAGS: usize = 264;
const COUNT: usize = 216;
const REVERT_XID: usize = 160;
const REVERT_SUPERBLOCK: usize = 168;

fn record(image: &str) -> Value {
    let record: Value = serde_json::from_str(RECORD).unwrap();
    record["images"][image].clone()
}

/// Write the stored start of an image and give it its length.
fn write(dir: &Folder, name: &str, bytes: &[u8], length: u64) -> PathBuf {
    let path = dir.write(name, bytes);
    let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len(length).unwrap();
    path
}

fn inner(parent: &ArchiveSnapshot, id: EntryId, open_as: Option<&str>) -> ArchiveSnapshot {
    let (policy, limits, budget) = (
        FilenamePolicy::default(),
        ArchiveLimits::default(),
        budget(),
    );
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    request.open_as = open_as;
    builtin_registry()
        .open_nested(parent, id, &request)
        .unwrap()
}

fn paths(doc: &ArchiveSnapshot) -> Vec<&str> {
    doc.entries
        .iter()
        .map(|e| e.name.display.as_str())
        .collect()
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn detail(doc: &ArchiveSnapshot, id: Option<EntryId>, label: &str) -> Option<String> {
    let details = doc.session.metadata_properties(id).format_details;
    let found = details.into_iter().find(|d| d.label == label);
    found.map(|d| d.value)
}

/// Compare the files of a volume with those macOS read: every name, the
/// data of the files and the targets of the links. The AppleDouble members
/// hold the attributes. The record leaves out the log of file events that
/// macOS keeps on a volume mounted for writing.
fn same_files(doc: &ArchiveSnapshot, files: &Value) {
    let files = files.as_object().unwrap();
    let mut found: Vec<&str> = paths(doc);
    found.retain(|path| {
        !path.starts_with(".fseventsd") && !path.rsplit('/').next().unwrap().starts_with("._")
    });
    found.sort_unstable();
    let mut wanted: Vec<&str> = files.keys().map(String::as_str).collect();
    wanted.sort_unstable();
    assert_eq!(found, wanted);
    for (path, wanted) in files {
        let id = entry(doc, path);
        let row = doc.entry(id).unwrap();
        match wanted["kind"].as_str().unwrap() {
            "directory" => assert!(row.is_directory, "{path}"),
            "symlink" => {
                assert_eq!(row.kind, EntryKind::Symlink, "{path}");
                let target = wanted["target"].as_str().unwrap();
                assert_eq!(read_entry(doc, id).unwrap(), target.as_bytes());
            }
            _ => {
                assert_eq!(row.kind, EntryKind::File, "{path}");
                let data = read_entry(doc, id).unwrap();
                assert_eq!(hash(&data), wanted["sha256"], "{path}");
            }
        }
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let name = path.rsplit('/').next().unwrap();
        let double = format!(
            "{folder}{}._{name}",
            if folder.is_empty() { "" } else { "/" }
        );
        let attributes = wanted["attributes"].as_object();
        assert_eq!(
            paths(doc).contains(&double.as_str()),
            attributes.is_some(),
            "{path}"
        );
        if let Some(attributes) = attributes {
            let data = read_entry(doc, entry(doc, &double)).unwrap();
            let parsed = crate::archive::apple_double::parse(&data).unwrap();
            assert_eq!(parsed.attributes.len(), attributes.len());
            for attribute in parsed.attributes {
                let hex: String = attribute.value.iter().map(|b| format!("{b:02X}")).collect();
                assert_eq!(attributes[attribute.name], hex);
            }
        }
    }
}

/// Check the list of the one-volume sample's snapshots and the files of
/// each.
fn check_list(list: &ArchiveSnapshot) {
    assert_eq!(list.capabilities().format.id, VIEW);
    assert!(!list.capabilities().format.write);
    let record = record(VIEW);
    let snapshots = record["snapshots"].as_object().unwrap();
    let names: Vec<String> = snapshots.keys().map(|name| format!("{name}.img")).collect();
    assert_eq!(paths(list), names);
    for (name, wanted) in snapshots {
        let id = entry(list, &format!("{name}.img"));
        let row = list.entry(id).unwrap();
        assert_eq!(row.container.size, Some(LENGTH));
        // tmutil names a snapshot after the local time it was made at.
        let (date, time) = (&name[22..32], &name[33..39]);
        let time = format!("{date} {}:{}:", &time[..2], &time[2..4]);
        assert!(row.modified.as_ref().unwrap().starts_with(&time), "{row:?}");
        assert_eq!(detail(list, Some(id), "Volume").unwrap(), "Field Kit");
        assert_eq!(detail(list, Some(id), "Snapshot").unwrap(), *name);
        assert_eq!(
            detail(list, Some(id), "Transaction ID").unwrap(),
            wanted["xid"].to_string()
        );
        let files = inner(list, id, None);
        assert_eq!(files.capabilities().format.id, "apfs");
        same_files(&files, &wanted["files"]);
        let goes_back = detail(&files, None, "Goes back to").unwrap();
        assert!(goes_back.contains(name.as_str()), "{goes_back}");
    }
}

#[test]
fn each_snapshot_is_an_image_that_macos_mounts_with_the_files_of_that_time() {
    let dir = Folder::new();
    let path = write(&dir, "Field Kit.img", &image(IMAGE), LENGTH);
    let found = detect_file(&path, &budget()).unwrap();
    assert_eq!(
        found
            .interpretations
            .iter()
            .map(|i| i.id.as_str())
            .collect::<Vec<_>>(),
        ["apfs@0", "raw-disk@0", "apfs-snapshots@0"]
    );
    let record = record(VIEW);
    // The volume itself lists each file once.
    let doc = open(&path, &budget(), None).unwrap();
    same_files(&doc, &record["files"]);
    assert_eq!(
        detail(&doc, None, "Snapshots").unwrap(),
        "2; see APFS snapshots in Open As"
    );
    assert_eq!(detail(&doc, None, "Goes back to"), None);
    for choice in ["APFS snapshots", "apfs-snapshots@0", VIEW] {
        check_list(&open(&path, &budget(), Some(choice)).unwrap());
    }
    // The bytes are those of the images that macOS mounted.
    let list = open(&path, &budget(), Some(VIEW)).unwrap();
    for (name, wanted) in record["snapshots"].as_object().unwrap() {
        let id = entry(&list, &format!("{name}.img"));
        let data = read_entry(&list, id).unwrap();
        assert_eq!(hash(&data), wanted["image_sha256"], "{name}");
        // A copy of it opens the same way, without the list around it.
        let copy = dir.write("Copy.img", &data);
        same_files(&open(&copy, &budget(), None).unwrap(), &wanted["files"]);
    }
}

#[test]
fn snapshots_open_in_a_dmg_and_in_a_partition() {
    let dir = Folder::new();
    let dmg = open(&dir.write("Kit.dmg", DMG), &budget(), None).unwrap();
    assert_eq!(dmg.capabilities().format.id, "dmg");
    check_list(&inner(&dmg, 0, Some(VIEW)));

    // One MBR partition that starts at 1 MiB, with other bytes around it.
    let mut disk = vec![0x5a; 1 << 20];
    disk[..512].fill(0);
    let sectors = (LENGTH / 512) as u32;
    disk[446 + 4] = 0xaf;
    disk[446 + 8..446 + 12].copy_from_slice(&2048u32.to_le_bytes());
    disk[446 + 12..446 + 16].copy_from_slice(&sectors.to_le_bytes());
    disk[510..512].copy_from_slice(&[0x55, 0xaa]);
    disk.extend(image(IMAGE));
    disk.extend([0x5a; 4096]);
    let path = dir.write("Disk.img", &disk);
    let table = open(&path, &budget(), None).unwrap();
    assert_eq!(table.capabilities().format.id, "mbr");
    let list = inner(&table, 0, Some(VIEW));
    check_list(&list);
    let id = list.entries[0].id;
    let first = record(VIEW)["snapshots"].as_object().unwrap().clone();
    let wanted = first.values().next().unwrap();
    assert_eq!(
        hash(&read_entry(&list, id).unwrap()),
        wanted["image_sha256"]
    );
    // A change of the disk is noticed before its bytes are used.
    let files = inner(&list, id, None);
    let notes = entry(&files, "Notes.txt");
    replace(&path, &disk);
    assert!(matches!(
        read_entry(&files, notes),
        Err(ArchiveError::SourceChanged)
    ));
}

#[test]
fn a_snapshot_of_one_volume_of_several_opens_with_that_volume_alone() {
    let dir = Folder::new();
    let record = record("apfs-snapshots-volumes");
    let stored = image(VOLUMES);
    let path = write(&dir, "Volumes.img", &stored, 1 << 30);
    let now = open(&path, &budget(), None).unwrap();
    let list = open(&path, &budget(), Some(VIEW)).unwrap();
    let volumes = record["volumes"].as_object().unwrap();
    let mut names = Vec::new();
    for (volume, wanted) in volumes {
        let current = entry(&now, &format!("{volume}/Name.txt"));
        assert_eq!(
            hash(&read_entry(&now, current).unwrap()),
            wanted["files"]["Name.txt"]["sha256"]
        );
        names.push(volume.clone());
        for (name, wanted) in wanted["snapshots"].as_object().unwrap() {
            let path = format!("{volume}/{name}.img");
            let id = entry(&list, &path);
            assert_eq!(detail(&list, Some(id), "Volume").unwrap(), *volume);
            let files = inner(&list, id, None);
            same_files(&files, &wanted["files"]);
            assert_eq!(detail(&files, None, "Volume name").unwrap(), *volume);
            // The rest of the image, up to 1 GiB, is zeros.
            let whole = inner(&list, id, Some("raw-disk"));
            let mut prefix = vec![0; stored.len()];
            let source = &whole.origin.as_ref().unwrap().source;
            let mut at = 0;
            while at < prefix.len() {
                let n = source.read_at(at as u64, &mut prefix[at..]).unwrap();
                assert!(n > 0);
                at += n;
            }
            assert_eq!(hash(&prefix), wanted["stored_sha256"], "{path}");
            names.push(path);
        }
    }
    assert_eq!(paths(&list), names);
}

/// The offsets of the newest superblocks of the volume in `b`, and of the
/// superblocks its snapshots keep, oldest first.
fn superblocks(b: &[u8]) -> (usize, Vec<usize>) {
    let xid = |at: &usize| u64::from_le_bytes(b[at + 16..at + 24].try_into().unwrap());
    let (mut kept, live): (Vec<usize>, Vec<usize>) = objects(b, VOLUME, 0)
        .into_iter()
        .partition(|at| le32(b, at + 24) >> 30 == 1);
    kept.sort_by_key(xid);
    (live.into_iter().max_by_key(xid).unwrap(), kept)
}

/// A copy of `original` whose object at `at` has `bytes` at `field`.
fn with(original: &[u8], at: usize, field: usize, bytes: &[u8]) -> Vec<u8> {
    let mut b = original.to_vec();
    b[at + field..at + field + bytes.len()].copy_from_slice(bytes);
    seal(&mut b[at..at + 4096]);
    b
}

#[test]
fn a_volume_marked_to_go_back_shows_that_snapshot_and_says_so() {
    let dir = Folder::new();
    let original = image(IMAGE);
    let record = record(VIEW);
    let snapshots = record["snapshots"].as_object().unwrap();
    let (live, kept) = superblocks(&original);
    assert_eq!(kept.len(), 2);
    for ((name, wanted), kept) in snapshots.iter().zip(&kept) {
        let xid = wanted["xid"].as_u64().unwrap().to_le_bytes();
        let block = (*kept as u64 / 4096).to_le_bytes();
        // Either field names the snapshot. The transaction decides when
        // both are set.
        let by_xid = with(&original, live, REVERT_XID, &xid);
        let by_block = with(&original, live, REVERT_SUPERBLOCK, &block);
        let both = with(&by_xid, live, REVERT_SUPERBLOCK, &1u64.to_le_bytes());
        for marked in [by_xid, by_block, both] {
            let doc = open(&write(&dir, "Marked", &marked, LENGTH), &budget(), None).unwrap();
            same_files(&doc, &wanted["files"]);
            assert_eq!(
                detail(&doc, None, "Goes back to").unwrap(),
                format!("The snapshot “{name}”, whose files are shown")
            );
            // The list and its images do not depend on the mark.
            let path = write(&dir, "Marked", &marked, LENGTH);
            check_list(&open(&path, &budget(), Some(VIEW)).unwrap());
        }
    }
    let lost = with(&original, live, REVERT_XID, &7u64.to_le_bytes());
    refused(
        &dir,
        &lost,
        None,
        "goes back to a snapshot it does not have",
    );
    // In a container of several volumes only the marked one goes back.
    let original = image(VOLUMES);
    let (live, kept) = superblocks(&original);
    let marked = with(
        &original,
        live,
        REVERT_SUPERBLOCK,
        &(kept[1] as u64 / 4096).to_le_bytes(),
    );
    let doc = open(&write(&dir, "Marked", &marked, 1 << 30), &budget(), None).unwrap();
    let read = |path| read_entry(&doc, entry(&doc, path)).unwrap();
    assert_eq!(read("First/Name.txt"), b"First, version 2\n");
    assert_eq!(read("Second/Name.txt"), b"Second, version 1\n");
    assert_eq!(
        detail(&doc, Some(entry(&doc, "First")), "Goes back to"),
        None
    );
    assert!(detail(&doc, Some(entry(&doc, "Second")), "Goes back to").is_some());
}

fn refused(dir: &Folder, bytes: &[u8], open_as: Option<&str>, reason: &str) {
    let path = write(dir, "volume", bytes, LENGTH);
    match open(&path, &budget(), open_as) {
        Err(ArchiveError::InvalidArchive(message) | ArchiveError::Unsupported(message)) => {
            assert!(message.contains(reason), "{message}: wanted {reason}")
        }
        other => panic!(
            "expected {reason}, got {:?}",
            other.map(|d| d.entries.len())
        ),
    }
}

#[test]
fn the_view_is_offered_only_for_snapshots_that_can_be_read() {
    let dir = Folder::new();
    let offers = |bytes: &[u8], length| {
        let path = write(&dir, "volume", bytes, length);
        let found = detect_file(&path, &budget()).unwrap();
        found.find("apfs").unwrap();
        found.find(VIEW).is_ok()
    };
    let plain = image(APFS);
    assert!(!offers(&plain, plain.len() as u64));
    let path = write(&dir, "plain", &plain, plain.len() as u64);
    assert!(open(&path, &budget(), Some(VIEW)).is_err());
    let original = image(IMAGE);
    assert!(offers(&original, LENGTH));
    // An encrypted volume is refused, and so are its snapshots.
    let locked = changed(&original, VOLUME, 0, true, |o| o[FLAGS] &= !1);
    assert!(!offers(&locked, LENGTH));
    refused(&dir, &locked, None, "encrypted");
    // A damaged container names its damage when it opens.
    let damaged = changed(&original, CONTAINER, 0, false, |o| o[100] ^= 1);
    assert!(!offers(&damaged, LENGTH));
    refused(&dir, &damaged, None, "checksum");
}

/// The leaf nodes of the snapshot tree, and `change` made to the value of
/// each of their records of `kind`.
fn records(original: &[u8], kind: u64, change: impl Fn(&mut [u8])) -> Vec<u8> {
    let le16 = |b: &[u8], at: usize| usize::from(u16::from_le_bytes([b[at], b[at + 1]]));
    let mut b = original.to_vec();
    let mut found = 0;
    for at in objects(original, TREE, SNAPSHOT_TREE) {
        let node = &mut b[at..at + 4096];
        let toc = 56 + le16(node, 40);
        let keys = toc + le16(node, 42);
        for entry in (0..le32(node, 36)).map(|i| toc + 8 * i) {
            let key = keys + le16(node, entry);
            if u64::from_le_bytes(node[key..key + 8].try_into().unwrap()) >> 60 == kind {
                let value = 4096 - 40 - le16(node, entry + 4);
                let end = value + le16(node, entry + 6);
                change(&mut node[value..end]);
                found += 1;
            }
        }
        seal(node);
    }
    assert!(found > 0);
    b
}

#[test]
fn damaged_snapshot_records_are_refused_and_the_current_files_still_open() {
    let dir = Folder::new();
    let original = image(IMAGE);
    let now = record(VIEW)["files"].clone();
    let (live, _) = superblocks(&original);
    for (bytes, reason) in [
        (
            changed(&original, TREE, SNAPSHOT_TREE, false, |o| o[100] ^= 1),
            "checksum",
        ),
        (
            changed(&original, TREE, SNAPSHOT_TREE, true, |o| o[4096 - 16] ^= 1),
            "counts",
        ),
        // The name's transaction is not the snapshot's.
        (records(&original, 11, |value| value[0] ^= 1), "disagree"),
        (with(&original, live, COUNT, &[3]), "disagree"),
        // A name longer than its record.
        (records(&original, 1, |value| value[48] = 200), "name"),
        (with(&original, live, 124, &[3]), "tree type"),
    ] {
        refused(&dir, &bytes, Some(VIEW), reason);
        let doc = open(&write(&dir, "volume", &bytes, LENGTH), &budget(), None).unwrap();
        same_files(&doc, &now);
    }
}

#[test]
fn one_snapshot_that_cannot_be_read_does_not_hide_the_others() {
    let dir = Folder::new();
    let original = image(IMAGE);
    let record = record(VIEW);
    let snapshots = record["snapshots"].as_object().unwrap();
    let (_, kept) = superblocks(&original);
    let mut broken = original.clone();
    broken[kept[0] + 300] ^= 1;
    for (bytes, reason) in [
        (broken, "checksum"),
        (with(&original, kept[0], 240, &[0; 16]), "another volume"),
        (with(&original, kept[0], FLAGS, &[0]), "encrypted"),
        (with(&original, kept[0], 56, &[0x20]), "features"),
    ] {
        let path = write(&dir, "volume", &bytes, LENGTH);
        let list = open(&path, &budget(), Some(VIEW)).unwrap();
        assert_eq!(list.entries.len(), 2);
        let row = &list.entries[0];
        if reason != "features" {
            assert!(row.warnings.iter().any(|w| w.contains(reason)), "{row:?}");
        }
        assert!(!row.warnings.is_empty(), "{row:?}");
        assert!(read_entry(&list, row.id).is_err());
        assert!(nested(&list, row.id, &budget(), None).is_err());
        let files = inner(&list, list.entries[1].id, None);
        same_files(&files, &snapshots.values().nth(1).unwrap()["files"]);
    }
    // Snapshots that macOS had not finished removing.
    let path = write(
        &dir,
        "volume",
        &records(&original, 1, |value| value[44] |= 2),
        LENGTH,
    );
    let list = open(&path, &budget(), Some(VIEW)).unwrap();
    for row in &list.entries {
        assert!(row.warnings.iter().any(|w| w.contains("being removed")));
    }
}

/// A copy of `original` whose checkpoint area holds `copies` more
/// superblocks of the newest transaction.
fn repeated(original: &[u8], copies: usize) -> Vec<u8> {
    let xid = |at: usize| u64::from_le_bytes(original[at + 16..at + 24].try_into().unwrap());
    let newest = objects(original, CONTAINER, 0)
        .into_iter()
        .filter(|at| *at != 0)
        .max_by_key(|at| xid(*at))
        .unwrap();
    let count = le32(original, 104) as usize;
    let base = u64::from_le_bytes(original[112..120].try_into().unwrap()) as usize;
    let mut b = original.to_vec();
    for at in (base..base + count)
        .map(|block| block * 4096)
        .filter(|at| *at != newest)
        .take(copies)
    {
        b.copy_within(newest..newest + 4096, at);
    }
    b
}

#[test]
fn a_repeated_container_superblock_is_bounded() {
    let dir = Folder::new();
    let original = image(IMAGE);
    let path = write(&dir, "two", &repeated(&original, 2), LENGTH);
    check_list(&open(&path, &budget(), Some(VIEW)).unwrap());
    let many = repeated(&original, 3);
    refused(&dir, &many, None, "repeated in its checkpoints");
}

#[test]
fn a_read_limit_is_named_instead_of_hiding_the_view() {
    let dir = Folder::new();
    let path = write(&dir, "volume", &image(IMAGE), LENGTH);
    let mut opened = 0;
    for kib in (4..=2048).step_by(4) {
        let limits = TraversalLimits {
            max_read_bytes: kib << 10,
            ..Default::default()
        };
        let budget = TraversalBudget::new(limits, &CancellationToken::new());
        match open(&path, &budget, Some(VIEW)) {
            Ok(_) => opened += 1,
            Err(ArchiveError::LimitExceeded(_)) => assert_eq!(opened, 0),
            Err(other) => panic!("{kib} KiB: {other}"),
        }
    }
    assert!(opened > 0);
}

#[test]
fn damaged_snapshots_of_one_volume_do_not_hide_the_others() {
    let dir = Folder::new();
    let original = image(VOLUMES);
    let (live, kept) = superblocks(&original);
    let file = |doc: &ArchiveSnapshot, path| read_entry(doc, entry(doc, path)).unwrap();
    // The newest volume superblock is the one of “Second”.
    let lost = with(&original, live, REVERT_XID, &7u64.to_le_bytes());
    let doc = open(&write(&dir, "lost", &lost, 1 << 30), &budget(), None).unwrap();
    assert_eq!(file(&doc, "First/Name.txt"), b"First, version 2\n");
    let row = entry(&doc, "Second");
    let reason = detail(&doc, Some(row), "Not read").unwrap();
    assert!(reason.contains("does not have"), "{reason}");
    assert_eq!(
        paths(&doc)
            .iter()
            .filter(|p| p.starts_with("Second"))
            .count(),
        1
    );
    // The snapshot the mark names is damaged.
    let block = (kept[1] as u64 / 4096).to_le_bytes();
    let mut broken = with(&original, live, REVERT_SUPERBLOCK, &block);
    broken[kept[1] + 300] ^= 1;
    let doc = open(&write(&dir, "broken", &broken, 1 << 30), &budget(), None).unwrap();
    let reason = detail(&doc, Some(entry(&doc, "Second")), "Not read").unwrap();
    assert!(reason.contains("checksum"), "{reason}");

    let count = with(&original, live, COUNT, &[3]);
    let list = open(
        &write(&dir, "count", &count, 1 << 30),
        &budget(),
        Some(VIEW),
    )
    .unwrap();
    let reason = detail(&list, Some(entry(&list, "Second")), "Not read").unwrap();
    assert!(reason.contains("disagree"), "{reason}");
    let images: Vec<_> = paths(&list)
        .into_iter()
        .filter(|p| p.ends_with(".img"))
        .collect();
    assert_eq!(images.len(), 1);
    assert!(images[0].starts_with("First/"), "{images:?}");
}

/// An extracted image holds more than it shows, so the review and the
/// report say it, once, and the files of a snapshot do not.
#[test]
fn an_extracted_snapshot_image_is_said_to_keep_hidden_data() {
    use crate::archive::{ExtractionLimits, ExtractionOptions, ExtractionSelection};
    let dir = Folder::new();
    let path = write(&dir, "Field Kit.img", &image(IMAGE), LENGTH);
    let list = open(&path, &budget(), Some(VIEW)).unwrap();
    let hidden = |notes: &[String]| notes.iter().filter(|n| n.contains("not erased")).count();
    assert_eq!(hidden(&list.warnings), 1);
    let files = inner(&list, list.entries[0].id, None);
    assert_eq!(hidden(&files.warnings), 0);
    let cancel = CancellationToken::new();
    let (options, limits) = (ExtractionOptions::default(), ExtractionLimits::default());
    for (doc, name, wanted) in [(&list, "images", 1), (&files, "files", 0)] {
        let target = dir.0.join(name);
        let preview = crate::archive::preview_extraction(
            doc,
            &ExtractionSelection::All,
            &target,
            &options,
            &limits,
            &cancel,
        )
        .unwrap();
        assert_eq!(hidden(&preview.warnings), wanted);
        let report = crate::archive::extract_archive(
            doc,
            &ExtractionSelection::All,
            &target,
            &limits,
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(hidden(&report.warnings), wanted);
    }
}
