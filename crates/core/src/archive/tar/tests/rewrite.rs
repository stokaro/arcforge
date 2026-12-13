//! Saving edits to header records of any size: the save copies each
//! member's records as it reads them, keeps the global headers that still
//! apply, and checks what applies to every member afterward.

use std::collections::BTreeSet;
use std::fs;
use std::sync::Arc;

use super::super::super::{
    ArchiveEdits, ArchiveError, ArchiveSnapshot, CancellationToken, NO_STAGED_FILES, Renames,
    SaveTarget, SavedArchive, StreamLimits, Utf8Conversions, entry_properties, save_archive,
};
use super::super::header::BLOCK_BYTES;
use super::super::pax::PaxRecord;
use super::fixtures::{Folder, Header, Magic, Raw, open};

static NO_CONVERSIONS: Utf8Conversions = Utf8Conversions::new();

fn save(
    snapshot: &ArchiveSnapshot,
    removed: &BTreeSet<u64>,
    renamed: &Renames,
    target: &std::path::Path,
) -> Result<SavedArchive, ArchiveError> {
    save_archive(
        snapshot,
        ArchiveEdits {
            removed,
            renamed,
            utf8: &NO_CONVERSIONS,
            archive_comment: None,
            new_folders: &super::super::super::editing::NO_NEW_FOLDERS,
            files: &NO_STAGED_FILES,
        },
        SaveTarget::NewFile(target),
        &StreamLimits::user_started(),
        &CancellationToken::new(),
    )
}

fn names(snapshot: &ArchiveSnapshot) -> Vec<String> {
    snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.clone())
        .collect()
}

fn detail(snapshot: &ArchiveSnapshot, id: usize, label: &str) -> Option<String> {
    entry_properties(snapshot, &snapshot.entries[id])
        .format_details
        .into_iter()
        .find(|detail| detail.label == label)
        .map(|detail| detail.value)
}

/// The typeflag and data of each header record and member in `bytes`, up
/// to the end marker.
fn records(bytes: &[u8]) -> Vec<(u8, &[u8])> {
    let mut found = Vec::new();
    let mut at = 0;
    while at + BLOCK_BYTES <= bytes.len() && bytes[at..at + BLOCK_BYTES].iter().any(|&b| b != 0) {
        let block = &bytes[at..at + BLOCK_BYTES];
        let size = std::str::from_utf8(&block[124..136])
            .unwrap()
            .trim_matches(|c: char| c == '\0' || c == ' ');
        let size = usize::from_str_radix(size, 8).unwrap();
        let data = &bytes[at + BLOCK_BYTES..at + BLOCK_BYTES + size];
        found.push((block[156], data));
        at += BLOCK_BYTES + size.div_ceil(BLOCK_BYTES) * BLOCK_BYTES;
    }
    found
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[test]
fn a_rename_copies_a_pax_header_larger_than_one_record_may_be() {
    // A 20 MiB comment: past the 16 MiB a rewritten header keeps in
    // memory, so the rewritten records go through a private file.
    let comment = vec![b'c'; 20 * 1024 * 1024];
    let mut raw = Raw::default();
    raw.pax(
        b'x',
        &[
            PaxRecord::new("comment", comment.clone()),
            PaxRecord::new("path", format!("old/{}", "о".repeat(80))),
        ],
    )
    .file(Magic::Ustar, "short", b"data");
    let folder = Folder::new();
    let source = open(&folder.write("big.tar", &raw.end())).unwrap();
    let new_name = format!("new/{}", "н".repeat(80));
    let renamed = Renames::from([(0, Arc::<str>::from(new_name.as_str()))]);
    let target = folder.path("out.tar");
    let saved = save(&source, &BTreeSet::new(), &renamed, &target).unwrap();
    assert_eq!(names(&saved.snapshot), [new_name.as_str()]);
    let bytes = fs::read(&target).unwrap();
    let found = records(&bytes);
    assert_eq!(found.len(), 2, "one extended header and the member");
    let (typeflag, data) = found[0];
    assert_eq!(typeflag, b'x');
    assert!(contains(data, &PaxRecord::new("comment", comment).encode()));
    assert!(contains(data, format!("path={new_name}\n").as_bytes()));
    assert!(!contains(data, "old/".as_bytes()));
}

#[test]
fn a_rename_puts_the_new_name_in_the_last_pax_header() {
    // GNU tar reads only the last extended header of a member; bsdtar and
    // ArcForge read them all, the later record winning.
    let mut raw = Raw::default();
    raw.pax(
        b'x',
        &[
            PaxRecord::new("path", format!("first/{}", "а".repeat(60))),
            PaxRecord::new("VENDOR.first", "1"),
        ],
    )
    .pax(
        b'x',
        &[
            PaxRecord::new("path", format!("second/{}", "б".repeat(60))),
            PaxRecord::new("mtime", "1700000000.75"),
        ],
    )
    .file(Magic::Ustar, "short", b"data");
    let folder = Folder::new();
    let source = open(&folder.write("two.tar", &raw.end())).unwrap();
    assert!(names(&source)[0].starts_with("second/"));
    let new_name = format!("third/{}", "в".repeat(60));
    let renamed = Renames::from([(0, Arc::<str>::from(new_name.as_str()))]);
    let target = folder.path("out.tar");
    let saved = save(&source, &BTreeSet::new(), &renamed, &target).unwrap();
    assert_eq!(names(&saved.snapshot), [new_name.as_str()]);
    let bytes = fs::read(&target).unwrap();
    let found = records(&bytes);
    assert_eq!(
        found
            .iter()
            .map(|(typeflag, _)| *typeflag)
            .collect::<Vec<_>>(),
        [b'x', b'x', b'0']
    );
    assert!(!contains(found[0].1, b"path="));
    assert!(contains(found[0].1, b"VENDOR.first=1"));
    assert!(contains(found[1].1, format!("path={new_name}").as_bytes()));
    assert!(contains(found[1].1, b"mtime=1700000000.75"));
    // A short ASCII name goes in the header, and no header keeps a path.
    let renamed = Renames::from([(0, Arc::<str>::from("plain.txt"))]);
    let target = folder.path("plain.tar");
    let saved = save(&source, &BTreeSet::new(), &renamed, &target).unwrap();
    assert_eq!(names(&saved.snapshot), ["plain.txt"]);
    let bytes = fs::read(&target).unwrap();
    assert!(
        records(&bytes)
            .iter()
            .all(|(_, data)| !contains(data, b"path="))
    );
}

#[test]
fn deleting_a_member_keeps_a_global_header_among_its_records() {
    // GNU tar can write a global header after a member's extended header.
    // Deleting that member must keep the global records, which apply to
    // every member after it.
    let mut raw = Raw::default();
    raw.pax(b'x', &[PaxRecord::new("mtime", "1700000000.5")])
        .pax(b'g', &[PaxRecord::new("uname", "everyone")])
        .file(Magic::Ustar, "first.txt", b"1")
        .file(Magic::Ustar, "second.txt", b"2");
    let folder = Folder::new();
    let source = open(&folder.write("globals.tar", &raw.end())).unwrap();
    assert_eq!(names(&source), ["first.txt", "second.txt"]);
    assert_eq!(
        detail(&source, 1, "Owner").as_deref(),
        Some("everyone (1000)")
    );
    let removed = BTreeSet::from([source.entries[0].id]);
    let target = folder.path("out.tar");
    let saved = save(&source, &removed, &Renames::new(), &target).unwrap();
    assert_eq!(names(&saved.snapshot), ["second.txt"]);
    assert_eq!(
        detail(&saved.snapshot, 0, "Owner").as_deref(),
        Some("everyone (1000)")
    );
    let bytes = fs::read(&target).unwrap();
    assert_eq!(
        records(&bytes)
            .iter()
            .map(|(typeflag, _)| *typeflag)
            .collect::<Vec<_>>(),
        [b'g', b'0']
    );
    // Renaming the member keeps the global header in place.
    let renamed = Renames::from([(source.entries[0].id, Arc::<str>::from("renamed.txt"))]);
    let target = folder.path("renamed.tar");
    let saved = save(&source, &BTreeSet::new(), &renamed, &target).unwrap();
    assert_eq!(names(&saved.snapshot), ["renamed.txt", "second.txt"]);
    assert_eq!(
        detail(&saved.snapshot, 1, "Owner").as_deref(),
        Some("everyone (1000)")
    );
}

/// A star header: USTAR with `tar\0` at byte 508 and a 131-byte prefix.
fn star(prefix: &[u8], name: &[u8], data: &[u8]) -> Vec<u8> {
    let header = Header::new(Magic::Ustar, name, b'0', data.len() as u64)
        .set(345, prefix)
        .set(508, b"tar\0");
    let mut raw = Raw::default();
    raw.header(&header).data(data);
    raw.end()
}

#[test]
fn a_star_member_that_uses_its_prefix_renames() {
    let folder = Folder::new();
    let prefix = "s".repeat(120);
    let source =
        open(&folder.write("star.tar", &star(prefix.as_bytes(), b"file.txt", b"star"))).unwrap();
    assert_eq!(names(&source), [format!("{prefix}/file.txt")]);
    // A short name clears the prefix.
    let renamed = Renames::from([(0, Arc::<str>::from("other/short.txt"))]);
    let saved = save(
        &source,
        &BTreeSet::new(),
        &renamed,
        &folder.path("short.tar"),
    )
    .unwrap();
    assert_eq!(names(&saved.snapshot), ["other/short.txt"]);
    // A long one is split at a folder within the 131-byte prefix.
    let long = format!("{}/{}", "p".repeat(130), "n".repeat(90));
    let renamed = Renames::from([(0, Arc::<str>::from(long.as_str()))]);
    let target = folder.path("long.tar");
    let saved = save(&source, &BTreeSet::new(), &renamed, &target).unwrap();
    assert_eq!(names(&saved.snapshot), [long.as_str()]);
    let bytes = fs::read(&target).unwrap();
    assert_eq!(&bytes[508..512], b"tar\0", "still a star header");
    // A prefix USTAR would hold but star cannot is refused before writing.
    let too_long = format!("{}/{}", "p".repeat(140), "n".repeat(90));
    let renamed = Renames::from([(0, Arc::<str>::from(too_long.as_str()))]);
    let target = folder.path("refused.tar");
    let error = save(&source, &BTreeSet::new(), &renamed, &target).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::Unsupported(message) if message.contains("star")),
        "{error:?}"
    );
    assert!(!target.exists());
}

#[test]
fn hard_links_in_any_order_follow_a_rename_and_keep_what_they_name() {
    use super::super::super::{EntryKind, EntryLink};

    let mut raw = Raw::default();
    raw.link(b'1', "early", "late")
        .file(Magic::Ustar, "late", b"late\n")
        .link(b'2', "sym", "late")
        .link(b'1', "hard-sym", "sym");
    let folder = Folder::new();
    let source = open(&folder.write("links.tar", &raw.end())).unwrap();
    // Deleting the file a link stored before it names, or the symbolic
    // link a hard link names, would leave the link with nothing.
    for name in ["late", "sym"] {
        let id = source
            .entries
            .iter()
            .find(|entry| entry.name.display == name)
            .unwrap()
            .id;
        let target = folder.path(&format!("without-{name}.tar"));
        let error = save(&source, &BTreeSet::from([id]), &Renames::new(), &target).unwrap_err();
        assert!(
            matches!(&error, ArchiveError::Unsupported(message) if message.contains("hard link")),
            "{name}: {error:?}"
        );
        assert!(!target.exists());
    }
    // Renaming the file changes the link stored before it.
    let renamed = Renames::from([(1, Arc::<str>::from("renamed"))]);
    let target = folder.path("links-renamed.tar");
    let saved = save(&source, &BTreeSet::new(), &renamed, &target).unwrap();
    assert_eq!(
        names(&saved.snapshot),
        ["early", "renamed", "sym", "hard-sym"]
    );
    let reopened = open(&target).unwrap();
    assert!(matches!(
        reopened.entries[0].link,
        Some(EntryLink::HardLink { source: 1 })
    ));
    assert_eq!(reopened.entries[3].kind, EntryKind::Symlink);
}

#[test]
fn conversion_review_reports_a_pax_comment_outside_the_displayed_keys() {
    use crate::archive::{
        ConversionConsent, ConversionFeature, ConversionFormat, ExtractionLimits, review_conversion,
    };

    let mut raw = Raw::default();
    let mut records: Vec<_> = (0..100)
        .map(|index| PaxRecord::new(&format!("VENDOR.key{index}"), "value"))
        .collect();
    records.push(PaxRecord::new("comment", "included by the archive creator"));
    raw.pax(b'x', &records)
        .file(Magic::Ustar, "note.txt", b"data");
    let folder = Folder::new();
    let source = open(&folder.write("comments.tar", &raw.end())).unwrap();
    let output = folder.path("reviewed.zip");
    let review = review_conversion(
        &source,
        &output,
        ConversionFormat::Zip,
        ConversionConsent::default(),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(review.blocked_by, [ConversionFeature::Comments]);
    assert!(!output.exists());
}
