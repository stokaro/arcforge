//! HFS+, HFSX and APFS samples that macOS hdiutil made, with the files
//! macOS reported from the mounted volumes in
//! tests/fixtures/disk/apple-filesystems.json.
use super::*;
use crate::archive::{EntryKind, apple_double};

const HFSPLUS: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/hfsplus.img.gz");
const HFSX: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/hfsx.img.gz");
pub(super) const APFS: &[u8] =
    include_bytes!("../../../../../../../tests/fixtures/disk/apfs.img.gz");
/// The first 7 MiB of a 1.5 GiB container; the rest is zeros.
const VOLUMES: &[u8] =
    include_bytes!("../../../../../../../tests/fixtures/disk/apfs-volumes.img.gz");
/// The HFS+ sample inside an HFS wrapper, which 7-Zip reads as the bare
/// volume; see tests/fixtures/disk/hfs-standard.json.
const WRAPPED: &[u8] =
    include_bytes!("../../../../../../../tests/fixtures/disk/hfs-wrapper.img.gz");
const NFD: &str = "Caf\u{65}\u{301}.txt";
const NFC: &str = "Caf\u{e9}.txt";

fn be16(b: &[u8], at: usize) -> usize {
    u16::from_be_bytes([b[at], b[at + 1]]).into()
}
fn be32(b: &[u8], at: usize) -> usize {
    u32::from_be_bytes(b[at..at + 4].try_into().unwrap()) as usize
}

/// The text of Compressed/Large.txt and, from its first 60 words, Small.txt.
fn words(count: usize) -> Vec<u8> {
    let words: [&[u8]; 8] = [
        b"field", b"notes", b"river", b"stone", b"map", b"north", b"camp", b"light",
    ];
    let mut state: u64 = 5;
    let mut text = Vec::new();
    for i in 0..count {
        state = (state * 1103515245 + 12345) & 0x7fff_ffff;
        if i > 0 {
            text.push(b' ');
        }
        text.extend_from_slice(words[(state % 8) as usize]);
    }
    text
}

/// HFS+ stores names decomposed; APFS keeps them as written.
fn verify(doc: &ArchiveSnapshot, format: &str, cafe: &str) {
    assert_eq!(doc.capabilities().format.id, format);
    assert!(!doc.capabilities().format.write);
    let names: Vec<&str> = doc
        .entries
        .iter()
        .map(|e| e.name.display.as_str())
        .collect();
    assert_eq!(
        names,
        [
            cafe,
            "Compressed",
            "Docs",
            "._Docs",
            "Empty",
            "Link to Guide",
            "Notes.txt",
            "._Notes.txt",
            "Palette.bin",
            "Scattered.bin",
            "Compressed/Large.txt",
            "Compressed/Small.txt",
            "Compressed/Zeros.bin",
            "Docs/Guide link.txt",
            "Docs/Guide.txt",
        ],
        "the private folders and the journal stay hidden"
    );
    let read = |path| read_entry(doc, entry(doc, path)).unwrap();
    assert_eq!(read("Docs/Guide.txt"), b"Blue notes.\n");
    assert_eq!(read("Docs/Guide link.txt"), b"Blue notes.\n");
    assert_eq!(read("Notes.txt"), b"Resource notes.\n");
    assert_eq!(read(cafe), b"Cafe\n");
    assert_eq!(
        read("Palette.bin"),
        (0u8..=255).cycle().take(12544).collect::<Vec<_>>()
    );
    // More extents than its catalog record holds.
    assert_eq!(
        read("Scattered.bin"),
        (0..160 * 1024)
            .map(|i: u32| (i * 7) as u8)
            .collect::<Vec<_>>()
    );
    // LZVN chunks in the resource fork, as ditto --hfsCompression writes.
    assert_eq!(read("Compressed/Large.txt"), words(60000));
    assert_eq!(read("Compressed/Zeros.bin"), vec![0; 300000]);
    assert_eq!(read("Compressed/Small.txt"), words(60));
    let large = doc.entry(entry(doc, "Compressed/Large.txt")).unwrap();
    assert_eq!(large.container.codec.as_deref(), Some("lzfse"));
    let link = doc.entry(entry(doc, "Link to Guide")).unwrap();
    assert_eq!(link.kind, EntryKind::Symlink);
    assert_eq!(read("Link to Guide"), b"Docs/Guide.txt");
    assert!(doc.entry(entry(doc, "Empty")).unwrap().is_directory);

    let notes = read("._Notes.txt");
    let metadata = apple_double::parse(&notes).unwrap();
    assert_eq!(&metadata.finder_info.unwrap()[..8], b"TEXTttxt");
    assert_eq!(
        metadata.resource_fork,
        Some(&b"rsrc-payload-0123456789"[..])
    );
    assert_eq!(metadata.attributes.len(), 1);
    assert_eq!(metadata.attributes[0].name, "com.example.note");
    assert_eq!(metadata.attributes[0].value, b"hello");
    let docs = read("._Docs");
    let metadata = apple_double::parse(&docs).unwrap();
    assert_eq!(metadata.finder_info, None);
    assert_eq!(metadata.resource_fork, None);
    assert_eq!(metadata.attributes[0].name, "com.example.tag");
    assert_eq!(metadata.attributes[0].value, b"blue");
}

#[test]
fn hfs_plus_and_hfsx_list_links_forks_compression_and_overflow_extents() {
    for (sample, format) in [(HFSPLUS, "hfsplus"), (HFSX, "hfsx")] {
        let dir = Folder::new();
        let file = dir.write("Field Kit", &image(sample));
        let doc = open(&file, &budget(), None).unwrap();
        verify(&doc, format, NFD);
        let details = doc.session.metadata_properties(None).format_details;
        assert!(
            details.iter().any(|d| d.value == "Field Kit"),
            "{details:?}"
        );
    }
}

#[test]
fn an_hfs_plus_volume_in_an_hfs_wrapper_opens_as_the_volume() {
    let dir = Folder::new();
    let file = dir.write("Wrapped.img", &image(WRAPPED));
    assert!(
        detect_file(&file, &budget())
            .unwrap()
            .find("hfsplus")
            .is_ok()
    );
    let doc = open(&file, &budget(), None).unwrap();
    verify(&doc, "hfsplus", NFD);
    let details = doc.session.metadata_properties(None).format_details;
    assert!(details.iter().any(|d| d.label == "Wrapper"), "{details:?}");
    // A wrapper whose embedded extent misses the HFS+ volume header.
    let mut moved = image(WRAPPED);
    moved[1024 + 127] ^= 1;
    invalid(&moved, "hfs+ volume");
}

#[test]
fn a_changed_hfs_plus_image_is_not_read_as_the_listed_one() {
    let dir = Folder::new();
    let data = image(HFSPLUS);
    let file = dir.write("Field Kit", &data);
    let doc = open(&file, &budget(), None).unwrap();
    let notes = entry(&doc, "Notes.txt");
    let mut changed = data.clone();
    let at = changed
        .windows(16)
        .position(|w| w == b"Resource notes.\n")
        .unwrap();
    changed[at] = b'r';
    replace(&file, &changed);
    assert!(matches!(
        read_entry(&doc, notes),
        Err(ArchiveError::SourceChanged)
    ));
}

/// Where the catalog of a sample starts, its node size and first leaf.
fn catalog(b: &[u8]) -> (usize, usize, usize) {
    let block = be32(b, 1024 + 40);
    let start = be32(b, 1024 + 272 + 16) * block;
    (start, be16(b, start + 32), be32(b, start + 24))
}

#[test]
fn hfs_plus_refuses_damaged_trees_allocation_and_counts() {
    let original = image(HFSPLUS);
    let (cat, node, first) = catalog(&original);
    let leaf = cat + first * node;
    let block = be32(&original, 1024 + 40);
    let data_block = be32(&original, 1024 + 112 + 16) * block;
    let mut cases: Vec<(usize, u8, &str)> = vec![
        (cat + 32, 0x01, "b-tree size"),          // node size
        (cat + 8, 0x02, "header node"),           // header node kind
        (leaf + 8, 0x01, "leaf node"),            // leaf node kind
        (cat + 23, 0x01, "leaf records"),         // leaf record count
        (leaf + node - 4, 0xff, "record offset"), // second record offset
        (data_block, 0xff, "allocated"),          // allocation of the first blocks
    ];
    // A folder's valence: Docs holds two files.
    let docs: Vec<u8> = "Docs".encode_utf16().flat_map(u16::to_be_bytes).collect();
    let key = original[leaf..leaf + node]
        .windows(docs.len())
        .position(|w| w == docs)
        .unwrap();
    let record = leaf + key + docs.len();
    assert_eq!(
        be16(&original, record),
        1,
        "a folder record follows its key"
    );
    cases.push((record + 7, 0x01, "valence"));
    for (offset, change, reason) in cases {
        let mut b = original.clone();
        b[offset] ^= change;
        invalid(&b, reason);
    }
    // Docs takes ID 1, the root's parent, and holds one item: the root
    // folder would be inside it again.
    let mut cycle = original.clone();
    cycle[record + 4..record + 8].copy_from_slice(&1u32.to_be_bytes());
    cycle[record + 8..record + 12].copy_from_slice(&1u32.to_be_bytes());
    invalid(&cycle, "reserved id");
    // Notes.txt's data fork names the blocks of Palette.bin's.
    let mut shared = original.clone();
    let (palette, notes) = (
        plus_file(&original, "Palette.bin"),
        plus_file(&original, "Notes.txt"),
    );
    let fork = original[palette + 88..palette + 168].to_vec();
    shared[notes + 88..notes + 168].copy_from_slice(&fork);
    invalid(&shared, "share");
}

/// The record of root-level file `name` in an HFS+ sample: the key that
/// names it in the root folder, and not the thread that repeats the name,
/// is followed by a file record.
fn plus_file(b: &[u8], name: &str) -> usize {
    let units: Vec<u8> = name.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let mut key = 2u32.to_be_bytes().to_vec();
    key.extend_from_slice(&((units.len() / 2) as u16).to_be_bytes());
    key.extend_from_slice(&units);
    (0..b.len() - key.len())
        .filter(|&at| b[at..at + key.len()] == key[..])
        .map(|at| at + key.len())
        .find(|&record| be16(b, record) == 2)
        .unwrap()
}

#[test]
fn hfs_plus_needs_a_clean_volume_and_an_empty_journal() {
    let unsupported = |data: &[u8], reason: &str| {
        let f = Folder::new();
        let path = f.write("volume", data);
        match open(&path, &budget(), None) {
            Err(ArchiveError::Unsupported(message)) => {
                assert!(message.contains(reason), "{message}: wanted {reason}")
            }
            other => panic!(
                "expected {reason}, got {:?}",
                other.map(|d| d.entries.len())
            ),
        }
    };
    let mut dirty = image(HFSPLUS);
    dirty[1024 + 6] &= !1; // kHFSVolumeUnmountedBit
    unsupported(&dirty, "not unmounted cleanly");

    let mut pending = image(HFSX);
    let block = be32(&pending, 1024 + 40);
    let info = be32(&pending, 1024 + 12) * block;
    let journal = u64::from_be_bytes(pending[info + 36..info + 44].try_into().unwrap()) as usize;
    // The journal header is little-endian when a Mac wrote it.
    let end = journal + 16;
    pending[end] ^= 1;
    unsupported(&pending, "journal transactions");
}

pub(super) fn le32(b: &[u8], at: usize) -> usize {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize
}

/// Store an APFS object's Fletcher-64 checksum after a change.
pub(super) fn seal(object: &mut [u8]) {
    const M: u64 = 0xffff_ffff;
    let (mut a, mut b) = (0u64, 0u64);
    for word in object[8..].as_chunks::<4>().0 {
        a = (a + u64::from(u32::from_le_bytes(*word))) % M;
        b = (b + a) % M;
    }
    let low = M - (a + b) % M;
    let high = M - (a + low) % M;
    object[..8].copy_from_slice(&((high << 32) | low).to_le_bytes());
}

/// The offsets of the 4 KiB objects of `kind` and `subtype`.
pub(super) fn objects(b: &[u8], kind: usize, subtype: usize) -> Vec<usize> {
    (0..b.len() / 4096)
        .map(|i| i * 4096)
        .filter(|&at| {
            le32(b, at + 24) & 0xffff == kind
                && le32(b, at + 28) == subtype
                && b[at..at + 8] != [0; 8]
        })
        .collect()
}

#[test]
fn apfs_lists_links_forks_compression_and_names_as_written() {
    let dir = Folder::new();
    let file = dir.write("Field Kit", &image(APFS));
    let doc = open(&file, &budget(), None).unwrap();
    verify(&doc, "apfs", NFC);
    let details = doc.session.metadata_properties(None).format_details;
    for value in ["APFS", "Field Kit", "Case-insensitive"] {
        assert!(
            details.iter().any(|d| d.value == value),
            "{value}: {details:?}"
        );
    }
    let notes = entry(&doc, "Notes.txt");
    let mut changed = image(APFS);
    let at = changed
        .windows(16)
        .position(|w| w == b"Resource notes.\n")
        .unwrap();
    changed[at] = b'r';
    replace(&file, &changed);
    assert!(matches!(
        read_entry(&doc, notes),
        Err(ArchiveError::SourceChanged)
    ));
}

#[test]
fn an_apfs_container_shows_each_volume_and_names_the_encrypted_one() {
    let dir = Folder::new();
    let file = dir.write("Volumes", &image(VOLUMES));
    std::fs::OpenOptions::new()
        .write(true)
        .open(&file)
        .unwrap()
        .set_len(1536 << 20)
        .unwrap();
    let doc = open(&file, &budget(), None).unwrap();
    let names: Vec<&str> = doc
        .entries
        .iter()
        .map(|e| e.name.display.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "First",
            "First/One.txt",
            "Second",
            "Second/One.txt",
            "Secret"
        ]
    );
    let read = |path| read_entry(&doc, entry(&doc, path)).unwrap();
    assert_eq!(read("First/One.txt"), b"First volume.\n");
    assert_eq!(read("Second/One.txt"), b"Second volume.\n");
    let secret = doc.entry(entry(&doc, "Secret")).unwrap();
    assert_eq!(secret.kind, EntryKind::Special);
    let details = doc.session.metadata_properties(Some(entry(&doc, "Secret")));
    assert!(
        details
            .format_details
            .iter()
            .any(|d| d.value.contains("encrypted")),
        "{details:?}"
    );
}

/// A copy of `original` with `change` made to every object of `kind` and
/// `subtype`, old copies too, resealed when `reseal` is set.
pub(super) fn changed(
    original: &[u8],
    kind: usize,
    subtype: usize,
    reseal: bool,
    change: impl Fn(&mut [u8]),
) -> Vec<u8> {
    let mut b = original.to_vec();
    for at in objects(original, kind, subtype) {
        change(&mut b[at..at + 4096]);
        if reseal {
            seal(&mut b[at..at + 4096]);
        }
    }
    b
}

#[test]
fn apfs_refuses_damaged_objects_and_trees() {
    let original = image(APFS);
    let tree = 0x0e;
    invalid(
        &changed(&original, 2, tree, false, |o| o[100] ^= 1),
        "checksum",
    );
    // The root keeps the record and node counts of the whole tree.
    invalid(
        &changed(&original, 2, tree, true, |o| o[4096 - 40 + 24] ^= 1),
        "counts",
    );
    // A root node claims to be one level higher than it is.
    invalid(&changed(&original, 2, tree, true, |o| o[34] ^= 1), "level");
    // The object maps' node size must be the block size.
    invalid(
        &changed(&original, 2, 0x0b, true, |o| o[4096 - 40 + 5] ^= 1),
        "node size",
    );
    // A directory entry's key too short for its name length, and an inode
    // with one byte of extended fields.
    invalid(&first_record(&original, DIR_REC, 2, 8), "directory entry");
    invalid(&first_record(&original, INODE, 6, 93), "extended fields");
}

const INODE: u64 = 3;
const DIR_REC: u64 = 9;

/// A copy of `original` whose file-system leaf nodes give the first record
/// of `kind` another key length (`field` 2) or value length (`field` 6) in
/// their table of contents.
fn first_record(original: &[u8], kind: u64, field: usize, length: u16) -> Vec<u8> {
    let mut b = original.to_vec();
    let mut patched = 0;
    // Root nodes and the nodes below them.
    for at in [2, 3]
        .into_iter()
        .flat_map(|object| objects(original, object, 0x0e))
    {
        let o = &mut b[at..at + 4096];
        let flags = be16le(o, 32);
        // Only leaves of entries of any size hold file-system records.
        if flags & 2 == 0 || flags & 4 != 0 {
            continue;
        }
        let toc = 56 + be16le(o, 40);
        let keys = toc + be16le(o, 42);
        for n in 0..le32(o, 36) {
            let entry = toc + 8 * n;
            let key = keys + be16le(o, entry);
            if u64::from_le_bytes(o[key..key + 8].try_into().unwrap()) >> 60 == kind {
                o[entry + field..entry + field + 2].copy_from_slice(&length.to_le_bytes());
                seal(o);
                patched += 1;
                break;
            }
        }
    }
    assert!(patched > 0, "no record of kind {kind}");
    b
}

fn be16le(b: &[u8], at: usize) -> usize {
    u16::from_le_bytes([b[at], b[at + 1]]).into()
}

#[test]
fn apfs_refuses_encryption_and_fusion_rather_than_listing_part() {
    let unsupported = |data: &[u8], reason: &str| {
        let f = Folder::new();
        let path = f.write("volume", data);
        match open(&path, &budget(), None) {
            Err(ArchiveError::Unsupported(message)) => {
                assert!(message.contains(reason), "{message}: wanted {reason}")
            }
            other => panic!(
                "expected {reason}, got {:?}",
                other.map(|d| d.entries.len())
            ),
        }
    };
    let original = image(APFS);
    // Without the unencrypted flag a single volume is refused whole.
    unsupported(
        &changed(&original, 0x0d, 0, true, |o| o[264] &= !1),
        "encrypted",
    );
    // NX_INCOMPAT_FUSION in every container superblock.
    unsupported(&changed(&original, 1, 0, true, |o| o[65] |= 1), "Fusion");
}

fn assert_unread_item(bytes: &[u8], name: &str, reason: &str) {
    use crate::archive::registry::EntryAccess;
    use crate::archive::{ExtractionLimits, ExtractionSelection, extract_archive};
    let dir = Folder::new();
    let file = dir.write("Field Kit", bytes);
    let doc = open(&file, &budget(), None).unwrap();
    let id = entry(&doc, name);
    let row = doc.entry(id).unwrap();
    assert!(row.warnings.iter().any(|w| w.contains(reason)), "{row:?}");
    assert!(
        doc.session
            .metadata_properties(Some(id))
            .format_details
            .iter()
            .any(|d| d.value.contains(reason))
    );
    for access in [EntryAccess::Preview, EntryAccess::Extract] {
        assert!(
            matches!(doc.check_entry(access,id), Err(ArchiveError::Unsupported(r)) if r.contains(reason))
        );
    }
    assert!(
        matches!(read_entry(&doc, id), Err(ArchiveError::Unsupported(r)) if r.contains(reason))
    );
    let guide = entry(&doc, "Docs/Guide.txt");
    assert_eq!(read_entry(&doc, guide).unwrap(), b"Blue notes.\n");
    use crate::archive::folder_index::{FolderIndex, FolderPlatform, ItemId};
    for platform in [
        FolderPlatform::Linux,
        FolderPlatform::Windows,
        FolderPlatform::MacOs,
    ] {
        let index = FolderIndex::build(
            &doc,
            platform,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        let docs = index.lookup(ItemId::ROOT, "Docs").unwrap();
        let good = index.lookup(docs, "Guide.txt").unwrap();
        assert_eq!(index.item(good).unwrap().data_entry, Some(guide));
        let unavailable = index.item(index.for_entry(id).unwrap()).unwrap();
        assert_eq!(unavailable.source, Some(id));
        assert_eq!(unavailable.data_entry, None);
    }
    let out = dir.0.join("saved");
    let report = extract_archive(
        &doc,
        &ExtractionSelection::ExactEntries(vec![id, guide]),
        &out,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].entry_id, Some(id));
    assert_eq!(
        report.skipped[0].reason,
        crate::archive::SkipReason::NotRead
    );
    if name.starts_with("._") {
        assert_eq!(row.container.size, None);
        assert_eq!(
            read_entry(&doc, entry(&doc, "Notes.txt")).unwrap(),
            b"Resource notes.\n"
        );
    } else {
        assert_eq!(row.container.size, Some(300000));
    }
    assert!(!out.join(name).exists());
    assert_eq!(
        fs::read(out.join("Docs/Guide.txt")).unwrap(),
        b"Blue notes.\n"
    );
    assert_eq!(fs::read(file).unwrap(), bytes);
}

#[test]
fn unknown_apple_compression_leaves_the_other_files_readable() {
    for (sample, apfs) in [(HFSPLUS, false), (HFSX, false), (APFS, true)] {
        let mut bytes = image(sample);
        // HFSX also has a stale copy in the journal. Change the live attributes tree.
        let start = if apfs {
            0
        } else {
            be32(&bytes, 1024 + 352 + 16) * be32(&bytes, 1024 + 40)
        };
        let at = start
            + bytes[start..]
                .windows(16)
                .position(|v| v.starts_with(b"fpmc") && v[8..] == 300000_u64.to_le_bytes())
                .unwrap();
        bytes[at + 4..at + 8].copy_from_slice(&99_u32.to_le_bytes());
        if apfs {
            let block = at / 4096 * 4096;
            seal(&mut bytes[block..block + 4096]);
        }
        assert_unread_item(&bytes, "Compressed/Zeros.bin", "type 99");
    }
}

#[test]
fn an_empty_apple_attribute_name_only_blocks_its_appledouble_entry() {
    let mut bytes = image(HFSPLUS);
    let key: Vec<u8> = "com.example.note"
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect();
    let start = bytes.windows(key.len()).position(|v| v == key).unwrap();
    assert_eq!(be16(&bytes, start - 2), 16);
    bytes[start - 2..start].fill(0);
    assert_unread_item(&bytes, "._Notes.txt", "attribute name");
}

#[test]
fn appledouble_size_and_name_limits_apply_before_reading_any_fork_bytes() {
    let layout = |name: &str, value: u64, resource| {
        apple_double::layout([0; 32], &[(name, value)], resource)
    };
    let name = "n".repeat(127);
    let header = layout(&name, 0, 0).unwrap();
    let space = u64::from(u32::MAX) - header.len() as u64;
    assert_eq!(layout(&name, 1, space - 1).unwrap().len(), header.len());
    for (attr, fork) in [
        (0, space + 1),
        (space + 1, 0),
        (1, space),
        (u64::MAX, 0),
        (0, u64::MAX),
    ] {
        assert!(layout(&name, attr, fork).unwrap_err().contains("4 GiB"));
    }
    assert!(
        layout(&"a".repeat(128), 0, 0)
            .unwrap_err()
            .contains("attribute name")
    );
    assert!(
        layout(&"é".repeat(64), 0, 0)
            .unwrap_err()
            .contains("attribute name")
    );
}

#[test]
fn broken_decmpfs_headers_remain_structural_errors() {
    let mut bytes = image(HFSPLUS);
    let at = bytes.windows(4).position(|w| w == b"fpmc").unwrap();
    bytes[at] ^= 1;
    invalid(&bytes, "decmpfs header");
}
