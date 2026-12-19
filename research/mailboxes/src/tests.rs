//! The fixtures against generate.py's manifests, damage, and cancellation.

use crate::ndb::{Error, Layout, Ndb, Source, crc};
use crate::{list, store, tbb};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const STORES: [&str; 4] = [
    "ansi-permute.pst",
    "unicode-cyclic.pst",
    "unicode-none.ost",
    "4k-none.ost",
];

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name)
}

fn open(path: &Path) -> Ndb {
    Ndb::open(Source::open(path).unwrap()).unwrap()
}

/// The listing as "path, size, SHA-256" lines, and the warnings.
fn listing(ndb: &mut Ndb) -> Result<(Vec<String>, Vec<String>), Error> {
    let mut lines = Vec::new();
    let walk = list(ndb, &mut |_, path, size, hash| {
        lines.push(format!("{path}\t{size}\t{hash}"))
    })?;
    Ok((lines, walk.warnings))
}

fn expected(name: &str) -> Vec<String> {
    std::fs::read_to_string(fixture(name))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// A copy of a fixture that a test damages.
struct Damaged(PathBuf, Vec<u8>);

impl Damaged {
    fn new(name: &str, test: &str) -> Self {
        let path = std::env::temp_dir().join(format!("mailboxes-{}-{test}", std::process::id()));
        Self(path, std::fs::read(fixture(name)).unwrap())
    }

    fn open(&self) -> Ndb {
        std::fs::write(&self.0, &self.1).unwrap();
        open(&self.0)
    }
}

impl Drop for Damaged {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn every_layout_and_encoding_lists_the_known_content() {
    for name in STORES {
        let (lines, warnings) = listing(&mut open(&fixture(name))).unwrap();
        assert_eq!(lines, expected("outlook.tsv"), "{name}");
        assert_eq!(
            warnings.len(),
            1,
            "{name}: the linked file is the only warning"
        );
        assert_eq!(
            open(&fixture(name)).check().unwrap().1,
            Vec::<String>::new(),
            "{name}"
        );
    }
}

#[test]
fn the_password_flag_is_reported_and_does_not_block_reading() {
    for (name, flag) in [("unicode-cyclic.pst", true), ("ansi-permute.pst", false)] {
        let walk = store::walk(&mut open(&fixture(name)), &mut |_| Ok(())).unwrap();
        assert_eq!(walk.password, flag, "{name}");
    }
}

/// One damaged data block costs the entry that uses it and nothing else.
#[test]
fn a_damaged_attachment_block_is_one_warning() {
    for name in STORES {
        let mut file = Damaged::new(name, name);
        // data.bin is 20000 bytes: an XBLOCK of data blocks, one in the 4K layout.
        let mut ndb = file.open();
        let message = store::node(&mut ndb, 0x20_0044);
        let attachment = ndb.subnodes(message.sub).unwrap()[&0x8025];
        let data = ndb
            .subnodes(attachment.sub)
            .unwrap()
            .into_values()
            .next()
            .unwrap()
            .data;
        let first = ndb.data_blocks(data).unwrap()[0];
        let at = ndb.block(first).unwrap().at as usize;
        file.1[at + 100] ^= 1;
        let (lines, warnings) = listing(&mut file.open()).unwrap();
        let rest: Vec<_> = expected("outlook.tsv")
            .into_iter()
            .filter(|l| !l.contains("data.bin"))
            .collect();
        assert_eq!(lines, rest, "{name}");
        assert_eq!(
            warnings
                .iter()
                .filter(|w| w.contains("wrong checksum"))
                .count(),
            1,
            "{name}"
        );
        assert_eq!(file.open().check().unwrap().1.len(), 1, "{name}");
    }
}

/// Every B-tree page, made to point at itself with a valid checksum, ends
/// the read with an error instead of a loop.
#[test]
fn a_page_that_points_at_itself_is_refused() {
    let mut file = Damaged::new("unicode-none.ost", "cycle");
    let root = u64::from_le_bytes(file.1[224..232].try_into().unwrap()) as usize;
    let id: [u8; 8] = file.1[root + 504..root + 512].try_into().unwrap();
    assert!(
        file.1[root + 491] > 0,
        "the node B-tree has more than one level"
    );
    for entry in 0..usize::from(file.1[root + 488]) {
        file.1[root + entry * 24 + 8..][..8].copy_from_slice(&id);
        file.1[root + entry * 24 + 16..][..8].copy_from_slice(&(root as u64).to_le_bytes());
    }
    let check = crc(&file.1[root..root + 496]).to_le_bytes();
    file.1[root + 500..root + 504].copy_from_slice(&check);
    let mut ndb = file.open();
    let error = listing(&mut ndb).unwrap_err().to_string();
    assert!(error.contains("wrong level"), "{error}");
    assert!(ndb.source.reads < 10);
}

/// The same for a data tree: an XBLOCK that names itself as its data.
#[test]
fn a_block_chain_that_points_at_itself_is_one_warning() {
    let mut file = Damaged::new("unicode-none.ost", "chain");
    let mut ndb = file.open();
    let message = store::node(&mut ndb, 0x20_0044);
    let attachment = ndb.subnodes(message.sub).unwrap()[&0x8025];
    let data = ndb
        .subnodes(attachment.sub)
        .unwrap()
        .into_values()
        .next()
        .unwrap()
        .data;
    let at = ndb.block(data).unwrap().at as usize;
    let count = usize::from(file.1[at + 2]);
    for n in 0..count {
        file.1[at + 8 + 8 * n..][..8].copy_from_slice(&data.to_le_bytes());
    }
    let check = crc(&file.1[at..at + 8 + 8 * count]).to_le_bytes();
    // The trailer ends on the next multiple of 64 bytes.
    let trailer = at + (8 + 8 * count + 16).next_multiple_of(64) - 16;
    file.1[trailer + 4..trailer + 8].copy_from_slice(&check);
    let (lines, warnings) = listing(&mut file.open()).unwrap();
    assert_eq!(lines.len(), expected("outlook.tsv").len() - 1);
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("wrong level of its tree")),
        "{warnings:?}"
    );
}

/// A folder whose table names its own parent is listed once.
#[test]
fn a_folder_inside_itself_is_one_warning() {
    let mut file = Damaged::new("unicode-none.ost", "folder");
    let mut ndb = file.open();
    let top = store::node(&mut ndb, 0x122 & !0x1F | 0x0D);
    assert_ne!(top.data, 0);
    // The folder "Empty" is the child of "Q1/Q2" (nodes 0x80e2 and 0x80c2).
    let (parent, child) = (0x80C2_u32, 0x80E2_u32);
    let table = store::node(&mut ndb, parent & !0x1F | 0x0D);
    let block = ndb.block(table.data).unwrap();
    let (at, size) = (block.at as usize, block.size);
    let mut changed = 0;
    for n in at..at + size - 4 {
        if file.1[n..n + 4] == child.to_le_bytes() {
            file.1[n..n + 4].copy_from_slice(&parent.to_le_bytes());
            changed += 1;
        }
    }
    assert!(changed > 0, "the table has the child's row");
    let check = crc(&file.1[at..at + size]).to_le_bytes();
    let trailer = at + (size + 16).next_multiple_of(64) - 16;
    file.1[trailer + 4..trailer + 8].copy_from_slice(&check);
    let (lines, warnings) = listing(&mut file.open()).unwrap();
    assert_eq!(lines, expected("outlook.tsv"));
    assert!(
        warnings.iter().any(|w| w.contains("inside itself")),
        "{warnings:?}"
    );
}

/// Cut at every 512 bytes, a store gives an error or warnings, never a hang.
#[test]
fn a_truncated_store_ends_with_an_error() {
    for name in STORES {
        let mut file = Damaged::new(name, &format!("cut-{name}"));
        let whole = file.1.clone();
        for size in (0..whole.len()).step_by(512) {
            file.1 = whole[..size].to_vec();
            std::fs::write(&file.0, &file.1).unwrap();
            let result = Source::open(&file.0)
                .and_then(Ndb::open)
                .and_then(|mut ndb| listing(&mut ndb));
            if let Ok((lines, warnings)) = result {
                assert!(
                    warnings.len() > 1 || lines == expected("outlook.tsv"),
                    "{name} at {size}"
                );
            }
        }
    }
}

/// Single-byte damage anywhere never panics and never changes a listed file.
#[test]
fn damage_is_never_passed_on_as_content() {
    let good: Vec<_> = expected("outlook.tsv");
    for name in STORES {
        let mut file = Damaged::new(name, &format!("flip-{name}"));
        for at in (0..file.1.len()).step_by(97) {
            file.1[at] ^= 0x55;
            std::fs::write(&file.0, &file.1).unwrap();
            let result = Source::open(&file.0)
                .and_then(Ndb::open)
                .and_then(|mut ndb| listing(&mut ndb));
            if let Ok((lines, _)) = result {
                let hashes: Vec<_> = lines
                    .iter()
                    .filter_map(|l| l.split_once('\t'))
                    .map(|l| l.1)
                    .collect();
                assert!(
                    hashes.iter().all(|h| good.iter().any(|g| g.ends_with(h))),
                    "{name} at {at}"
                );
            }
            file.1[at] ^= 0x55;
        }
    }
}

#[test]
fn cancellation_stops_at_the_next_read() {
    for name in STORES {
        let mut ndb = open(&fixture(name));
        listing(&mut ndb).unwrap();
        for after in 1..ndb.source.reads {
            let mut source = Source::open(&fixture(name)).unwrap();
            source.cancel_after = Some(after);
            let Ok(mut ndb) = Ndb::open(source) else {
                continue;
            };
            assert!(
                matches!(listing(&mut ndb), Err(Error::Cancelled)),
                "{name} after {after}"
            );
            assert_eq!(ndb.source.reads, after);
        }
    }
}

#[test]
fn a_rebuilt_message_says_what_it_lost() {
    let mut out = Vec::new();
    let lost =
        store::rebuild(&mut open(&fixture("unicode-none.ost")), 0x20_00A4, &mut out).unwrap();
    assert!(
        lost.iter().any(|l| l.contains("transport headers")),
        "{lost:?}"
    );
    assert!(lost.iter().any(|l| l.contains("linked.doc")), "{lost:?}");
    assert!(
        String::from_utf8(out)
            .unwrap()
            .contains("Date: 17 Jan 2024")
    );
}

#[test]
fn a_message_base_lists_its_messages() {
    let mut source = Source::open(&fixture("messages.tbb")).unwrap();
    let (mails, warning) = tbb::list(&mut source).unwrap();
    assert_eq!((mails.len(), warning), (4, None));
    let flags: Vec<_> = mails.iter().map(|mail| mail.flags).collect();
    assert_eq!(flags, [0x02, 0x03, 0x812, 0]);
    let lines = expected("tbb.tsv");
    for (n, mail) in mails.iter().enumerate() {
        let data = source.read(mail.at, mail.size as usize).unwrap();
        let hash = crate::hex(&<sha2::Sha256 as sha2::Digest>::digest(&data));
        assert_eq!(format!("{:04}\t{}\t{hash}", n + 1, mail.size), lines[n]);
    }
}

#[test]
fn listing_a_message_base_stops_at_the_next_read() {
    let mut source = Source::open(&fixture("messages.tbb")).unwrap();
    tbb::list(&mut source).unwrap();
    for after in 1..source.reads {
        let mut source = Source::open(&fixture("messages.tbb")).unwrap();
        source.cancel_after = Some(after);
        assert!(matches!(tbb::list(&mut source), Err(Error::Cancelled)));
        assert_eq!(source.reads, after);
    }
}

/// The records before the damage are kept, and the damage is named.
#[test]
fn a_damaged_message_base_keeps_what_comes_before() {
    let mut file = Damaged::new("messages.tbb", "tbb");
    let whole = file.1.clone();
    let (mails, _) = tbb::list(&mut Source::open(&fixture("messages.tbb")).unwrap()).unwrap();
    let second = mails[1].header as usize;
    let third = mails[2].header as usize;
    let mut cases = BTreeMap::new();
    cases.insert("no message record", (second, 1));
    cases.insert("cut off", (third + 39, 2));
    for (warning, (at, kept)) in cases {
        file.1 = whole.clone();
        file.1[at] = 0x7F;
        std::fs::write(&file.0, &file.1).unwrap();
        let (mails, found) = tbb::list(&mut Source::open(&file.0).unwrap()).unwrap();
        assert_eq!(mails.len(), kept);
        assert!(found.unwrap().contains(warning));
    }
}

#[test]
fn the_fixtures_are_the_layouts_they_are_named_for() {
    let layouts: Vec<_> = STORES
        .iter()
        .map(|name| open(&fixture(name)).layout)
        .collect();
    assert_eq!(
        layouts,
        [
            Layout::Ansi,
            Layout::Unicode,
            Layout::Unicode,
            Layout::Unicode4k
        ]
    );
}
