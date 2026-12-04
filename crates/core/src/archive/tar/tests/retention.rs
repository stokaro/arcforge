//! A rename keeps everything else a member records: extended attributes
//! and ACLs, sparse maps in every GNU form, and access and change times;
//! and a save keeps devices and FIFOs, which are not renamed themselves.
//! Each file is renamed in turn, and every member of the saved archive
//! must show the same details, hold the same data, and carry the same
//! header bytes and PAX records but for the new name.

use std::collections::BTreeSet;
use std::fs;
use std::sync::Arc;

use super::super::super::{
    ArchiveEdits, ArchiveSnapshot, CancellationToken, ExtractionLimits, ExtractionSelection,
    FormatDetail, NO_STAGED_FILES, Renames, SaveTarget, StreamLimits, Utf8Conversions,
    entry_properties, extract_archive, save_archive,
};
use super::super::header::BLOCK_BYTES;
use super::super::pax::PaxRecord;
use super::fixtures::{Folder, Header, Magic, Raw, open};

static NO_CONVERSIONS: Utf8Conversions = Utf8Conversions::new();

/// 8 KiB of data at 1024..1536 and 4096..4608: a sparse member's file.
fn expanded() -> Vec<u8> {
    let mut expected = vec![0_u8; 8192];
    expected[1024..1536].fill(b'a');
    expected[4096..4608].fill(b'b');
    expected
}

fn stored() -> Vec<u8> {
    [vec![b'a'; 512], vec![b'b'; 512]].concat()
}

/// A PAX archive: a file with extended attributes, ACLs, access and change
/// times and a record nobody interprets; one sparse file in each PAX form;
/// a character device, a block device and a FIFO with times of their own.
fn pax_archive() -> Vec<u8> {
    let mut raw = Raw::default();
    raw.pax(
        b'x',
        &[
            PaxRecord::new("SCHILY.xattr.user.tag", "blue"),
            PaxRecord::new("SCHILY.xattr.user.bytes", b"\x00\x01\xfe\xff".to_vec()),
            PaxRecord::new("LIBARCHIVE.xattr.user.other", "b3RoZXI"),
            PaxRecord::new(
                "SCHILY.acl.access",
                "user::rw-,user:1001:r--,group::r--,mask::r--,other::---",
            ),
            PaxRecord::new("SCHILY.acl.default", "user::rwx,group::r-x,other::---"),
            PaxRecord::new("atime", "1700000001.25"),
            PaxRecord::new("ctime", "1700000002.5"),
            PaxRecord::new("VENDOR.private", "kept as is"),
        ],
    )
    .file(Magic::Ustar, "attrs.txt", b"attributes\n");
    raw.pax(
        b'x',
        &[
            PaxRecord::new("GNU.sparse.size", "8192"),
            PaxRecord::new("GNU.sparse.numblocks", "2"),
            PaxRecord::new("GNU.sparse.offset", "1024"),
            PaxRecord::new("GNU.sparse.numbytes", "512"),
            PaxRecord::new("GNU.sparse.offset", "4096"),
            PaxRecord::new("GNU.sparse.numbytes", "512"),
        ],
    )
    .file(Magic::Ustar, "pax00.bin", &stored());
    raw.pax(
        b'x',
        &[
            PaxRecord::new("GNU.sparse.size", "8192"),
            PaxRecord::new("GNU.sparse.map", "1024,512,4096,512"),
            PaxRecord::new("GNU.sparse.name", "pax01.bin"),
        ],
    )
    .file(Magic::Ustar, "GNUSparseFile.1/pax01.bin", &stored());
    let mut data = b"2\n1024\n512\n4096\n512\n".to_vec();
    data.resize(512, 0);
    data.extend(stored());
    raw.pax(
        b'x',
        &[
            PaxRecord::new("GNU.sparse.major", "1"),
            PaxRecord::new("GNU.sparse.minor", "0"),
            PaxRecord::new("GNU.sparse.name", "pax10.bin"),
            PaxRecord::new("GNU.sparse.realsize", "8192"),
        ],
    )
    .file(Magic::Ustar, "GNUSparseFile.1/pax10.bin", &data);
    for (name, typeflag, device) in [
        ("null", b'3', Some((1, 3))),
        ("disk", b'4', Some((8, 0))),
        ("pipe", b'6', None),
    ] {
        raw.pax(
            b'x',
            &[
                PaxRecord::new("atime", "1700000003.75"),
                PaxRecord::new("ctime", "1700000004"),
            ],
        );
        let mut header = Header::new(Magic::Ustar, name.as_bytes(), typeflag, 0);
        if let Some((major, minor)) = device {
            header = header.octal(329, 8, major).octal(337, 8, minor);
        }
        raw.header(&header);
    }
    raw.end()
}

/// A GNU archive: an old GNU sparse member and devices, with the access
/// and change times old GNU headers record at bytes 345 and 357.
fn gnu_archive() -> Vec<u8> {
    let times = |header: Header| {
        header
            .octal(345, 12, 1_700_000_005)
            .octal(357, 12, 1_700_000_006)
    };
    let mut sparse = times(Header::new(Magic::Gnu, b"sparse.bin", b'S', 1024));
    sparse = sparse
        .octal(386, 12, 1024)
        .octal(398, 12, 512)
        .octal(410, 12, 4096)
        .octal(422, 12, 512)
        .octal(483, 12, 8192);
    let mut raw = Raw::default();
    raw.header(&sparse).data(&stored());
    raw.header(&times(
        Header::new(Magic::Gnu, b"tty", b'3', 0)
            .octal(329, 8, 5)
            .octal(337, 8, 0),
    ));
    raw.header(&times(Header::new(Magic::Gnu, b"fifo", b'6', 0)));
    raw.end()
}

/// The details Info shows, but the header offset, which moves when an
/// earlier name changes length.
fn details(snapshot: &ArchiveSnapshot, name: &str) -> Vec<FormatDetail> {
    let entry = snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == name)
        .unwrap_or_else(|| panic!("no {name}"));
    let mut details = entry_properties(snapshot, entry).format_details;
    details.retain(|detail| detail.label != "Header offset");
    details
}

/// Each member's header records: the header block with its name fields
/// and checksum blanked, and the PAX records but name records. The name is
/// what a rename changes; everything here must stay.
/// One member's header block, PAX records and data.
type Records = (Vec<u8>, Vec<(String, Vec<u8>)>, Vec<u8>);

fn records(bytes: &[u8]) -> Vec<Records> {
    let mut members = Vec::new();
    let mut pending = Vec::new();
    let mut at = 0;
    while at + BLOCK_BYTES <= bytes.len() && bytes[at..at + BLOCK_BYTES].iter().any(|&b| b != 0) {
        let mut block = bytes[at..at + BLOCK_BYTES].to_vec();
        let size = std::str::from_utf8(&block[124..136])
            .unwrap()
            .trim_matches(|c: char| c == '\0' || c == ' ');
        let size = usize::from_str_radix(size, 8).unwrap();
        let data = bytes[at + BLOCK_BYTES..at + BLOCK_BYTES + size].to_vec();
        at += BLOCK_BYTES + size.div_ceil(BLOCK_BYTES) * BLOCK_BYTES;
        let typeflag = block[156];
        if typeflag == b'x' {
            pending.extend(pax_records(&data));
            continue;
        }
        block[..100].fill(0);
        block[148..156].fill(0);
        if &block[257..263] == b"ustar\0" {
            // The USTAR prefix; in old GNU headers these bytes hold times
            // and the sparse map, which stay.
            block[345..500].fill(0);
        }
        pending.retain(|(key, _)| key != "path" && key != "GNU.sparse.name");
        members.push((block, std::mem::take(&mut pending), data));
    }
    members
}

fn pax_records(mut data: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    while let Some(space) = data.iter().position(|&b| b == b' ') {
        let length: usize = std::str::from_utf8(&data[..space])
            .unwrap()
            .parse()
            .unwrap();
        let record = &data[space + 1..length - 1];
        let equals = record.iter().position(|&b| b == b'=').unwrap();
        found.push((
            String::from_utf8(record[..equals].to_vec()).unwrap(),
            record[equals + 1..].to_vec(),
        ));
        data = &data[length..];
    }
    found
}

/// The data each file of `snapshot` extracts to, by name.
fn extracted(folder: &Folder, snapshot: &ArchiveSnapshot, label: &str) -> Vec<(String, Vec<u8>)> {
    let output = folder.path(label);
    extract_archive(
        snapshot,
        &ExtractionSelection::All,
        &output,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    super::fixtures::tree(&output)
}

/// Rename each of `members` in its own save, and check that the saved
/// archive differs from the source in that one name only: every member,
/// devices and FIFOs too, is compared after each save.
fn renames_keep_everything(name: &str, bytes: &[u8], members: &[&str]) {
    let folder = Folder::new();
    let path = folder.write(name, bytes);
    let source = open(&path).unwrap();
    let source_records = records(bytes);
    let source_files = extracted(&folder, &source, "source-out");
    for (index, member) in members.iter().enumerate() {
        let id = source
            .entries
            .iter()
            .find(|entry| entry.name.display == *member)
            .unwrap_or_else(|| panic!("{name}: no {member}"))
            .id;
        let new_name = format!("renamed-{member}");
        let renamed = Renames::from([(id, Arc::<str>::from(new_name.as_str()))]);
        let target = folder.path(&format!("saved-{index}-{name}"));
        let saved = save_archive(
            &source,
            ArchiveEdits {
                removed: &BTreeSet::new(),
                renamed: &renamed,
                utf8: &NO_CONVERSIONS,
                archive_comment: None,
                new_folders: &super::super::super::editing::NO_NEW_FOLDERS,
                files: &NO_STAGED_FILES,
            },
            SaveTarget::NewFile(&target),
            &StreamLimits::user_started(),
            &CancellationToken::new(),
        )
        .unwrap_or_else(|error| panic!("{name}: renaming {member}: {error}"));
        let saved = saved.snapshot;
        for entry in &source.entries {
            let old = entry.name.display.as_str();
            let new = if old == *member {
                new_name.as_str()
            } else {
                old
            };
            assert_eq!(
                details(&saved, new),
                details(&source, old),
                "{name}: {old} after renaming {member}"
            );
        }
        assert_eq!(
            records(&fs::read(&target).unwrap()),
            source_records,
            "{name}: the header bytes and PAX records after renaming {member}"
        );
        let mut expected = source_files.clone();
        for file in &mut expected {
            if file.0 == *member {
                file.0.clone_from(&new_name);
            }
        }
        expected.sort();
        assert_eq!(
            extracted(&folder, &saved, &format!("out-{index}")),
            expected,
            "{name}: the data after renaming {member}"
        );
    }
}

#[test]
fn a_rename_keeps_xattrs_acls_sparse_maps_devices_and_times() {
    let pax = pax_archive();
    let source = open(&Folder::new().write("check.tar", &pax)).unwrap();
    let attrs = details(&source, "attrs.txt");
    for (label, value) in [
        (
            "Extended attributes",
            "user.tag (4 bytes), user.bytes (4 bytes), user.other (7 bytes)",
        ),
        ("Accessed", "2023-11-14 22:13:21.25 UTC"),
        ("Changed", "2023-11-14 22:13:22.5 UTC"),
        ("Other PAX records", "VENDOR.private"),
    ] {
        assert!(
            attrs
                .iter()
                .any(|detail| detail.label == label && detail.value == value),
            "{label}: {attrs:?}"
        );
    }
    assert!(
        attrs.iter().any(|detail| detail.label == "ACLs"),
        "{attrs:?}"
    );
    let null = details(&source, "null");
    for (label, value) in [
        ("Member type", "Character device (not created)"),
        ("Device", "1, 3"),
        ("Accessed", "2023-11-14 22:13:23.75 UTC"),
    ] {
        assert!(
            null.iter()
                .any(|detail| detail.label == label && detail.value == value),
            "{label}: {null:?}"
        );
    }
    for (member, form) in [
        ("pax00.bin", "PAX 0.0"),
        ("pax01.bin", "PAX 0.1"),
        ("pax10.bin", "PAX 1.0"),
    ] {
        let sparse = details(&source, member);
        assert!(
            sparse
                .iter()
                .any(|detail| detail.label == "Sparse" && detail.value.contains(form)),
            "{member}: {sparse:?}"
        );
    }
    renames_keep_everything(
        "pax.tar",
        &pax,
        &["attrs.txt", "pax00.bin", "pax01.bin", "pax10.bin"],
    );

    let gnu = gnu_archive();
    let source = open(&Folder::new().write("check.tar", &gnu)).unwrap();
    let sparse = details(&source, "sparse.bin");
    for label in ["Accessed", "Changed", "Sparse"] {
        assert!(
            sparse.iter().any(|detail| detail.label == label),
            "{label}: {sparse:?}"
        );
    }
    for (device, kind) in [
        ("tty", "Character device (not created)"),
        ("fifo", "FIFO (not created)"),
    ] {
        let details = details(&source, device);
        assert!(
            details
                .iter()
                .any(|detail| detail.label == "Member type" && detail.value == kind),
            "{device}: {details:?}"
        );
    }
    renames_keep_everything("gnu.tar", &gnu, &["sparse.bin"]);

    // The sparse files extract to their holes and data under the new name.
    let folder = Folder::new();
    let path = folder.write("pax.tar", &pax);
    let snapshot = open(&path).unwrap();
    let files = extracted(&folder, &snapshot, "out");
    for name in ["pax00.bin", "pax01.bin", "pax10.bin"] {
        assert!(
            files
                .iter()
                .any(|(file, data)| file == name && *data == expanded()),
            "{name}"
        );
    }
}
