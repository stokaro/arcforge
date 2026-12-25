//! Stores with damage. A part that is changed gets a new checksum, so that
//! the reader has to notice the change itself.

use std::ops::Range;
use std::sync::Arc;

use super::*;
use crate::archive::members::test_support::misses_the_rest;
use crate::archive::outlook::charset::{Page, Text};
use crate::archive::outlook::properties::Properties;
use crate::archive::outlook::store::{
    ATTACHMENTS, FOLDERS_OF, MESSAGES_OF, ROOT, STORE, attachments, open, table_of,
};

/// Look at a store without encoding, and change it.
pub(super) struct Patch {
    pub(super) bytes: Vec<u8>,
}

/// The top folder of the fixtures.
const TOP: u32 = 0x8022;

impl Patch {
    pub(super) fn new() -> Self {
        Self::of("items.pst")
    }

    pub(super) fn of(name: &str) -> Self {
        Self { bytes: bytes(name) }
    }

    fn look<T>(&self, look: impl FnOnce(&mut Database<'_>) -> T) -> T {
        let folder = Folder::new();
        let path = folder.write("store", &self.bytes);
        let file = std::fs::File::open(&path).unwrap();
        let source = Arc::new(HostFile::from_open(path, file, None, true).unwrap());
        let limits = ArchiveLimits::default();
        let mut reader =
            BudgetReader::over_source(source, None, &limits, &CancellationToken::new());
        look(&mut Database {
            header: &Header::parse(&self.bytes[..HEADER]).unwrap(),
            cache: &mut Cache::default(),
            reader: &mut reader,
        })
    }

    /// The ID of a folder in the top one.
    fn folder(&self, name: &str) -> u32 {
        self.look(|db| {
            let folders = table_of(db, TOP, FOLDERS_OF).unwrap().unwrap();
            folders.into_iter().find(|&id| {
                let folder = open(db, id).unwrap();
                let found = folder.text(db, tag::NAME, Page::Unknown);
                found.unwrap() == Some(Text::Known(name.into()))
            })
        })
        .unwrap()
    }

    /// The node of the table of the type `kind` of a folder.
    fn table(&self, folder: u32, kind: u32) -> Node {
        self.node(folder & !0x1f | kind)
    }

    /// The IDs of the messages in a folder.
    fn messages(&self, folder: &str) -> Vec<u32> {
        let folder = self.folder(folder);
        self.look(|db| table_of(db, folder, MESSAGES_OF).unwrap().unwrap())
    }

    /// The node of the first message in a folder.
    pub(super) fn message(&self, folder: &str) -> Node {
        self.message_at(folder, 0)
    }

    pub(super) fn message_at(&self, folder: &str, index: usize) -> Node {
        self.node(self.messages(folder)[index])
    }

    fn node(&self, id: u32) -> Node {
        self.look(|db| db.node(id).unwrap())
            .unwrap_or_else(|| panic!("{id:#x}"))
    }

    fn subnode(&self, tree: u64, id: u32) -> Node {
        self.look(|db| db.subnode(tree, id).unwrap()).unwrap()
    }

    /// The bytes of a block in the file.
    pub(super) fn block(&self, id: u64) -> Range<usize> {
        let (at, size) = self.look(|db| db.place_of(id).unwrap());
        at as usize..at as usize + size
    }

    /// Change a block and its checksum.
    fn change(&mut self, id: u64, change: impl FnOnce(&mut [u8])) -> &mut Self {
        let range = self.block(id);
        change(&mut self.bytes[range.clone()]);
        let sum = checksum(&self.bytes[range.clone()]);
        let end = (range.end + 16).next_multiple_of(64);
        self.bytes[end - 12..end - 8].copy_from_slice(&sum.to_le_bytes());
        self
    }

    /// Change the page at `at` and its checksum.
    fn change_page(&mut self, at: usize, change: impl FnOnce(&mut [u8])) {
        change(&mut self.bytes[at..at + 496]);
        let sum = checksum(&self.bytes[at..at + 496]);
        self.bytes[at + 500..at + 504].copy_from_slice(&sum.to_le_bytes());
    }

    fn change_header(&mut self, change: impl FnOnce(&mut [u8])) {
        change(&mut self.bytes[..HEADER]);
        let sum = checksum(&self.bytes[8..479]);
        self.bytes[4..8].copy_from_slice(&sum.to_le_bytes());
        let sum = checksum(&self.bytes[8..524]);
        self.bytes[524..528].copy_from_slice(&sum.to_le_bytes());
    }

    pub(super) fn open(&self) -> (Folder, ArchiveSnapshot) {
        opened(&self.bytes)
    }
}

fn put(bytes: &mut [u8], from: &[u8], to: &[u8]) {
    let at = bytes
        .windows(from.len())
        .position(|window| window == from)
        .unwrap();
    bytes[at..at + to.len()].copy_from_slice(to);
}

/// The reason of the damaged entry `name`.
fn damage(snapshot: &ArchiveSnapshot, name: &str) -> String {
    let id = entry(snapshot, name).id;
    let error = read(snapshot, id).unwrap_err();
    let ArchiveError::InvalidArchive(reason) = error else {
        panic!("{error:?}")
    };
    let report = test(snapshot);
    assert!(matches!(report.outcome, TestOutcome::Damaged), "{name}");
    let tested = report.entries.iter().find(|tested| tested.entry_id == id);
    assert!(matches!(
        tested.unwrap().verdict,
        EntryVerdict::Damaged { .. }
    ));
    reason
}

fn contacts_can_be_read(snapshot: &ArchiveSnapshot) {
    let contact = text(snapshot, "Contacts/0001 Reader Example/Properties.txt");
    assert!(contact.contains("reader@example.com"));
}

#[test]
fn a_header_that_is_damaged_or_of_another_kind_is_refused() {
    let whole = bytes("items.pst");
    for (at, reason) in [
        (20, "wrong checksum"),
        (300, "wrong checksum"),
        (515, "wrong checksum"),
    ] {
        let mut bytes = whole.clone();
        bytes[at] ^= 1;
        let error = refused(&bytes).to_string();
        assert!(error.contains(reason), "{at}: {error}");
    }
    assert!(refused(&whole[..500]).to_string().contains("cut short"));
    for (change, reason) in [
        ((10, 37_u8), "Windows Information Protection"),
        ((10, 99), "version 99"),
        ((513, 0x10), "Windows Information Protection"),
        ((513, 7), "unknown method 7"),
        ((8, b'A'), "no registered provider"),
    ] {
        let mut patch = Patch::new();
        patch.change_header(|header| header[change.0] = change.1);
        let error = refused(&patch.bytes);
        assert!(
            matches!(&error, ArchiveError::Unsupported(text) if text.contains(reason)),
            "{change:?}: {error:?}"
        );
    }
    let mut patch = Patch::new();
    patch.change_header(|header| header[8..10].copy_from_slice(b"AB"));
    assert!(refused(&patch.bytes).to_string().contains("address book"));
    // An offline copy of Outlook 97 to 2002, and one from a later version.
    for (version, reason) in [(15, "Outlook 97 to 2002"), (40, "version 40")] {
        let mut patch = Patch::new();
        patch.change_header(|header| header[8..12].copy_from_slice(&[b'S', b'O', version, 0]));
        let error = refused(&patch.bytes);
        assert!(
            matches!(&error, ArchiveError::Unsupported(text) if text.contains(reason)),
            "{error:?}"
        );
    }
}

/// A store with 4 KiB pages records two sizes of a block, and zlib data in it
/// can hold any number of bytes.
#[test]
fn a_packed_block_that_does_not_have_its_size_is_refused() {
    /// The place of the entry with a full packed block, which only one
    /// attachment has, and the page of that entry.
    fn full_block(bytes: &[u8]) -> (usize, usize) {
        for page in (0..bytes.len()).step_by(4096) {
            if bytes.len() < page + 4096 || bytes[page + 4072..][..2] != [0x80; 2] {
                continue;
            }
            let count = usize::from(u16_at(&bytes[page..], 4056).unwrap());
            for entry in (page..).step_by(24).take(count) {
                let stored = u16_at(&bytes[entry..], 16).unwrap();
                if u16_at(&bytes[entry..], 18).unwrap() == 65_512 && stored < 4096 {
                    return (page, entry);
                }
            }
        }
        panic!("no block is packed");
    }
    let whole = bytes("large-pages.ost");
    let (page, entry) = full_block(&whole);
    let with_size = |size: u16| {
        let mut bytes = whole.clone();
        bytes[entry + 18..entry + 20].copy_from_slice(&size.to_le_bytes());
        let sum = checksum(&bytes[page..page + 4072]);
        bytes[page + 4076..page + 4080].copy_from_slice(&sum.to_le_bytes());
        bytes
    };
    let at = u64::from_le_bytes(whole[entry + 8..entry + 16].try_into().unwrap()) as usize;
    let stored = usize::from(u16_at(&whole[entry..], 16).unwrap());
    let mut changed = whole.clone();
    changed[at] ^= 0xff;
    let end = (at + stored + 24).next_multiple_of(512);
    let sum = checksum(&changed[at..at + stored]);
    changed[end - 20..end - 16].copy_from_slice(&sum.to_le_bytes());
    for (bytes, reason) in [
        (with_size(65_511), "does not unpack to its size"),
        (with_size(20_000), "does not unpack to its size"),
        (with_size(65_513), "impossible size"),
        (changed, "the packed data"),
    ] {
        let (_folder, snapshot) = opened(&bytes);
        let found = damage(&snapshot, "Notes/0002 Many/long.bin");
        assert!(found.contains(reason), "{found}");
        assert_eq!(
            text(&snapshot, "Notes/0002 Many/Message.txt"),
            "Many properties.\r\n"
        );
    }
}

#[test]
fn a_store_whose_trees_are_damaged_is_refused() {
    for root in [216, 232] {
        let mut patch = Patch::new();
        let at = u64::from_le_bytes(patch.bytes[root + 8..root + 16].try_into().unwrap()) as usize;
        patch.bytes[at + 10] ^= 1;
        let error = refused(&patch.bytes);
        assert!(
            matches!(&error, ArchiveError::InvalidArchive(text) if text.contains("checksum")),
            "{error:?}"
        );
        // A page that says it is above others and names itself.
        let mut patch = Patch::new();
        let own = patch.bytes[root..root + 16].to_vec();
        patch.change_page(at, |page| {
            page[491] = 1;
            for entry in page[..488].as_chunks_mut::<24>().0 {
                entry[8..24].copy_from_slice(&own);
            }
        });
        let error = refused(&patch.bytes);
        assert!(
            matches!(&error, ArchiveError::InvalidArchive(text) if text.contains("wrong level")),
            "{error:?}"
        );
    }
}

#[test]
fn a_folder_inside_itself_is_listed_once() {
    let mut patch = Patch::new();
    let contacts = patch.folder("Contacts").to_le_bytes();
    let folders = patch.table(TOP, FOLDERS_OF);
    patch.change(folders.data, |table| {
        while let Some(at) = table.windows(4).position(|id| *id == contacts) {
            table[at..at + 4].copy_from_slice(&TOP.to_le_bytes());
        }
    });
    let (_folder, snapshot) = patch.open();
    let shown = names(&snapshot);
    assert!(
        shown.contains(&"Calendar/0001 Review/Message.txt".into()),
        "{shown:?}"
    );
    assert!(
        !shown.iter().any(|name| name.starts_with("Contacts")),
        "{shown:?}"
    );
}

#[test]
fn a_message_that_a_list_repeats_is_shown_and_counted_once() {
    let mut patch = Patch::of("rich.pst");
    let ids = patch.messages("Rich");
    let table = patch.table(patch.folder("Rich"), MESSAGES_OF);
    patch.change(table.data, |table| {
        let (first, second) = (ids[0].to_le_bytes(), ids[1].to_le_bytes());
        while let Some(at) = table.windows(4).position(|id| *id == second) {
            table[at..at + 4].copy_from_slice(&first);
        }
    });
    let (_folder, snapshot) = patch.open();
    let shown = names(&snapshot);
    assert!(shown.contains(&"Rich/0001 Only RTF/Message.rtf".into()));
    assert!(shown.contains(&"Rich/0002 Text inside/Message.rtf".into()));
    assert!(!shown.iter().any(|name| name.contains("HTML inside")));
    let folder = entry(&snapshot, "Rich").id;
    for entry in [None, Some(folder)] {
        assert_eq!(detail(&snapshot, entry, "Items").as_deref(), Some("5"));
    }
    let warning = &snapshot.warnings[0];
    assert!(warning.contains("repeats 1 of its items"), "{warning}");
}

#[test]
fn a_damaged_list_of_messages_leaves_the_other_folders() {
    let mut patch = Patch::new();
    let table = patch.table(patch.folder("Calendar"), MESSAGES_OF);
    let at = patch.block(table.data).start;
    patch.bytes[at + 20] ^= 1;
    let (_folder, snapshot) = patch.open();
    let reason = damage(&snapshot, "Calendar/Unreadable messages");
    assert!(reason.contains("wrong checksum"), "{reason}");
    contacts_can_be_read(&snapshot);
}

/// The folder counts a message, and its list is not in the index.
#[test]
fn a_missing_list_of_messages_is_named() {
    let mut patch = Patch::new();
    let table = u64::from(patch.folder("Calendar") & !0x1f | MESSAGES_OF);
    let (page, row) = (0..patch.bytes.len() / 512)
        .filter(|page| patch.bytes[page * 512 + 496..][..2] == [0x81, 0x81])
        .find_map(|page| {
            let rows = patch.bytes[page * 512..][..488].as_chunks::<32>().0;
            let row = rows
                .iter()
                .position(|row| row[..8] == table.to_le_bytes())?;
            Some((page * 512, row * 32))
        })
        .unwrap();
    patch.change_page(page, |page| page[row] += 1);
    let (_folder, snapshot) = patch.open();
    let reason = damage(&snapshot, "Calendar/Unreadable messages");
    assert!(reason.contains("the list is missing"), "{reason}");
    contacts_can_be_read(&snapshot);
}

#[test]
fn a_damaged_message_is_named_and_the_others_are_read() {
    let mut patch = Patch::new();
    let node = patch.message("Sent Items");
    let at = patch.block(node.data).start;
    patch.bytes[at + 40] ^= 1;
    let (_folder, snapshot) = patch.open();
    let reason = damage(&snapshot, "Sent Items/0001");
    assert!(reason.contains("wrong checksum"), "{reason}");
    contacts_can_be_read(&snapshot);
}

/// The header of packed RTF has the size of the stream, the size of the RTF,
/// the kind and the checksum.
#[test]
fn damaged_rtf_is_refused_with_the_reason_and_the_text_is_read() {
    const FOLDER: &str = "Rich/0002 HTML inside";
    for (at, change, reason, opens) in [
        (0, 1, "RTF compressed size mismatch", false),
        (8, 0x20, "unknown RTF compression type", false),
        (4, 1, "RTF data exceeds its declared size", true),
        (4, 8, "decoded RTF size mismatch", true),
        (12, 1, "RTF CRC mismatch", true),
        // The last byte is a part of the mark of the end.
        (607, 0x10, "RTF", true),
    ] {
        let mut patch = Patch::of("rich.pst");
        let node = patch.node(patch.messages("Rich")[1]);
        patch.change(node.data, |heap| {
            let kind = heap.windows(4).position(|kind| kind == b"LZFu").unwrap();
            heap[kind - 8 + at] ^= change;
        });
        let (_folder, snapshot) = patch.open();
        let found = damage(&snapshot, &format!("{FOLDER}/Message.rtf"));
        assert!(found.contains(reason), "{found}");
        // The page is read through the same checks.
        let page = format!("{FOLDER}/Message.html");
        assert_eq!(names(&snapshot).contains(&page), opens, "{reason}");
        if opens {
            let found = damage(&snapshot, &page);
            assert!(found.contains(reason), "{found}");
        }
        assert_eq!(
            text(&snapshot, &format!("{FOLDER}/Message.txt")),
            "Its text.\r\n"
        );
        assert_eq!(
            text(&snapshot, "Rich/0003 Text inside/Message.txt"),
            "Первая {ё}\r\na \\ b\r\n"
        );
    }
}

/// Some programs write the size of the whole stream as the size of the RTF.
#[test]
fn stored_rtf_with_the_size_of_its_stream_is_read() {
    for (size, reads) in [(89_u32, true), (101, true), (90, false), (100, false)] {
        let mut patch = Patch::of("rich.pst");
        let node = patch.node(patch.messages("Rich")[4]);
        patch.change(node.data, |heap| {
            let kind = heap.windows(4).position(|kind| kind == b"MELA").unwrap();
            heap[kind - 4..kind].copy_from_slice(&size.to_le_bytes());
        });
        let (_folder, snapshot) = patch.open();
        let name = "Rich/0005 Stored/Message.rtf";
        if reads {
            let rtf = entry(&snapshot, name);
            assert_eq!(rtf.container.size, Some(89));
            assert_eq!(read(&snapshot, rtf.id).unwrap().len(), 89);
        } else {
            let found = damage(&snapshot, name);
            assert!(found.contains("stored RTF size mismatch"), "{found}");
        }
    }
}

#[test]
fn a_damaged_list_of_attachments_leaves_the_text() {
    let mut patch = Patch::new();
    let node = patch.message("Sent Items");
    let files = patch.subnode(node.subnodes, ATTACHMENTS);
    patch.change(files.data, |table| table[2] = 0);
    let (_folder, snapshot) = patch.open();
    let reason = damage(&snapshot, "Sent Items/0001 Sent/Attachments");
    assert!(reason.contains("not a heap"), "{reason}");
    assert_eq!(
        text(&snapshot, "Sent Items/0001 Sent/Message.txt"),
        "With other files.\r\n"
    );
}

/// Records of a heap that lead back to one that was read already.
#[test]
fn a_tree_in_a_heap_that_contains_itself_is_refused() {
    let mut patch = Patch::new();
    let node = patch.message("Calendar");
    patch.change(node.data, |heap| {
        // The header of the tree is the first item, and the records are the
        // last: make the tree one level higher.
        let map = usize::from(u16_at(heap, 0).unwrap());
        let header = usize::from(u16_at(heap, map + 4).unwrap());
        assert_eq!(heap[header], 0xb5);
        heap[header + 3] = 1;
        let root: [u8; 4] = heap[header + 4..header + 8].try_into().unwrap();
        let item = usize::from(u16::from_le_bytes([root[0], root[1]]) >> 5);
        let start = usize::from(u16_at(heap, map + 2 + 2 * item).unwrap());
        let end = usize::from(u16_at(heap, map + 4 + 2 * item).unwrap());
        for record in heap[start..end].as_chunks_mut::<6>().0 {
            record[2..6].copy_from_slice(&root);
        }
    });
    let (_folder, snapshot) = patch.open();
    let reason = damage(&snapshot, "Calendar/0001");
    assert!(reason.contains("contains itself"), "{reason}");
    contacts_can_be_read(&snapshot);
}

/// The blocks of these heaps are sound, one by one.
#[test]
fn a_heap_that_repeats_its_bytes_is_refused_and_not_unfolded() {
    let snapshot = direct("hostile.pst");
    for (name, expected) in [
        ("Inbox/0001", "twice"),
        ("Inbox/0002", "a tree in a heap is longer than the heap"),
    ] {
        let reason = damage(&snapshot, name);
        assert!(reason.contains(expected), "{name}: {reason}");
    }
}

#[test]
fn many_properties_with_one_long_name_do_not_each_get_a_copy() {
    let snapshot = direct("hostile.pst");
    let list = text(&snapshot, "Inbox/0003 Names/Properties.txt");
    let named = |name: &str| list.matches(&format!("\n{name}: value ")).count();
    let long = "S".repeat(254);
    assert_eq!((named("Sound"), named(&long)), (1, 2));
    // The other ones are there too, under their numbers.
    assert_eq!(list.matches("\nProperty 0x80").count(), 9);
    assert!(list.contains("\nProperty 0x8001: value 1\r\n"), "{list}");
}

/// Let a property of a message name an item that its heap does not have.
pub(super) fn lose(patch: &mut Patch, node: Node, tag: u16, kind: u16) {
    patch.change(node.data, |heap| {
        let record = [tag.to_le_bytes(), kind.to_le_bytes()].concat();
        let at = heap.windows(4).rposition(|window| window == record);
        let at = at.unwrap_or_else(|| panic!("{tag:#x}")) + 4;
        heap[at..at + 4].copy_from_slice(&0xffe0_u32.to_le_bytes());
    });
}

#[test]
fn a_damaged_detail_of_a_message_is_named_on_its_entry() {
    const STRING: u16 = 0x1f;
    const TIME: u16 = 0x40;
    for (tag, kind, label) in [
        (tag::SUBJECT, STRING, "Subject"),
        (tag::SENDER_NAME, STRING, "Name of the sender"),
        (tag::SENDER_ADDRESS, STRING, "Address of the sender"),
        (tag::SENT, TIME, "Time sent"),
        (tag::RECEIVED, TIME, "Time received"),
        (tag::CLASS, STRING, "Item class"),
    ] {
        let mut patch = Patch::of("gaps.pst");
        let node = patch.message_at("Inbox", 7);
        lose(&mut patch, node, tag, kind);
        let (_folder, snapshot) = patch.open();
        let name = match tag {
            tag::SUBJECT => "Inbox/0008",
            _ => "Inbox/0008 Organizer",
        };
        let shown = &entry(&snapshot, name).warnings;
        let expected = format!("{label} is not shown, because the store is damaged: ");
        assert!(
            matches!(&shown[..], [one] if one.starts_with(&expected) && one.contains("no item")),
            "{shown:?}"
        );
        let message = format!("{name}/Message.txt");
        assert_eq!(text(&snapshot, &message), "Text.\r\n");
        // The files are whole, but one of them lacks a line.
        misses_the_rest(&snapshot, entry(&snapshot, &message).id);
    }
}

/// The store `unicode-permute.pst` has an attachment in three blocks.
#[test]
fn an_attachment_with_wrong_sizes_is_refused() {
    // The lists of blocks are not encoded, so they can be changed here too.
    let whole = Patch {
        bytes: bytes("unicode-permute.pst"),
    };
    let list = whole.look(|db| {
        (0..4000_u64)
            .map(|number| number * 4 + 2)
            .find(|&id| {
                db.place_of(id).is_ok_and(|_| {
                    db.shared(id).is_ok_and(|list| {
                        list[..2] == [1, 1] && list[4..8] == 20_000_u32.to_le_bytes()
                    })
                })
            })
            .unwrap()
    });
    let name = "Входящие/0002 RE_ Plan 1_2/data.bin";
    for (size, reason) in [(19_999_u32, "longer than"), (20_001, "shorter than")] {
        let mut patch = Patch {
            bytes: whole.bytes.clone(),
        };
        patch.change(list, |list| list[4..8].copy_from_slice(&size.to_le_bytes()));
        let (_folder, snapshot) = patch.open();
        let error = read(&snapshot, entry(&snapshot, name).id)
            .unwrap_err()
            .to_string();
        assert!(error.contains(reason), "{error}");
        read(
            &snapshot,
            entry(&snapshot, "Входящие/0002 RE_ Plan 1_2/image.png").id,
        )
        .unwrap();
    }
    // A list that names itself, and one with a block that is not there.
    for (child, reason) in [(list, "wrong level"), (0x7f_fff0, "not in the file")] {
        let mut patch = Patch {
            bytes: whole.bytes.clone(),
        };
        patch.change(list, |list| {
            list[16..24].copy_from_slice(&child.to_le_bytes())
        });
        let (_folder, snapshot) = patch.open();
        let error = read(&snapshot, entry(&snapshot, name).id)
            .unwrap_err()
            .to_string();
        assert!(error.contains(reason), "{error}");
    }
}

#[test]
fn a_message_attached_to_itself_ends() {
    let mut patch = Patch::new();
    let node = patch.message("Sent Items");
    // The drawing is an object. Make it a message with the node of the one
    // that it is attached to.
    let drawing = patch.look(|db| {
        let message = Properties::open(db, node).unwrap();
        attachments(db, &message).unwrap()[1]
    });
    let file = patch.subnode(node.subnodes, drawing);
    patch.change(file.data, |heap| {
        put(heap, &[0x05, 0x37, 3, 0, 6], &[0x05, 0x37, 3, 0, 5]);
    });
    patch.change(file.subnodes, |list| {
        list[16..24].copy_from_slice(&node.data.to_le_bytes());
        list[24..32].copy_from_slice(&node.subnodes.to_le_bytes());
    });
    let (_folder, snapshot) = patch.open();
    let reason = damage(&snapshot, "Sent Items/0001 Sent/drawing");
    assert!(reason.contains("attached to itself"), "{reason}");
}

#[test]
fn a_store_that_is_cut_short_is_refused_or_names_what_is_missing() {
    let whole = bytes("unicode-permute.pst");
    for part in 1..32 {
        let length = whole.len() * part / 32;
        // The trees are at the end, so nothing is left without it.
        assert!(matches!(
            refused(&whole[..length]),
            ArchiveError::InvalidArchive(_)
        ));
    }
}

#[test]
fn changed_bytes_never_hang_or_panic() {
    let whole = bytes("items.pst");
    let step = whole.len() / 400;
    change_bytes(&whole, (0..whole.len()).step_by(step));
    // The same with checksums that match, which the trees need more care for.
    let patch = Patch::new();
    let mut opened = 0;
    let named = 0x61;
    for id in [
        ROOT,
        patch.folder("Contacts"),
        STORE,
        named,
        ROOT & !0x1f | FOLDERS_OF,
    ] {
        let block = patch.node(id).data;
        let length = patch.block(block).len();
        for at in (0..length).step_by(3) {
            let mut patch = Patch::new();
            patch.change(block, |bytes| bytes[at] ^= 0x41);
            let folder = Folder::new();
            let path = folder.write("changed", &patch.bytes);
            if let Ok(snapshot) = open_with(&path, &ArchiveLimits::default()) {
                opened += 1;
                test(&snapshot);
            }
        }
    }
    assert!(opened > 100, "{opened}");
}

#[test]
fn a_limit_ends_the_copy_of_a_file() {
    let snapshot = direct("unicode-permute.pst");
    let data = entry(&snapshot, "Входящие/0002 RE_ Plan 1_2/data.bin");
    let limits = StreamLimits {
        max_entry_bytes: 10_000,
        ..StreamLimits::user_started()
    };
    let mut output = Vec::new();
    let error = copy(
        &snapshot,
        data.id,
        &limits,
        &CancellationToken::new(),
        &mut output,
    )
    .unwrap_err();
    assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
}
