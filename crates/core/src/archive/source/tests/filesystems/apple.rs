//! HFS+ and HFSX samples that macOS hdiutil made, with the files macOS
//! reported from the mounted volumes in tests/fixtures/disk/apple-filesystems.json.
use super::*;
use crate::archive::{EntryKind, apple_double};

const HFSPLUS: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/hfsplus.img.gz");
const HFSX: &[u8] = include_bytes!("../../../../../../../tests/fixtures/disk/hfsx.img.gz");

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

fn verify(doc: &ArchiveSnapshot, format: &str) {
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
            "Caf\u{65}\u{301}.txt",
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
    assert_eq!(read("Caf\u{65}\u{301}.txt"), b"Cafe\n");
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
    assert_eq!(large.container.codec.as_deref(), Some("lzvn"));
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
        verify(&doc, format);
        let details = doc.session.metadata_properties(None).format_details;
        assert!(
            details.iter().any(|d| d.value == "Field Kit"),
            "{details:?}"
        );
    }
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
