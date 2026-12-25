//! Byte-level fixtures intentionally do not use the ZIP dependency's writer.

#[path = "preview_model_tests.rs"]
mod preview_model_tests;

#[path = "preview_host_tests.rs"]
mod preview_host_tests;

#[path = "preview_corpus_tests.rs"]
mod preview_corpus_tests;

#[path = "filename_decision_tests.rs"]
mod filename_decision_tests;

#[path = "utf8_tests.rs"]
mod utf8_tests;

use std::collections::BTreeSet;
use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use super::*;

mod add_files;
mod archive_comment;
mod byte_splits;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod compound;
mod container;
mod conversion;
mod copies;
mod created_links;
mod creation;
mod damaged_extraction;
mod decoded_cache;
mod direct_mode;
mod editions;
mod encrypted_creation;
mod encrypted_edits;
mod explicit_write_limits;
mod filtered_inputs;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod firmware;
mod folder_index;
mod folder_volume;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod inno;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod installer;
mod integrity;
mod interrupted_saves;
mod local_name_evidence;
mod local_names;
mod methods;
mod move_entries;
mod new_folders;
mod no_hard_links;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod nsis;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod object_views;
mod open_stages;
mod portable_cleanup;
mod positioned;
mod recovery;
mod replacement;
mod rewrite_metadata;
mod sevenz;
mod sevenz_codecs;
mod sevenz_edits;
#[cfg(not(arcforge_variant = "unpacker-free"))]
mod sevenz_sfx;
mod split_zip;
mod transfer_response;
pub(super) mod user_started;
mod user_started_work;
#[cfg(windows)]
mod windows_inputs;
#[cfg(unix)]
mod zip_link_edits;

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

#[test]
fn multibyte_filename_is_decoded_before_extraction_path_validation() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"\x95\x5c.txt", b"payload")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let cancel = CancellationToken::new();
    let policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::ShiftJis),
            recovery: false,
            ..FilenameChoice::default()
        },
        ..FilenamePolicy::default()
    };
    let snapshot = open_archive(&file.path, &policy, &ArchiveLimits::default(), &cancel).unwrap();
    assert_eq!(snapshot.entries[0].name.display, "表.txt");
    assert_eq!(snapshot.entries[0].raw_name_hex, "955c2e747874");
    let destination = file.directory.join("decoded");
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(fs::read(destination.join("表.txt")).unwrap(), b"payload");
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

struct TempArchive {
    directory: PathBuf,
    path: PathBuf,
}

impl TempArchive {
    fn new(bytes: &[u8]) -> Self {
        Self::in_directory(&std::env::temp_dir(), &NEXT_TEMP, bytes)
    }

    fn in_directory(root: &Path, serial: &AtomicU64, bytes: &[u8]) -> Self {
        // An interrupted earlier run can leave a directory for this PID.
        // Claim a fresh one atomically, without touching the old contents.
        let directory = (0..128)
            .find_map(|_| {
                let folder = root.join(format!(
                    "arcforge-provider-{}-{}",
                    std::process::id(),
                    serial.fetch_add(1, Ordering::Relaxed)
                ));
                match fs::create_dir(&folder) {
                    Ok(()) => Some(folder),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => None,
                    Err(error) => panic!("create isolated fixture directory: {error}"),
                }
            })
            .expect("all 128 fixture directory names were occupied");
        let path = directory.join("fixture.zip");
        fs::write(&path, bytes).expect("write fixture");
        Self { directory, path }
    }

    fn open(&self) -> ArchiveSnapshot {
        open_archive(
            &self.path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .expect("open independent ZIP fixture")
    }
}

#[test]
fn a_reused_process_id_leaves_an_older_fixture_alone() {
    let root = TempArchive::new(b"parent");
    let previous = TempArchive::in_directory(&root.directory, &AtomicU64::new(0), b"original");
    {
        let next = TempArchive::in_directory(&root.directory, &AtomicU64::new(0), b"new");
        assert_ne!(previous.directory, next.directory);
        assert_eq!(fs::read(&next.path).unwrap(), b"new");
    }
    assert_eq!(fs::read(&previous.path).unwrap(), b"original");
}

impl Drop for TempArchive {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

#[derive(Clone)]
struct EntryFixture {
    name: Vec<u8>,
    local_name: Option<Vec<u8>>,
    extra: Vec<u8>,
    local_extra: Option<Vec<u8>>,
    comment: Vec<u8>,
    flags: u16,
    method: u16,
    data: Vec<u8>,
    compressed: Vec<u8>,
    declared_size: Option<u32>,
    descriptor: Option<bool>,
}

impl EntryFixture {
    fn stored(name: &[u8], data: &[u8]) -> Self {
        Self {
            name: name.to_vec(),
            local_name: None,
            extra: Vec::new(),
            local_extra: None,
            comment: Vec::new(),
            flags: 0,
            method: 0,
            data: data.to_vec(),
            compressed: data.to_vec(),
            declared_size: None,
            descriptor: None,
        }
    }

    fn deflated(name: &[u8], data: &[u8]) -> Self {
        let mut encoder =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(data).expect("encode raw deflate fixture");
        let mut result = Self::stored(name, data);
        result.method = 8;
        result.compressed = encoder.finish().expect("finish raw deflate fixture");
        result
    }
}

struct ZipFixture {
    bytes: Vec<u8>,
    central_offset: usize,
    central_headers: Vec<usize>,
    data_offsets: Vec<usize>,
    descriptor_offsets: Vec<Option<usize>>,
    eocd_offset: usize,
}

fn push16(bytes: &mut Vec<u8>, value: u16) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn push32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn push64(bytes: &mut Vec<u8>, value: u64) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn u16_len(bytes: &[u8]) -> u16 {
    u16::try_from(bytes.len()).expect("fixture field fits u16")
}

fn u32_len(bytes: &[u8]) -> u32 {
    u32::try_from(bytes.len()).expect("fixture length fits u32")
}

fn zip_fixture(entries: &[EntryFixture], comment: &[u8]) -> ZipFixture {
    let mut bytes = Vec::new();
    let mut local_offsets = Vec::new();
    let mut data_offsets = Vec::new();
    let mut descriptor_offsets = Vec::new();
    for entry in entries {
        local_offsets.push(u32_len(&bytes));
        let name = entry.local_name.as_deref().unwrap_or(&entry.name);
        let extra = entry.local_extra.as_deref().unwrap_or(&entry.extra);
        let descriptor = entry.descriptor.is_some();
        let flags = entry.flags | if descriptor { 8 } else { 0 };
        let size = entry.declared_size.unwrap_or_else(|| u32_len(&entry.data));
        push32(&mut bytes, 0x0403_4b50);
        push16(&mut bytes, 20);
        push16(&mut bytes, flags);
        push16(&mut bytes, entry.method);
        push16(&mut bytes, 0);
        push16(&mut bytes, 0x5821); // 2024-01-01, a valid DOS date.
        push32(
            &mut bytes,
            if descriptor {
                0
            } else {
                crc32fast::hash(&entry.data)
            },
        );
        push32(
            &mut bytes,
            if descriptor {
                0
            } else {
                u32_len(&entry.compressed)
            },
        );
        push32(&mut bytes, if descriptor { 0 } else { size });
        push16(&mut bytes, u16_len(name));
        push16(&mut bytes, u16_len(extra));
        bytes.extend_from_slice(name);
        bytes.extend_from_slice(extra);
        data_offsets.push(bytes.len());
        bytes.extend_from_slice(&entry.compressed);
        descriptor_offsets.push(entry.descriptor.map(|signature| {
            let offset = bytes.len();
            if signature {
                push32(&mut bytes, 0x0807_4b50);
            }
            push32(&mut bytes, crc32fast::hash(&entry.data));
            push32(&mut bytes, u32_len(&entry.compressed));
            push32(&mut bytes, size);
            offset
        }));
    }
    let central_offset = bytes.len();
    let mut central_headers = Vec::new();
    for (entry, local_offset) in entries.iter().zip(local_offsets) {
        central_headers.push(bytes.len());
        push32(&mut bytes, 0x0201_4b50);
        push16(&mut bytes, 0x0314);
        push16(&mut bytes, 20);
        push16(
            &mut bytes,
            entry.flags | if entry.descriptor.is_some() { 8 } else { 0 },
        );
        push16(&mut bytes, entry.method);
        push16(&mut bytes, 0);
        push16(&mut bytes, 0x5821);
        push32(&mut bytes, crc32fast::hash(&entry.data));
        push32(&mut bytes, u32_len(&entry.compressed));
        push32(
            &mut bytes,
            entry.declared_size.unwrap_or_else(|| u32_len(&entry.data)),
        );
        push16(&mut bytes, u16_len(&entry.name));
        push16(&mut bytes, u16_len(&entry.extra));
        push16(&mut bytes, u16_len(&entry.comment));
        push16(&mut bytes, 0);
        push16(&mut bytes, 0);
        push32(
            &mut bytes,
            if entry.name.ends_with(b"/") { 0x10 } else { 0 },
        );
        push32(&mut bytes, local_offset);
        bytes.extend_from_slice(&entry.name);
        bytes.extend_from_slice(&entry.extra);
        bytes.extend_from_slice(&entry.comment);
    }
    let eocd_offset = bytes.len();
    let central_size = u32::try_from(eocd_offset - central_offset).unwrap();
    push32(&mut bytes, 0x0605_4b50);
    push16(&mut bytes, 0);
    push16(&mut bytes, 0);
    push16(&mut bytes, u16::try_from(entries.len()).unwrap());
    push16(&mut bytes, u16::try_from(entries.len()).unwrap());
    push32(&mut bytes, central_size);
    push32(&mut bytes, u32::try_from(central_offset).unwrap());
    push16(&mut bytes, u16_len(comment));
    bytes.extend_from_slice(comment);
    ZipFixture {
        bytes,
        central_offset,
        central_headers,
        data_offsets,
        descriptor_offsets,
        eocd_offset,
    }
}

fn unicode_path(raw_name: &[u8], unicode: &str) -> Vec<u8> {
    let mut extra = Vec::new();
    push16(&mut extra, 0x7075);
    push16(&mut extra, u16::try_from(5 + unicode.len()).unwrap());
    extra.push(1);
    push32(&mut extra, crc32fast::hash(raw_name));
    extra.extend_from_slice(unicode.as_bytes());
    extra
}

#[test]
fn displays_extended_utc_time_when_the_dos_date_is_absent() {
    let mut entry = EntryFixture::stored(b"report.txt", b"archive entry");
    push16(&mut entry.extra, 0x5455);
    push16(&mut entry.extra, 5);
    entry.extra.push(1);
    push32(&mut entry.extra, 1_000);
    let mut fixture = zip_fixture(&[entry], b"");
    let central = fixture.central_headers[0];
    fixture.bytes[10..14].fill(0);
    fixture.bytes[central + 12..central + 16].fill(0);

    let archive = TempArchive::new(&fixture.bytes);
    let snapshot = archive.open();
    let entry = snapshot.entry(0).unwrap();
    assert_eq!(
        entry.modified_time,
        ModifiedTime {
            utc_seconds: Some(1_000),
            dos_seconds: None,
        }
    );
    assert_eq!(entry.modified.as_deref(), Some("1970-01-01 00:16:40 UTC"));
}

#[test]
fn rename_rewrites_both_names_and_preserves_descriptors_comments_and_unedited_records() {
    let mut edited = EntryFixture::deflated(b"folder/caf\x82.txt", b"retained compressed payload");
    edited.extra = unicode_path(&edited.name, "folder/café.txt");
    edited.comment = b"entry comment".to_vec();
    edited.descriptor = Some(true);
    let mut retained = EntryFixture::stored(b"legacy-\x82.txt", b"legacy data");
    retained.comment = b"legacy \x82".to_vec();
    let archive_comment = b"archive \x82";
    let fixture = zip_fixture(&[edited, retained], archive_comment);
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let cancel = CancellationToken::new();
    let removed = BTreeSet::new();
    let name = "folder/письмо.txt";
    let renamed = plan_zip_rename(
        &source,
        &removed,
        ZipRenameTarget::Entry(0),
        "письмо.txt",
        &cancel,
    )
    .unwrap();
    let destination = archive.directory.join("renamed.zip");
    let saved = save_zip_edits(
        &source,
        ZipEdits {
            removed: &removed,
            renamed: &renamed,
            utf8: &Utf8Conversions::new(),
            archive_comment: None,
            new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
            files: &crate::archive::NO_STAGED_FILES,
        },
        &destination,
        &StreamLimits::default(),
        &cancel,
    )
    .unwrap();
    assert_eq!(saved.report.entries_renamed, 1);
    assert_eq!(saved.report.entries_retained, 2);
    let entries = &saved.snapshot.entries;
    assert_eq!(entries[0].name.display, name);
    assert!(entries[0].raw_extra_hex.is_empty());
    assert_eq!(
        entries[0].raw_comment_hex,
        source.entries[0].raw_comment_hex
    );
    assert_eq!(entries[1].raw_name_hex, source.entries[1].raw_name_hex);
    assert_eq!(
        entries[1].raw_comment_hex,
        source.entries[1].raw_comment_hex
    );
    assert_eq!(entries[1].flags, source.entries[1].flags);
    assert_eq!(saved.snapshot.comment_hex, source.comment_hex);
    assert_eq!(
        preview(&saved.snapshot, 0).bytes,
        b"retained compressed payload"
    );

    let bytes = fs::read(destination).unwrap();
    let eocd = bytes.len() - 22 - archive_comment.len();
    let central = u32::from_le_bytes(bytes[eocd + 16..eocd + 20].try_into().unwrap()) as usize;
    let edited_data_start = 30 + name.len();
    let old_second = source.entries[1].local_header_offset as usize;
    let new_second = entries[1].local_header_offset as usize;
    assert_eq!(&bytes[30..edited_data_start], name.as_bytes());
    assert_eq!(
        &bytes[central + 46..central + 46 + name.len()],
        name.as_bytes()
    );
    assert_eq!(
        u16::from_le_bytes(bytes[6..8].try_into().unwrap()),
        entries[0].flags
    );
    assert_eq!(entries[0].flags, source.entries[0].flags | (1 << 11));
    assert_eq!(&bytes[28..30], &[0, 0]); // Stale local Unicode Path was removed.
    assert_eq!(
        &bytes[edited_data_start..new_second],
        &fixture.bytes[fixture.data_offsets[0]..old_second]
    );
    assert_eq!(
        &bytes[new_second..central],
        &fixture.bytes[old_second..fixture.central_offset]
    );
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
}

#[test]
fn rename_refuses_a_legacy_comment_with_a_different_valid_unicode_representation() {
    let mut entry = EntryFixture::stored(b"guide.txt", b"content");
    entry.comment = b"legacy comment".to_vec();
    entry.extra = unicode_path(&entry.comment, "éditorial");
    entry.extra[..2].copy_from_slice(&0x6375_u16.to_le_bytes());
    let fixture = zip_fixture(&[entry], b"other encoding");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let cancel = CancellationToken::new();
    let removed = BTreeSet::new();
    assert!(matches!(
        plan_zip_rename(&source, &removed, ZipRenameTarget::Entry(0), "new.txt", &cancel),
        Err(ArchiveError::Unsupported(reason)) if reason.contains("comment")
    ));
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
}

#[test]
fn folder_rename_reserves_the_complete_destination_and_preserves_unrelated_duplicates() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"folder/child.txt", b"inside"),
            EntryFixture::stored(b"taken/other.txt", b"outside"),
            EntryFixture::stored(b"same.txt", b"first"),
            EntryFixture::stored(b"same.txt", b"last"),
        ],
        b"",
    );
    let archive = TempArchive::new(&fixture.bytes);
    let source = Arc::new(archive.open());
    let cancel = CancellationToken::new();
    let removed = BTreeSet::new();
    assert!(matches!(
        plan_zip_rename(
            &source,
            &removed,
            ZipRenameTarget::Folder("folder"),
            "TAKEN",
            &cancel
        ),
        Err(ArchiveError::PathCollision { .. })
    ));
    assert!(
        plan_zip_rename(
            &source,
            &removed,
            ZipRenameTarget::Folder("/"),
            "new",
            &cancel
        )
        .is_err()
    );
    assert!(
        plan_zip_rename(
            &source,
            &removed,
            ZipRenameTarget::Entry(0),
            "../new",
            &cancel
        )
        .is_err()
    );
    let renamed = plan_zip_rename(
        &source,
        &removed,
        ZipRenameTarget::Folder("folder/"),
        "new",
        &cancel,
    )
    .unwrap();
    let edited = project_zip_names(
        &source,
        ZipEdits {
            removed: &removed,
            renamed: &renamed,
            utf8: &Utf8Conversions::new(),
            archive_comment: None,
            new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
            files: &crate::archive::NO_STAGED_FILES,
        },
        &cancel,
    )
    .unwrap();
    assert_eq!(edited.entries[0].name.display, "new/child.txt");
    assert_eq!(edited.entries[0].id, source.entries[0].id);
    assert_eq!(
        edited.entries[0].name.provenance,
        NameProvenance::StagedRename
    );
    for id in [2, 3] {
        assert_eq!(edited.entries[id].name.display, "same.txt");
    }
}

fn zip64_fixture() -> ZipFixture {
    zip64_fixture_with_payload(b"small ZIP64 payload")
}

fn zip64_fixture_with_payload(payload: &[u8]) -> ZipFixture {
    let mut entry = EntryFixture::stored(b"zip64.txt", payload);
    push16(&mut entry.extra, 1);
    push16(&mut entry.extra, 24);
    push64(&mut entry.extra, entry.data.len() as u64);
    push64(&mut entry.extra, entry.compressed.len() as u64);
    push64(&mut entry.extra, 0);
    entry.local_extra = Some(Vec::new());
    let mut fixture = zip_fixture(&[entry], b"");
    let central = fixture.central_headers[0];
    fixture.bytes[central + 6..central + 8].copy_from_slice(&45_u16.to_le_bytes());
    for offset in [20, 24, 42] {
        fixture.bytes[central + offset..central + offset + 4]
            .copy_from_slice(&u32::MAX.to_le_bytes());
    }
    let zip64_offset = fixture.eocd_offset;
    fixture.bytes.truncate(zip64_offset);
    push32(&mut fixture.bytes, 0x0606_4b50);
    push64(&mut fixture.bytes, 44);
    push16(&mut fixture.bytes, 45);
    push16(&mut fixture.bytes, 45);
    push32(&mut fixture.bytes, 0);
    push32(&mut fixture.bytes, 0);
    push64(&mut fixture.bytes, 1);
    push64(&mut fixture.bytes, 1);
    push64(
        &mut fixture.bytes,
        (zip64_offset - fixture.central_offset) as u64,
    );
    push64(&mut fixture.bytes, fixture.central_offset as u64);
    push32(&mut fixture.bytes, 0x0706_4b50);
    push32(&mut fixture.bytes, 0);
    push64(&mut fixture.bytes, zip64_offset as u64);
    push32(&mut fixture.bytes, 1);
    fixture.eocd_offset = fixture.bytes.len();
    push32(&mut fixture.bytes, 0x0605_4b50);
    push16(&mut fixture.bytes, 0);
    push16(&mut fixture.bytes, 0);
    push16(&mut fixture.bytes, u16::MAX);
    push16(&mut fixture.bytes, u16::MAX);
    push32(&mut fixture.bytes, u32::MAX);
    push32(&mut fixture.bytes, u32::MAX);
    push16(&mut fixture.bytes, 0);
    fixture
}

fn preview(snapshot: &ArchiveSnapshot, id: EntryId) -> EntryPreview {
    preview_entry(
        snapshot,
        id,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .expect("preview complete fixture entry")
}

fn open_with_limits(path: &Path, limits: &ArchiveLimits) -> Result<ArchiveSnapshot, ArchiveError> {
    open_archive(
        path,
        &FilenamePolicy::default(),
        limits,
        &CancellationToken::new(),
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn stored_previews_return_complete_text_or_binary_and_verified_crc() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"hello.txt", b"hello\n"),
            EntryFixture::stored(b"bytes.bin", &[0, 0xff, 0x80, 1]),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert_eq!(snapshot.entries.len(), 2);
    assert_eq!(snapshot.compressed_size, 10);
    assert_eq!(snapshot.uncompressed_size, 10);
    let text = preview(&snapshot, snapshot.entries[0].id);
    assert_eq!(text.bytes, b"hello\n");
    assert_eq!(text.text.as_deref(), Some("hello\n"));
    assert_eq!(text.data_hex, "68656c6c6f0a");
    assert!(text.crc32_verified);
    let binary = preview(&snapshot, snapshot.entries[1].id);
    assert_eq!(binary.bytes, [0, 0xff, 0x80, 1]);
    assert_eq!(binary.text, None);
    assert!(binary.crc32_verified);
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn stored_preview_windows_skip_payload_and_refuse_a_replaced_source() {
    use std::io::{Read, Seek, SeekFrom};

    let payload: Vec<u8> = (0..37 * PREVIEW_WINDOW_BYTES)
        .map(|index| (index >> 8) as u8)
        .collect();
    let mut entry = EntryFixture::stored(b"large.bin", &payload);
    entry.descriptor = Some(true);
    let fixture = zip_fixture(&[entry], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let id = snapshot.entries[0].id;
    let cancel = CancellationToken::new();
    let limits = ArchiveLimits {
        max_preview_bytes: 64,
        max_read_bytes: PREVIEW_WINDOW_BYTES as u64,
        ..ArchiveLimits::default()
    };
    assert!(matches!(
        preview_entry_payload(&snapshot, id, &limits, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));

    let range = open_entry_preview_range(&snapshot, id, &limits, &cancel)
        .unwrap()
        .expect("Stored ZIP uses direct windows");
    assert_eq!(range.entry_id(), id);
    assert_eq!(range.size(), payload.len() as u64);
    // The total budget only fits one window. The bytes before this
    // window cannot have been read to reach it.
    let offset = 3 * PREVIEW_WINDOW_BYTES;
    let page = range.read(offset as u64, &limits, &cancel).unwrap();
    assert_eq!(page.offset, offset as u64);
    assert_eq!(page.bytes, payload[offset..offset + PREVIEW_WINDOW_BYTES]);
    let text_limits = ArchiveLimits {
        max_read_bytes: PREVIEW_WINDOW_BYTES as u64 + 6,
        ..limits.clone()
    };
    let text_page = range
        .read_page(offset as u64, &text_limits, &cancel)
        .unwrap();
    assert_eq!(text_page.window.bytes, page.bytes);
    let short_context = ArchiveLimits {
        max_read_bytes: text_limits.max_read_bytes - 1,
        ..text_limits
    };
    assert!(matches!(
        range.read_page(offset as u64, &short_context, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let tail = range.read(range.size() - 3, &limits, &cancel).unwrap();
    assert_eq!(tail.bytes, payload[payload.len() - 3..]);
    assert!(
        range
            .read(u64::MAX, &limits, &cancel)
            .unwrap()
            .bytes
            .is_empty()
    );
    let one_byte_short = ArchiveLimits {
        max_read_bytes: PREVIEW_WINDOW_BYTES as u64 - 1,
        ..limits.clone()
    };
    assert!(matches!(
        range.read(offset as u64, &one_byte_short, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let mut render = range.render_reader(&cancel);
    assert_eq!(render.seek(SeekFrom::Start(1)).unwrap(), 1);
    let mut buffer = vec![0; payload.len()];
    let count = render.read(&mut buffer).unwrap();
    assert_eq!(count, 128 * 1024);
    assert_eq!(buffer[..count], payload[1..1 + count]);
    assert_eq!(render.seek(SeekFrom::End(-3)).unwrap(), range.size() - 3);
    render.read_exact(&mut buffer[..3]).unwrap();
    assert_eq!(buffer[..3], payload[payload.len() - 3..]);
    assert_eq!(render.read(&mut buffer).unwrap(), 0);

    let canceled = CancellationToken::new();
    canceled.cancel();
    assert!(matches!(
        range.read(0, &limits, &canceled),
        Err(ArchiveError::Cancelled)
    ));

    let mut canceled_render = range.render_reader(&canceled);
    assert!(canceled_render.read(&mut buffer).is_err());
    assert_eq!(canceled_render.finish(), Err(ArchiveError::Cancelled));

    fs::rename(&file.path, file.directory.join("previous.zip")).unwrap();
    fs::write(&file.path, &fixture.bytes).unwrap();
    assert_eq!(render.finish(), Err(ArchiveError::SourceChanged));
    assert!(matches!(
        range.read(0, &limits, &cancel),
        Err(ArchiveError::SourceChanged)
    ));
    assert!(matches!(
        range.read(u64::MAX, &limits, &cancel),
        Err(ArchiveError::SourceChanged)
    ));
}

#[cfg(target_os = "macos")]
#[test]
fn the_system_pdf_reuses_only_a_current_verified_private_spool() {
    let payload = b"%PDF-1.4\nSynthetic preview bytes\n%%EOF\n";
    let fixture = zip_fixture(
        &[EntryFixture::deflated(
            "nested/보고서.PDF".as_bytes(),
            payload,
        )],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let cancel = CancellationToken::new();
    let limits = StreamLimits::user_started();
    let progress = OpenProgressSink::default();
    let range = prepare_entry_preview_range(&snapshot, 0, &limits, &cancel, &progress).unwrap();
    let prepared = range.verified_spool().unwrap().path().to_owned();
    let pdf = prepare_verified_pdf_file(&snapshot, &range, &limits, &cancel, &progress).unwrap();
    assert_eq!(pdf.path(), prepared);
    assert_eq!(prepared.file_name().unwrap(), "Preview.pdf");
    assert!(prepared.metadata().unwrap().permissions().readonly());
    assert_eq!(fs::read(&prepared).unwrap(), payload);

    fs::rename(&file.path, file.directory.join("previous.zip")).unwrap();
    fs::write(&file.path, &fixture.bytes).unwrap();
    assert!(matches!(
        prepare_verified_pdf_file(&snapshot, &range, &limits, &cancel, &progress),
        Err(ArchiveError::SourceChanged)
    ));
    drop(range);
    assert!(prepared.exists());
    drop(pdf);
    assert!(!prepared.exists());
}

#[cfg(target_os = "macos")]
#[test]
fn the_system_pdf_needs_a_complete_crc_and_an_ordinary_entry() {
    let payload = b"%PDF-1.4\nSynthetic preview bytes\n%%EOF\n";
    let mut fixture = zip_fixture(&[EntryFixture::stored(b"a.pdf", payload)], b"");
    fixture.bytes[fixture.data_offsets[0] + 8] ^= 1;
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let cancel = CancellationToken::new();
    let range = open_entry_preview_range(&snapshot, 0, &ArchiveLimits::user_started(), &cancel)
        .unwrap()
        .unwrap();
    assert_eq!(range.integrity(), PreviewRangeIntegrity::Partial);
    let limits = StreamLimits::user_started();
    let progress = OpenProgressSink::default();
    let error = prepare_verified_pdf_file(&snapshot, &range, &limits, &cancel, &progress)
        .expect_err("the partial reader does not establish a source checksum");
    assert!(
        matches!(error, ArchiveError::InvalidArchive(ref reason) if reason == "Invalid checksum"),
        "{error}"
    );
    cancel.cancel();
    assert!(matches!(
        prepare_verified_pdf_file(&snapshot, &range, &limits, &cancel, &progress),
        Err(ArchiveError::Cancelled)
    ));
    let mut encrypted = EntryFixture::stored(b"a.pdf", payload);
    encrypted.flags = 1;
    let encrypted = zip_fixture(&[encrypted], b"");
    let encrypted = TempArchive::new(&encrypted.bytes);
    assert!(!encrypted.open().supports_quick_look_pdf(0));
}

#[test]
fn deflate_preview_reads_the_complete_small_entry() {
    let payload = b"bounded deflate preview\n".repeat(1024);
    let fixture = zip_fixture(&[EntryFixture::deflated(b"compressed.txt", &payload)], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert_eq!(snapshot.entries[0].compression_method, 8);
    assert!(snapshot.compressed_size < snapshot.uncompressed_size);
    let result = preview(&snapshot, snapshot.entries[0].id);
    assert_eq!(result.bytes, payload);
    assert!(result.crc32_verified);
}

#[test]
fn duplicate_central_names_preserve_both_ordinals_and_payloads() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"same.txt", b"first"),
            EntryFixture::stored(b"same.txt", b"second"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert_eq!(snapshot.entries.len(), 2);
    assert_eq!(snapshot.entries[0].id, 0);
    assert_eq!(snapshot.entries[1].id, 1);
    assert_eq!(snapshot.entries[0].name.display, "same.txt");
    assert_eq!(snapshot.entries[1].name.display, "same.txt");
    assert_eq!(preview(&snapshot, 0).bytes, b"first");
    assert_eq!(preview(&snapshot, 1).bytes, b"second");
}

/// The repeats are found while the entries are listed, so a list of a
/// million names has no silent pass after its last report. The first entry
/// says once that a name repeats, every later one names the first.
#[test]
fn every_repeat_of_a_name_names_the_first_entry_with_it() {
    let mut unicode = EntryFixture::stored(b"legacy", b"3");
    unicode.extra = unicode_path(&unicode.name, "same.txt");
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"same.txt", b"0"),
            EntryFixture::stored(b"other.txt", b"1"),
            EntryFixture::stored(b"same.txt", b"2"),
            unicode,
            EntryFixture::stored(b"same.txt", b"4"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let repeats = |id: usize| -> Vec<&str> {
        snapshot.entries[id]
            .warnings
            .iter()
            .map(String::as_str)
            .filter(|warning| warning.contains("records remain distinct"))
            .collect()
    };
    let raw = "Original filename bytes also occurs at entry 0; records remain distinct.";
    let shown = "Interpreted filename also occurs at entry 0; records remain distinct.";
    assert_eq!(
        repeats(0),
        [
            "Original filename bytes repeats; records remain distinct by entry ID.",
            "Interpreted filename repeats; records remain distinct by entry ID.",
        ]
    );
    assert!(repeats(1).is_empty());
    assert_eq!(repeats(2), [raw, shown]);
    assert_eq!(repeats(3), [shown]);
    assert_eq!(repeats(4), [raw, shown]);
}

#[test]
fn invalid_declared_utf8_remains_inspectable_as_original_bytes() {
    let mut entry = EntryFixture::stored(b"\xff.txt", b"payload");
    entry.flags = 1 << 11;
    let fixture = zip_fixture(&[entry], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert_eq!(snapshot.entries.len(), 1);
    assert_eq!(snapshot.entries[0].raw_name_hex, "ff2e747874");
    assert_eq!(snapshot.entries[0].flags, 1 << 11);
    assert_eq!(snapshot.entries[0].name.state, NameState::Invalid);
}

#[test]
fn unicode_effective_collisions_preserve_distinct_raw_names_and_entries() {
    let mut first = EntryFixture::stored(b"legacy-one", b"one");
    let mut second = EntryFixture::stored(b"legacy-two", b"two");
    first.extra = unicode_path(&first.name, "same/имя.txt");
    second.extra = unicode_path(&second.name, "same/имя.txt");
    let fixture = zip_fixture(&[first, second], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert_eq!(snapshot.entries.len(), 2);
    assert_eq!(snapshot.entries[0].name.display, "same/имя.txt");
    assert_eq!(snapshot.entries[1].name.display, "same/имя.txt");
    assert_eq!(
        snapshot.entries[0].name.provenance,
        NameProvenance::UnicodePath
    );
    assert_eq!(snapshot.entries[0].flags, 0);
    assert_eq!(snapshot.entries[1].flags, 0);
    assert_ne!(
        snapshot.entries[0].raw_name_hex,
        snapshot.entries[1].raw_name_hex
    );
    assert_eq!(preview(&snapshot, snapshot.entries[0].id).bytes, b"one");
    assert_eq!(preview(&snapshot, snapshot.entries[1].id).bytes, b"two");
}

#[test]
fn raw_extra_entry_comment_and_archive_comment_are_not_normalized() {
    let mut entry = EntryFixture::stored(b"raw.bin", b"data");
    entry.extra = vec![0xfe, 0xca, 3, 0, 0, 0xff, 0x80];
    entry.comment = vec![0xff, 0, 0x80, b'a'];
    let mut archive_comment = b"raw\xff\0".to_vec();
    // A complete false EOCD inside the comment must not hide the real directory.
    archive_comment.extend_from_slice(&zip_fixture(&[], b"").bytes);
    archive_comment.extend_from_slice(b"tail");
    let fixture = zip_fixture(&[entry.clone()], &archive_comment);
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert_eq!(snapshot.entries[0].raw_extra_hex, hex(&entry.extra));
    assert_eq!(snapshot.entries[0].raw_comment_hex, hex(&entry.comment));
    assert_eq!(snapshot.comment_hex, hex(&archive_comment));
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn empty_zip_is_a_valid_empty_snapshot() {
    let fixture = zip_fixture(&[], b"empty archive");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert!(snapshot.entries.is_empty());
    assert_eq!(snapshot.compressed_size, 0);
    assert_eq!(snapshot.uncompressed_size, 0);
    assert_eq!(snapshot.comment_hex, hex(b"empty archive"));
}

#[test]
fn reinterpretation_preserves_snapshot_and_entry_identity_and_original_bytes() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"\x80.txt", b"one"),
            EntryFixture::stored(b"\x80.txt", b"two"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let mut policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::Cp866),
            recovery: false,
            representation: None,
        },
        ..FilenamePolicy::default()
    };
    policy.entries.insert(
        snapshot.entries[1].id,
        FilenameChoice {
            encoding: Some(FilenameEncoding::Windows1251),
            recovery: false,
            representation: None,
        },
    );
    let changed = reinterpret(&snapshot, &policy, &CancellationToken::new()).unwrap();
    assert_eq!(changed.id, snapshot.id);
    assert_eq!(changed.entries[0].id, snapshot.entries[0].id);
    assert_eq!(changed.entries[1].id, snapshot.entries[1].id);
    assert_eq!(changed.entries[0].name.display, "А.txt");
    assert_eq!(changed.entries[1].name.display, "Ђ.txt");
    assert_eq!(
        changed.entries[0].raw_name_hex,
        snapshot.entries[0].raw_name_hex
    );
    assert_eq!(changed.policy, policy);
    assert_eq!(preview(&changed, changed.entries[1].id).bytes, b"two");
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn cp850_names_are_resolved_before_placement_without_rewriting_source_or_payloads() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"r\x82sum\x82-\x9b.txt", &[0x80, 0xff, b'\n']),
            EntryFixture::stored(b"../\x9b.txt", b"must not escape"),
        ],
        b"unchanged comment",
    );
    let file = TempArchive::new(&fixture.bytes);
    let original = file.open();
    let policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::Cp850),
            recovery: false,
            ..FilenameChoice::default()
        },
        ..Default::default()
    };
    let cancel = CancellationToken::new();
    let resolved = reinterpret(&original, &policy, &cancel).unwrap();
    assert_eq!(resolved.entries[0].name.display, "résumé-ø.txt");
    assert_eq!(resolved.id, original.id);
    assert_eq!(resolved.metadata_revision, original.metadata_revision);
    assert_eq!(resolved.entries[0].id, original.entries[0].id);
    assert_eq!(
        resolved.entries[0].raw_name_hex,
        original.entries[0].raw_name_hex
    );
    let refused_destination = file.directory.join("rejected");
    assert!(matches!(
        extract_archive(
            &resolved,
            &ExtractionSelection::All,
            &refused_destination,
            &ExtractionLimits::default(),
            &cancel,
            &mut |_| {}
        ),
        Err(ArchiveError::UnsafeEntryPath { entry_id: 1, .. })
    ));
    assert!(!refused_destination.exists());
    let destination = file.directory.join("selected");
    let report = extract_archive(
        &resolved,
        &ExtractionSelection::Entries(vec![0]),
        &destination,
        &ExtractionLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(
        fs::read(destination.join("résumé-ø.txt")).unwrap(),
        [0x80, 0xff, b'\n']
    );
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn nonexistent_entry_ids_are_rejected_for_preview_and_filename_overrides() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"one", b"1")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let result = preview_entry(
        &snapshot,
        99,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    );
    assert_eq!(result.unwrap_err(), ArchiveError::EntryNotFound(99));
    let mut policy = FilenamePolicy::default();
    policy.entries.insert(99, FilenameChoice::default());
    assert!(reinterpret(&snapshot, &policy, &CancellationToken::new()).is_err());
    assert!(
        open_archive(
            &file.path,
            &policy,
            &ArchiveLimits::default(),
            &CancellationToken::new()
        )
        .is_err()
    );
}

#[test]
fn corrupt_stored_payload_fails_crc_without_modifying_the_source() {
    let mut fixture = zip_fixture(&[EntryFixture::stored(b"bad.txt", b"original")], b"");
    fixture.bytes[fixture.data_offsets[0]] ^= 0x20;
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let result = preview_entry(
        &snapshot,
        0,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    );
    assert!(matches!(result, Err(ArchiveError::InvalidArchive(_))));
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn truncated_deflate_payload_is_not_reported_as_verified() {
    let mut entry = EntryFixture::deflated(b"truncated.txt", &b"compressed data\n".repeat(1024));
    entry.compressed.truncate(entry.compressed.len() / 2);
    let fixture = zip_fixture(&[entry], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert!(
        preview_entry(
            &snapshot,
            0,
            &ArchiveLimits::default(),
            &CancellationToken::new()
        )
        .is_err()
    );
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn structural_extra_field_truncation_returns_no_partial_snapshot() {
    let first = EntryFixture::stored(b"good", b"one");
    let mut second = EntryFixture::stored(b"bad", b"two");
    second.extra = vec![0x01, 0x00, 0x10, 0x00, 1];
    let fixture = zip_fixture(&[first, second], b"");
    let file = TempArchive::new(&fixture.bytes);
    assert!(open_with_limits(&file.path, &ArchiveLimits::default()).is_err());
}

/// zipalign aligns the data of an Android package (APK, AAR) by padding a
/// local header's extra fields with zero bytes: whole empty records of ID 0,
/// and a tail of one to three bytes when the padding is not a multiple of
/// four. An APK built by Gradle carries both, up to page-sized padding.
fn zipaligned(name: &[u8], data: &[u8], padding: usize) -> EntryFixture {
    let mut entry = EntryFixture::stored(name, data);
    let mut extra = vec![0x55, 0x54, 0x05, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00];
    extra.resize(extra.len() + padding, 0);
    entry.local_extra = Some(extra);
    entry
}

#[test]
fn short_and_large_zip_header_rechecks_keep_the_same_evidence() {
    // Thirty fixed bytes, one name byte and nine timestamp bytes precede
    // the padding. Cover both sides of the short and chunked reads.
    for len in [255, 256, 257, 16_383, 16_384, 16_385] {
        let item = zipaligned(b"x", b"payload", len - 40);
        let expected = item
            .local_extra
            .as_ref()
            .unwrap()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let fixture = zip_fixture(&[item], b"");
        let file = TempArchive::new(&fixture.bytes);
        let snapshot = file.open();
        let entry = &snapshot.entries[0];
        assert_eq!(entry.raw_local_extra_hex, expected);
        assert_eq!(entry.raw_name_hex, "78");
        let read = preview(&snapshot, entry.id);
        assert_eq!(read.bytes, b"payload");
        assert!(read.crc32_verified);
    }
}

#[test]
fn zipalign_padding_after_the_local_extra_fields_is_not_damage() {
    let fixture = zip_fixture(
        &[
            zipaligned(b"lib/one.so", b"one", 1),
            zipaligned(b"lib/two.so", b"two", 2),
            zipaligned(b"lib/three.so", b"three", 3),
            zipaligned(b"lib/page.so", b"page", 4093),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert_eq!(snapshot.entries.len(), 4);
    for (entry, data) in snapshot
        .entries
        .iter()
        .zip([&b"one"[..], b"two", b"three", b"page"])
    {
        assert!(
            entry.name.diagnostics.is_empty(),
            "{}: {:?}",
            entry.name.display,
            entry.name.diagnostics
        );
        let shown = preview(&snapshot, entry.id);
        assert_eq!(shown.bytes, data);
        assert!(shown.crc32_verified);
    }
    let report = test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.verified, 4);
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

/// A rename rewrites the renamed record, whose padding would align nothing
/// at its new place: the saved copy leaves it out and keeps the other
/// fields. A record the edit does not touch is copied as it was.
#[test]
fn a_rename_in_a_zipaligned_archive_drops_the_padding() {
    let fixture = zip_fixture(
        &[
            zipaligned(b"lib/one.so", b"one", 3),
            zipaligned(b"lib/page.so", b"page", 4093),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let destination = file.directory.join("renamed.zip");
    save_test_rename(&snapshot, &destination).unwrap();
    let saved = open_with_limits(&destination, &ArchiveLimits::default()).unwrap();
    let names: Vec<_> = saved
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect();
    assert_eq!(names, ["lib/new-name.txt", "lib/page.so"]);
    for (entry, data) in saved.entries.iter().zip([&b"one"[..], b"page"]) {
        assert!(
            entry.name.diagnostics.is_empty(),
            "{:?}",
            entry.name.diagnostics
        );
        let shown = preview(&saved, entry.id);
        assert_eq!(shown.bytes, data);
        assert!(shown.crc32_verified);
    }
    let bytes = fs::read(&destination).unwrap();
    let renamed_extra = u16::from_le_bytes([bytes[28], bytes[29]]);
    assert_eq!(renamed_extra, 9, "only the extended timestamp is left");
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn a_short_tail_that_is_not_zero_padding_stays_damage() {
    let mut entry = zipaligned(b"lib/one.so", b"one", 0);
    entry
        .local_extra
        .as_mut()
        .unwrap()
        .extend_from_slice(&[0, 7]);
    let fixture = zip_fixture(&[entry], b"");
    let file = TempArchive::new(&fixture.bytes);
    let error = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap_err();
    assert!(
        error.to_string().contains("truncated extra-field header"),
        "{error}"
    );
}

#[test]
fn truncated_end_record_is_rejected_without_fallback_to_partial_data() {
    let mut fixture = zip_fixture(&[EntryFixture::stored(b"a", b"b")], b"comment");
    fixture.bytes.pop();
    let file = TempArchive::new(&fixture.bytes);
    assert!(open_with_limits(&file.path, &ArchiveLimits::default()).is_err());
}

#[test]
fn zip64_metadata_and_small_payloads_are_supported() {
    let fixture = zip64_fixture();
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert_eq!(snapshot.entries.len(), 1);
    assert_eq!(snapshot.entries[0].size, 19);
    assert_eq!(snapshot.entries[0].local_header_offset, 0);
    assert_eq!(preview(&snapshot, 0).bytes, b"small ZIP64 payload");
    assert_eq!(snapshot.capabilities().format.id, "zip64");
    assert!(snapshot.capabilities().supports(ArchiveCapability::Extract));
    assert!(
        snapshot
            .capabilities()
            .supports(ArchiveCapability::SaveCopy)
    );
}

#[test]
fn rewrite_zip64_as_a_verified_copy_with_a_recomputed_format() {
    let fixture = zip64_fixture();
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let removed = BTreeSet::new();
    let cancel = CancellationToken::new();
    let renamed = plan_zip_rename(
        &source,
        &removed,
        ZipRenameTarget::Entry(0),
        "new-name.txt",
        &cancel,
    )
    .unwrap();
    let destination = archive.directory.join("copy.zip");
    let saved = save_zip_edits(
        &source,
        ZipEdits {
            removed: &removed,
            renamed: &renamed,
            utf8: &Utf8Conversions::new(),
            archive_comment: None,
            new_folders: &NewFolders::new(),
            files: &NO_STAGED_FILES,
        },
        &destination,
        &StreamLimits::default(),
        &cancel,
    )
    .unwrap();
    let reopened = open_with_limits(&destination, &ArchiveLimits::default()).unwrap();
    assert_eq!(saved.snapshot.capabilities(), reopened.capabilities());
    assert_eq!(reopened.capabilities().format.id, "zip");
    assert_eq!(reopened.entries[0].name.display, "new-name.txt");
    assert_eq!(preview(&reopened, 0).bytes, b"small ZIP64 payload");
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
}

#[test]
fn central_zip64_sizes_can_identify_a_small_wide_descriptor() {
    for signed in [false, true] {
        let data = b"wide descriptor";
        let size = data.len() as u64;
        let mut entry = EntryFixture::stored(b"original", data);
        entry.descriptor = Some(signed);
        push16(&mut entry.extra, 1);
        push16(&mut entry.extra, 16);
        push64(&mut entry.extra, size);
        push64(&mut entry.extra, size);
        entry.local_extra = Some(Vec::new());
        let mut fixture = zip_fixture(&[entry], b"");
        let sizes = fixture.central_offset - 8;
        fixture.bytes.splice(
            sizes..sizes + 8,
            size.to_le_bytes().into_iter().chain(size.to_le_bytes()),
        );
        let central = fixture.central_offset + 8;
        fixture.bytes[central + 20..central + 28].fill(0xff);
        fixture.bytes[central + 6..central + 8].copy_from_slice(&45_u16.to_le_bytes());
        fixture.bytes[4..6].copy_from_slice(&45_u16.to_le_bytes());
        let eocd = fixture.eocd_offset + 8;
        fixture.bytes[eocd + 16..eocd + 20].copy_from_slice(&(central as u32).to_le_bytes());
        let archive = TempArchive::new(&fixture.bytes);
        let source = archive.open();
        let retained_descriptor = &fixture.bytes[fixture.data_offsets[0] + data.len()..central];

        let saved = save_test_rename(&source, &archive.directory.join("copy.zip")).unwrap();
        assert_eq!(saved.snapshot.capabilities().format.id, "zip64");
        let entry = &saved.snapshot.entries[0];
        let written = fs::read(saved.snapshot.path()).unwrap();
        let start = 30 + entry.name.display.len() + data.len();
        assert_eq!(
            &written[start..start + retained_descriptor.len()],
            retained_descriptor
        );
        assert_eq!(preview(&saved.snapshot, 0).bytes, data);
        assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
    }
}

#[test]
fn a_retained_comment_that_looks_like_a_locator_keeps_a_real_zip64_footer() {
    let mut fixture = zip64_fixture();
    let comment = b"PK\x06\x07raw comment tail";
    assert_eq!(comment.len(), 20);
    let central = fixture.central_headers[0];
    fixture.bytes[central + 32..central + 34].copy_from_slice(&20_u16.to_le_bytes());
    let original_zip64_end = fixture.eocd_offset - 76;
    fixture.bytes.splice(
        original_zip64_end..original_zip64_end,
        comment.iter().copied(),
    );
    let end = original_zip64_end + comment.len();
    fixture.bytes[end + 40..end + 48].copy_from_slice(&((end - central) as u64).to_le_bytes());
    fixture.bytes[end + 64..end + 72].copy_from_slice(&(end as u64).to_le_bytes());
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let destination = archive.directory.join("copy.zip");
    let saved = save_test_rename(&source, &destination).unwrap();
    assert_eq!(saved.snapshot.capabilities().format.id, "zip64");
    assert_eq!(saved.snapshot.entries[0].raw_comment_hex, hex(comment));
    assert_eq!(preview(&saved.snapshot, 0).bytes, b"small ZIP64 payload");
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
}

fn save_test_rename(
    source: &ArchiveSnapshot,
    destination: &Path,
) -> Result<SavedArchive, ArchiveError> {
    let removed = BTreeSet::new();
    let cancel = CancellationToken::new();
    let renamed = plan_rename(
        source,
        &removed,
        RenameTarget::Entry(0),
        "new-name.txt",
        &cancel,
    )?;
    save_archive(
        source,
        ArchiveEdits {
            removed: &removed,
            renamed: &renamed,
            utf8: &Utf8Conversions::new(),
            archive_comment: None,
            new_folders: &NewFolders::new(),
            files: &NO_STAGED_FILES,
        },
        SaveTarget::NewFile(destination),
        &StreamLimits::default(),
        &cancel,
    )
}

/// A saved or created ZIP is stamped once every handle that wrote it, or
/// opened it through the stage's name, is closed. Windows moves a file's
/// last write and change times when such a handle closes, so a stamp taken
/// before failed the next preview with `SourceChanged` whenever the system
/// clock ticked in between; the pause after the stamp makes it tick.
#[test]
fn a_published_zip_is_stamped_after_the_handles_that_wrote_it_close() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"notes.txt", b"calm water")], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let destination = archive.directory.join("saved.zip");
    provider::pause_after_next_publication_stamp(Duration::from_millis(50));
    let saved = save_test_rename(&source, &destination).unwrap();
    assert_eq!(preview(&saved.snapshot, 0).bytes, b"calm water");

    let input = archive.directory.join("input/notes.txt");
    fs::create_dir(input.parent().unwrap()).unwrap();
    fs::write(&input, b"calm water").unwrap();
    let cancel = CancellationToken::new();
    let plan = plan_new_archive_inputs(&[input], &InputLimits::default(), &cancel).unwrap();
    provider::pause_after_next_publication_stamp(Duration::from_millis(50));
    let created = create_archive(
        &plan,
        &archive.directory.join("created.zip"),
        &CreateOptions::default(),
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(preview(&created.snapshot, 0).bytes, b"calm water");
}

#[test]
fn local_only_zip64_fields_survive_a_copy_and_disappear_when_the_entry_is_deleted() {
    let mut entry = EntryFixture::stored(b"local64.txt", b"data");
    let mut extra = Vec::new();
    push16(&mut extra, 0x0001);
    push16(&mut extra, 16);
    push64(&mut extra, 4);
    push64(&mut extra, 4);
    entry.local_extra = Some(extra);
    let other = EntryFixture::stored(b"classic.txt", b"keep this");
    let mut fixture = zip_fixture(&[entry, other], b"");
    fixture.bytes[4..6].copy_from_slice(&45_u16.to_le_bytes());
    fixture.bytes[18..26].fill(0xff);
    let central = fixture.central_headers[0];
    fixture.bytes[central + 6..central + 8].copy_from_slice(&45_u16.to_le_bytes());
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert_eq!(snapshot.capabilities().format.id, "zip64");
    assert!(
        snapshot
            .capabilities()
            .supports(ArchiveCapability::SaveCopy)
    );
    assert_eq!(preview(&snapshot, 0).bytes, b"data");

    let cancel = CancellationToken::new();
    let limits = StreamLimits::default();
    let destination = file.directory.join("edited.zip");
    let retained = save_without_entries(
        &snapshot,
        &BTreeSet::from([1]),
        &destination,
        &limits,
        &cancel,
    )
    .unwrap();
    assert_eq!(retained.snapshot.capabilities().format.id, "zip64");
    assert_eq!(preview(&retained.snapshot, 0).bytes, b"data");
    assert_eq!(
        retained.snapshot.entries[0].raw_local_extra_hex,
        snapshot.entries[0].raw_local_extra_hex
    );

    let removed = save_without_entries(
        &snapshot,
        &BTreeSet::from([0]),
        &file.directory.join("classic.zip"),
        &limits,
        &cancel,
    )
    .expect("removing the local-only ZIP64 record keeps a valid classic record");
    assert_eq!(removed.snapshot.entries.len(), 1);
    assert_eq!(preview(&removed.snapshot, 0).bytes, b"keep this");
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[cfg(unix)]
#[test]
fn a_sparse_zip64_larger_than_four_gib_is_browsed_with_bounded_metadata_reads() {
    let fixture = zip64_fixture();
    let central_offset = (1_u64 << 32) + 128;
    let file = TempArchive::new(&fixture.bytes[..fixture.central_offset]);
    let mut tail = fixture.bytes[fixture.central_offset..].to_vec();
    let zip64_offset = fixture.eocd_offset - 20 - 56 - fixture.central_offset;
    tail[zip64_offset + 48..zip64_offset + 56].copy_from_slice(&central_offset.to_le_bytes());
    let locator_offset = zip64_offset + 56;
    tail[locator_offset + 8..locator_offset + 16]
        .copy_from_slice(&(central_offset + zip64_offset as u64).to_le_bytes());
    let length = central_offset + tail.len() as u64;
    let mut writer = OpenOptions::new().write(true).open(&file.path).unwrap();
    writer.set_len(length).unwrap();
    writer.seek(SeekFrom::Start(central_offset)).unwrap();
    writer.write_all(&tail).unwrap();
    drop(writer);
    let limits = ArchiveLimits {
        max_read_bytes: 1024 * 1024,
        ..ArchiveLimits::default()
    };
    let snapshot = open_with_limits(&file.path, &limits).unwrap();
    assert_eq!(snapshot.entries.len(), 1);
    let result = preview_entry(&snapshot, 0, &limits, &CancellationToken::new()).unwrap();
    assert_eq!(result.bytes, b"small ZIP64 payload");
    assert_eq!(fs::metadata(&file.path).unwrap().len(), length);
}

#[test]
fn zip64_extensible_record_size_is_bounded_before_dependency_parsing() {
    let mut fixture = zip64_fixture();
    let zip64_offset = fixture.eocd_offset - 20 - 56;
    fixture.bytes[zip64_offset + 4..zip64_offset + 12].copy_from_slice(&u64::MAX.to_le_bytes());
    let file = TempArchive::new(&fixture.bytes);
    assert!(open_with_limits(&file.path, &ArchiveLimits::default()).is_err());
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn impossible_central_directory_counts_and_ranges_are_rejected() {
    let base = zip_fixture(&[EntryFixture::stored(b"a", b"b")], b"");
    let mut excessive_count = base.bytes.clone();
    excessive_count[base.eocd_offset + 8..base.eocd_offset + 12]
        .copy_from_slice(&[0xfe, 0xff, 0xfe, 0xff]);
    let count_file = TempArchive::new(&excessive_count);
    assert!(open_with_limits(&count_file.path, &ArchiveLimits::default()).is_err());
    let mut out_of_file = base.bytes;
    out_of_file[base.eocd_offset + 16..base.eocd_offset + 20]
        .copy_from_slice(&0xffff_fffe_u32.to_le_bytes());
    let range_file = TempArchive::new(&out_of_file);
    assert!(open_with_limits(&range_file.path, &ArchiveLimits::default()).is_err());
}

#[test]
fn metadata_count_read_and_time_limits_are_enforced() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"metadata.txt", b"payload")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let limits = [
        ArchiveLimits {
            max_entries: 0,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_central_directory_bytes: 1,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_metadata_bytes: 0,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_read_bytes: 1,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            operation_timeout: Duration::ZERO,
            ..ArchiveLimits::default()
        },
    ];
    for limits in limits {
        let error = open_with_limits(&file.path, &limits).unwrap_err();
        assert!(
            matches!(error, ArchiveError::LimitExceeded(_)),
            "{limits:?}: {error}"
        );
    }
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn preview_limits_reject_large_declared_or_compressed_entries() {
    let mut entry = EntryFixture::stored(b"large.txt", b"x");
    entry.declared_size = Some(256 * 1024 + 1);
    let fixture = zip_fixture(&[entry], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert!(matches!(
        preview_entry(
            &snapshot,
            0,
            &ArchiveLimits::default(),
            &CancellationToken::new()
        ),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let small = zip_fixture(&[EntryFixture::stored(b"small", b"data")], b"");
    let small_file = TempArchive::new(&small.bytes);
    let small_snapshot = small_file.open();
    for limits in [
        ArchiveLimits {
            max_preview_bytes: 0,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_preview_compressed_bytes: 0,
            ..ArchiveLimits::default()
        },
    ] {
        assert!(matches!(
            preview_entry(&small_snapshot, 0, &limits, &CancellationToken::new()),
            Err(ArchiveError::LimitExceeded(_))
        ));
    }
}

#[test]
fn cancellation_reaches_open_reinterpret_and_preview_without_source_changes() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"file", b"data")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let token = CancellationToken::new();
    token.clone().cancel();
    assert!(token.is_cancelled());
    assert_eq!(
        open_archive(
            &file.path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &token
        )
        .unwrap_err(),
        ArchiveError::Cancelled
    );
    assert_eq!(
        reinterpret(&snapshot, &FilenamePolicy::default(), &token).unwrap_err(),
        ArchiveError::Cancelled
    );
    assert_eq!(
        preview_entry(&snapshot, 0, &ArchiveLimits::default(), &token).unwrap_err(),
        ArchiveError::Cancelled
    );
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn same_bytes_and_timestamp_at_a_replaced_path_do_not_reuse_a_snapshot() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"file", b"data")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let original_modified = fs::metadata(&file.path).unwrap().modified().unwrap();
    let moved = file.directory.join("original.zip");
    fs::rename(&file.path, &moved).unwrap();
    fs::write(&file.path, &fixture.bytes).unwrap();
    File::options()
        .write(true)
        .open(&file.path)
        .unwrap()
        .set_times(FileTimes::new().set_modified(original_modified))
        .unwrap();
    assert_eq!(
        preview_entry(
            &snapshot,
            0,
            &ArchiveLimits::default(),
            &CancellationToken::new()
        )
        .unwrap_err(),
        ArchiveError::SourceChanged
    );
    assert_eq!(fs::read(&moved).unwrap(), fixture.bytes);
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn changed_central_metadata_with_restored_timestamp_invalidates_the_snapshot() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"original.txt", b"data")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let original_modified = fs::metadata(&file.path).unwrap().modified().unwrap();
    let mut writer = OpenOptions::new().write(true).open(&file.path).unwrap();
    writer
        .seek(SeekFrom::Start((fixture.central_headers[0] + 46) as u64))
        .unwrap();
    writer.write_all(b"O").unwrap();
    writer
        .set_times(FileTimes::new().set_modified(original_modified))
        .unwrap();
    drop(writer);
    assert_eq!(
        preview_entry(
            &snapshot,
            0,
            &ArchiveLimits::default(),
            &CancellationToken::new()
        )
        .unwrap_err(),
        ArchiveError::SourceChanged
    );
}

/// macOS records in an extended attribute that Launch Services handed a
/// file to ArcForge, and on the macOS 15 runners that write landed up to
/// 13 ms after the open had returned. The snapshot takes that record, with
/// the directory reading the same: preview, test, extraction and a save
/// still work.
#[cfg(target_os = "macos")]
#[test]
fn launch_services_record_just_after_the_open_keeps_the_snapshot() {
    let fixture = zip_fixture(
        &[EntryFixture::stored(b"notes.txt", b"calm water")],
        b"note",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    source::record_open(&file.path);
    assert_eq!(preview(&snapshot, 0).bytes, b"calm water");
    let cancel = CancellationToken::new();
    snapshot
        .session
        .verify_metadata(&ArchiveLimits::default(), &cancel)
        .unwrap();
    test_archive(
        &snapshot,
        &BTreeSet::from([0]),
        IntegrityMode::Sha256,
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    source::record_open(&file.path);
    let mut stream = begin_stream(&snapshot, &StreamLimits::default(), &cancel).unwrap();
    let mut sink = CountingSink::default();
    stream.copy_entry(0, &mut sink, &mut |_| {}).unwrap();
    stream.finish().unwrap();
    let saved = save_test_rename(&snapshot, &file.directory.join("saved.zip")).unwrap();
    assert_eq!(preview(&saved.snapshot, 0).bytes, b"calm water");
}

/// A change of status just after the open that is not Launch Services'
/// record of it is a change of the file: of the permissions on every
/// system, and on macOS of another attribute, or a last-used date older
/// than the open.
#[test]
fn a_status_change_just_after_the_open_without_a_record_of_it_is_a_change() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"notes.txt", b"calm water")], b"");
    type Change = fn(&Path);
    let changes: Vec<(&str, Change)> = vec![
        ("permissions", source::touch_status),
        #[cfg(target_os = "macos")]
        ("another attribute", |path| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            rustix::fs::lsetxattr(
                path,
                "com.example.arcforge-test",
                b"mark",
                rustix::fs::XattrFlags::empty(),
            )
            .unwrap();
        }),
        #[cfg(target_os = "macos")]
        ("old date", |path| {
            let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
            source::record_open_at(path, old);
        }),
    ];
    for (how, change) in changes {
        let file = TempArchive::new(&fixture.bytes);
        let snapshot = file.open();
        change(&file.path);
        assert_eq!(
            snapshot
                .session
                .verify_metadata(&ArchiveLimits::default(), &CancellationToken::new()),
            Err(ArchiveError::SourceChanged),
            "{how}"
        );
    }
}

/// A payload rewritten in place just after the open, with the length and
/// modification time put back, and Launch Services' record of the open
/// written over it, is not taken without notice: the entry's CRC finds it.
#[cfg(target_os = "macos")]
#[test]
fn a_payload_rewritten_with_its_old_time_just_after_the_open_fails_its_crc() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"notes.txt", b"calm water")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let modified = fs::metadata(&file.path).unwrap().modified().unwrap();
    let data = fixture
        .bytes
        .windows(10)
        .position(|w| w == b"calm water")
        .unwrap();
    let mut writer = OpenOptions::new().write(true).open(&file.path).unwrap();
    writer.seek(SeekFrom::Start(data as u64)).unwrap();
    writer.write_all(b"C").unwrap();
    writer
        .set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    drop(writer);
    source::record_open(&file.path);
    let error = preview_entry(
        &snapshot,
        0,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap_err();
    assert!(
        matches!(&error, ArchiveError::InvalidArchive(message) if message.contains("checksum")),
        "{error:?}"
    );
}

/// The ZIP session's check of the metadata, with default limits.
#[cfg(target_os = "macos")]
fn verify(snapshot: &ArchiveSnapshot) -> Result<(), ArchiveError> {
    snapshot
        .session
        .verify_metadata(&ArchiveLimits::default(), &CancellationToken::new())
}

/// Launch Services' record of an open is taken only within a second of the
/// open's start: a first record later than that, such as of another
/// application's open long after ArcForge's, and a second record after one
/// was taken, are changes of the file.
#[cfg(target_os = "macos")]
#[test]
fn a_record_more_than_a_second_after_the_open_is_a_change() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"notes.txt", b"calm water")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    source::record_open(&file.path);
    assert_eq!(verify(&snapshot), Ok(()));
    std::thread::sleep(Duration::from_millis(1_200));
    source::record_open(&file.path);
    assert_eq!(verify(&snapshot), Err(ArchiveError::SourceChanged));

    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    std::thread::sleep(Duration::from_millis(1_200));
    source::record_open(&file.path);
    assert_eq!(verify(&snapshot), Err(ArchiveError::SourceChanged));
}

/// When the system asks ArcForge to open the file a snapshot was opened
/// from again, such as from Finder while the window shows it, Launch
/// Services' record of that open is no change of the snapshot either, so
/// it can still be read and saved. A request that names another file
/// changes nothing.
#[cfg(target_os = "macos")]
#[test]
fn a_system_open_of_the_same_file_takes_its_record() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"notes.txt", b"calm water")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let other = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    std::thread::sleep(Duration::from_millis(1_200));
    snapshot.note_system_open(&other.path);
    source::record_open(&file.path);
    assert_eq!(verify(&snapshot), Err(ArchiveError::SourceChanged));

    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    std::thread::sleep(Duration::from_millis(1_200));
    snapshot.note_system_open(&file.path);
    source::record_open(&file.path);
    assert_eq!(verify(&snapshot), Ok(()));
    assert_eq!(preview(&snapshot, 0).bytes, b"calm water");
    let saved = save_test_rename(&snapshot, &file.directory.join("saved.zip")).unwrap();
    assert_eq!(preview(&saved.snapshot, 0).bytes, b"calm water");
}

/// A snapshot whose stamps were kept outside an open, such as the copy a
/// save wrote, takes no record of Launch Services, also after the system
/// asks to open its file again.
#[cfg(target_os = "macos")]
#[test]
fn a_saved_copy_takes_no_record() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"notes.txt", b"calm water")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let path = file.directory.join("saved.zip");
    let saved = save_test_rename(&snapshot, &path).unwrap();
    source::record_open(&path);
    assert_eq!(verify(&saved.snapshot), Err(ArchiveError::SourceChanged));

    let saved = save_test_rename(&snapshot, &file.directory.join("again.zip")).unwrap();
    saved
        .snapshot
        .note_system_open(&file.directory.join("again.zip"));
    source::record_open(&file.directory.join("again.zip"));
    assert_eq!(verify(&saved.snapshot), Err(ArchiveError::SourceChanged));
}

/// A record of the open does not hide a central directory rewritten with
/// the old length and modification time: the directory check finds it in
/// an open stream and in a check of the metadata.
#[cfg(target_os = "macos")]
#[test]
fn a_directory_rewritten_under_a_record_is_a_change() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"original.txt", b"data")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let cancel = CancellationToken::new();
    let mut stream = begin_stream(&snapshot, &StreamLimits::default(), &cancel).unwrap();
    let modified = fs::metadata(&file.path).unwrap().modified().unwrap();
    let mut writer = OpenOptions::new().write(true).open(&file.path).unwrap();
    writer
        .seek(SeekFrom::Start((fixture.central_headers[0] + 46) as u64))
        .unwrap();
    writer.write_all(b"O").unwrap();
    writer
        .set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    drop(writer);
    source::record_open(&file.path);
    let mut sink = CountingSink::default();
    assert_eq!(
        stream.copy_entry(0, &mut sink, &mut |_| {}).unwrap_err(),
        ArchiveError::SourceChanged
    );
    assert_eq!(verify(&snapshot), Err(ArchiveError::SourceChanged));
}

/// The directory check after a record reads the directory under the
/// operation's read limit. A limit too small for it leaves the change a
/// change, not an exceeded limit.
#[cfg(target_os = "macos")]
#[test]
fn a_record_under_a_tight_read_limit_is_a_change_not_a_limit() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"notes.txt", b"calm water")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    source::record_open(&file.path);
    let limits = ArchiveLimits {
        max_read_bytes: 1,
        ..ArchiveLimits::default()
    };
    assert_eq!(
        snapshot
            .session
            .verify_metadata(&limits, &CancellationToken::new()),
        Err(ArchiveError::SourceChanged)
    );
}

#[test]
fn source_truncation_invalidates_the_snapshot() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"file", b"data")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    File::options()
        .write(true)
        .open(&file.path)
        .unwrap()
        .set_len(1)
        .unwrap();
    assert_eq!(
        preview_entry(
            &snapshot,
            0,
            &ArchiveLimits::default(),
            &CancellationToken::new()
        )
        .unwrap_err(),
        ArchiveError::SourceChanged
    );
}

#[test]
fn local_name_disagreement_is_visible_in_listing_but_blocks_preview() {
    let mut entry = EntryFixture::stored(b"central.txt", b"data");
    entry.local_name = Some(b"another.txt".to_vec());
    let fixture = zip_fixture(&[entry], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert_eq!(snapshot.entries[0].name.display, "central.txt");
    assert!(matches!(
        preview_entry(
            &snapshot,
            0,
            &ArchiveLimits::default(),
            &CancellationToken::new()
        ),
        Err(ArchiveError::InvalidArchive(_))
    ));
    assert_eq!(snapshot.entries[0].name.display, "central.txt");
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn unsupported_compression_and_encryption_remain_listed_but_cannot_be_previewed() {
    let mut encrypted = EntryFixture::stored(b"encrypted", b"not actually encrypted");
    encrypted.flags = 0x41;
    let mut unsupported = EntryFixture::stored(b"jpeg", b"not actually a picture");
    unsupported.method = 96;
    let fixture = zip_fixture(&[encrypted, unsupported], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert!(snapshot.entries[0].encrypted);
    assert_eq!(snapshot.entries[1].compression_method, 96);
    for entry in &snapshot.entries {
        assert!(matches!(
            preview_entry(
                &snapshot,
                entry.id,
                &ArchiveLimits::default(),
                &CancellationToken::new()
            ),
            Err(ArchiveError::Unsupported(_))
        ));
    }
}

#[test]
fn signed_and_unsigned_data_descriptors_are_checked_for_selected_entries() {
    for signature in [false, true] {
        let mut entry = EntryFixture::deflated(b"descriptor.txt", b"descriptor payload");
        entry.descriptor = Some(signature);
        let fixture = zip_fixture(&[entry], b"");
        let file = TempArchive::new(&fixture.bytes);
        let snapshot = file.open();
        assert_eq!(preview(&snapshot, 0).bytes, b"descriptor payload");
        let mut corrupt = fixture.bytes;
        let crc_offset = fixture.descriptor_offsets[0].unwrap() + if signature { 4 } else { 0 };
        corrupt[crc_offset] ^= 1;
        let corrupt_file = TempArchive::new(&corrupt);
        let corrupt_snapshot = corrupt_file.open();
        assert!(
            preview_entry(
                &corrupt_snapshot,
                0,
                &ArchiveLimits::default(),
                &CancellationToken::new()
            )
            .is_err()
        );
    }
}

#[test]
fn snapshots_cancellation_and_errors_can_cross_worker_threads() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<ArchiveSnapshot>();
    assert_send_sync::<ArchiveError>();
    assert_send_sync::<CancellationToken>();
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"one", &vec![1; 8192]),
            EntryFixture::stored(b"two", &vec![2; 8192]),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let first_snapshot = snapshot.clone();
    let first = std::thread::spawn(move || preview(&first_snapshot, 0));
    let second = std::thread::spawn(move || preview(&snapshot, 1));
    assert_eq!(first.join().unwrap().bytes, vec![1; 8192]);
    assert_eq!(second.join().unwrap().bytes, vec![2; 8192]);
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn explicit_recovery_allows_preview_of_conflicting_unicode_declarations() {
    let mut entry = EntryFixture::stored(b"original.txt", b"selected payload");
    entry.flags = 1 << 11;
    entry.extra = unicode_path(&entry.name, "different.txt");
    let fixture = zip_fixture(&[entry], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert_eq!(snapshot.entries[0].name.state, NameState::Conflict);
    assert!(matches!(
        preview_entry(
            &snapshot,
            0,
            &ArchiveLimits::default(),
            &CancellationToken::new()
        ),
        Err(ArchiveError::InvalidArchive(_))
    ));
    let policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::Cp437),
            recovery: true,
            representation: None,
        },
        ..FilenamePolicy::default()
    };
    let recovered = reinterpret(&snapshot, &policy, &CancellationToken::new()).unwrap();
    assert_eq!(recovered.id, snapshot.id);
    assert_eq!(recovered.entries[0].id, snapshot.entries[0].id);
    assert_eq!(recovered.entries[0].name.display, "original.txt");
    assert_eq!(recovered.entries[0].name.state, NameState::Resolved);
    assert_eq!(preview(&recovered, 0).bytes, b"selected payload");
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn metadata_revision_is_reproducible_but_snapshot_identity_is_per_open() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"name.txt", b"payload")], b"comment");
    let file = TempArchive::new(&fixture.bytes);
    let first = file.open();
    let second = file.open();
    assert_ne!(first.id, second.id);
    assert_eq!(first.metadata_revision, second.metadata_revision);
    assert_eq!(first.metadata_revision.len(), 64);
    let policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::Cp866),
            recovery: false,
            representation: None,
        },
        ..FilenamePolicy::default()
    };
    let interpreted = reinterpret(&first, &policy, &CancellationToken::new()).unwrap();
    assert_eq!(interpreted.id, first.id);
    assert_eq!(interpreted.metadata_revision, first.metadata_revision);
    let mut changed = fixture.bytes.clone();
    changed[fixture.central_headers[0] + 46] = b'N';
    let changed_file = TempArchive::new(&changed);
    assert_ne!(
        changed_file.open().metadata_revision,
        first.metadata_revision
    );
}

#[test]
fn actual_deflate_expansion_past_declared_size_never_returns_a_partial_preview() {
    let mut entry = EntryFixture::deflated(b"understated.txt", &b"expanded payload\n".repeat(1024));
    entry.declared_size = Some(8);
    let fixture = zip_fixture(&[entry], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert_eq!(snapshot.entries[0].size, 8);
    let limits = ArchiveLimits {
        max_preview_bytes: 16,
        ..ArchiveLimits::default()
    };
    assert!(matches!(
        preview_entry(&snapshot, 0, &limits, &CancellationToken::new()),
        Err(ArchiveError::InvalidArchive(_))
    ));
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn zip64_allocation_headers_are_validated_after_copy_and_frozen_during_discovery() {
    use super::provider::OpenTestStage;
    for stage in [OpenTestStage::BeforeFreeze, OpenTestStage::BeforeDiscovery] {
        let fixture = zip64_fixture();
        let file = TempArchive::new(&fixture.bytes);
        let modified = fs::metadata(&file.path).unwrap().modified().unwrap();
        let record_size_offset = (fixture.eocd_offset - 20 - 56 + 4) as u64;
        let mutation = |current_stage: OpenTestStage, path: &Path| {
            if current_stage != stage {
                return;
            }
            let mut source = OpenOptions::new().write(true).open(path).unwrap();
            source.seek(SeekFrom::Start(record_size_offset)).unwrap();
            source.write_all(&u64::MAX.to_le_bytes()).unwrap();
            // Force byte-level checks instead of an mtime-only failure.
            source
                .set_times(FileTimes::new().set_modified(modified))
                .unwrap();
        };
        let result = super::provider::open_archive_with_metadata_hook(
            &file.path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
            &mutation,
        );
        match stage {
            OpenTestStage::BeforeFreeze => {
                assert!(matches!(result, Err(ArchiveError::LimitExceeded(_))));
            }
            OpenTestStage::BeforeDiscovery => {
                assert!(matches!(result, Err(ArchiveError::SourceChanged)));
            }
        }
        let after = fs::read(&file.path).unwrap();
        assert_eq!(after.len(), fixture.bytes.len());
        assert_eq!(
            &after[record_size_offset as usize..record_size_offset as usize + 8],
            &u64::MAX.to_le_bytes()
        );
    }
}

#[test]
fn redirected_zip64_locator_cannot_allocate_an_unchecked_extensible_sector() {
    use super::provider::OpenTestStage;
    for stage in [OpenTestStage::BeforeFreeze, OpenTestStage::BeforeDiscovery] {
        let mut fixture = zip64_fixture_with_payload(&vec![0; 70 * 1024]);
        let locator_offset = fixture.eocd_offset - 20;
        let real_zip64_offset = locator_offset - 56;
        let directory = fixture.bytes[fixture.central_offset..real_zip64_offset].to_vec();
        let alternate_directory_offset = fixture.data_offsets[0];
        let alternate_end_offset = alternate_directory_offset + directory.len();
        let record_size = (locator_offset - alternate_end_offset - 12) as u64;
        // The alternative passes zip 9.10.1's physical length, disk and minimum
        // directory-size checks BEFORE read_extensible_data_sector allocates.
        assert!(record_size - 44 > 64 * 1024);
        assert_eq!(
            alternate_end_offset as u64 + 12 + record_size,
            locator_offset as u64
        );
        assert!(alternate_end_offset >= alternate_directory_offset + 46);
        fixture.bytes[alternate_directory_offset..alternate_end_offset].copy_from_slice(&directory);
        let mut alternate_end = Vec::new();
        push32(&mut alternate_end, 0x0606_4b50);
        push64(&mut alternate_end, record_size);
        push16(&mut alternate_end, 45);
        push16(&mut alternate_end, 45);
        push32(&mut alternate_end, 0);
        push32(&mut alternate_end, 0);
        push64(&mut alternate_end, 1);
        push64(&mut alternate_end, 1);
        push64(&mut alternate_end, directory.len() as u64);
        push64(&mut alternate_end, alternate_directory_offset as u64);
        assert_eq!(alternate_end.len(), 56);
        fixture.bytes[alternate_end_offset..alternate_end_offset + 56]
            .copy_from_slice(&alternate_end);
        let file = TempArchive::new(&fixture.bytes);
        // Initially the normal, small EOCD64 is selected; no payload CRC is
        // claimed by listing the deliberately adversarial payload bytes.
        assert_eq!(file.open().entries.len(), 1);
        let modified = fs::metadata(&file.path).unwrap().modified().unwrap();
        let mutation = |current_stage: OpenTestStage, path: &Path| {
            if current_stage != stage {
                return;
            }
            let mut source = OpenOptions::new().write(true).open(path).unwrap();
            source
                .seek(SeekFrom::Start((locator_offset + 8) as u64))
                .unwrap();
            source
                .write_all(&(alternate_end_offset as u64).to_le_bytes())
                .unwrap();
            source
                .set_times(FileTimes::new().set_modified(modified))
                .unwrap();
        };
        let result = super::provider::open_archive_with_metadata_hook(
            &file.path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
            &mutation,
        );
        match stage {
            OpenTestStage::BeforeFreeze => {
                assert!(matches!(
                    result,
                    Err(ArchiveError::InvalidArchive(_) | ArchiveError::LimitExceeded(_))
                ));
            }
            OpenTestStage::BeforeDiscovery => {
                assert!(matches!(result, Err(ArchiveError::SourceChanged)));
            }
        }
        let after = fs::read(&file.path).unwrap();
        assert_eq!(after.len(), fixture.bytes.len());
        assert_eq!(
            &after[locator_offset + 8..locator_offset + 16],
            &(alternate_end_offset as u64).to_le_bytes()
        );
    }
}

#[derive(Default)]
struct CountingSink {
    written: u64,
    largest_chunk: usize,
    crc: crc32fast::Hasher,
}

impl Write for CountingSink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.written += bytes.len() as u64;
        self.largest_chunk = self.largest_chunk.max(bytes.len());
        self.crc.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        panic!("the provider must leave destination flushing to its caller")
    }
}

#[test]
fn streaming_deflate_hint_runs_in_normal_extraction_only() {
    let names = (0..128)
        .map(|i| format!("item-{i}.txt"))
        .collect::<Vec<_>>();
    let records = names
        .iter()
        .map(|name| EntryFixture::deflated(name.as_bytes(), &name.repeat(650).into_bytes()))
        .collect::<Vec<_>>();
    let fixture = zip_fixture(&records, b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    for unlimited in [true, false] {
        let destination = file
            .directory
            .join(if unlimited { "normal" } else { "limited" });
        let mut limits = ExtractionLimits::default();
        if !unlimited {
            limits.stream.operation_timeout = Duration::from_secs(180);
        }
        provider::DEFLATE_HITS.set(Some(0));
        let report = extract_archive(
            &snapshot,
            &ExtractionSelection::All,
            &destination,
            &limits,
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        let hits = provider::DEFLATE_HITS.take().unwrap();
        assert_eq!(report.status, ExtractionStatus::Completed);
        for name in &names {
            assert_eq!(
                fs::read(destination.join(name)).unwrap(),
                name.repeat(650).as_bytes()
            );
        }
        assert_eq!(
            hits > 0,
            unlimited,
            "{hits} entries used a prepared payload"
        );
    }
}

#[test]
fn streaming_deflate_hint_keeps_partial_writes_and_progress_on_cancel() {
    struct ShortSink(Vec<u8>);
    impl Write for ShortSink {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            let n = 17.min(data.len());
            self.0.extend_from_slice(&data[..n]);
            Ok(n)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            panic!("unexpected flush")
        }
    }
    let bytes = b"small enough to prepare".repeat(1200);
    let fixture = zip_fixture(&[EntryFixture::deflated(b"member", &bytes)], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let cancel = CancellationToken::new();
    let mut stream = begin_stream(&snapshot, &StreamLimits::user_started(), &cancel).unwrap();
    stream.preflight_entries(&mut [0].into_iter()).unwrap();
    provider::DEFLATE_HITS.set(Some(0));
    stream.prepare_entry(0);
    let mut sink = ShortSink(Vec::new());
    let mut progress = Vec::new();
    let error = stream
        .copy_entry(0, &mut sink, &mut |event| {
            progress.push(event.entry_bytes_written);
            if event.entry_bytes_written >= 17 {
                cancel.cancel();
            }
        })
        .unwrap_err();
    assert_eq!(provider::DEFLATE_HITS.take(), Some(1));
    assert_eq!(error, ArchiveError::Cancelled);
    assert_eq!(sink.0, &bytes[..17]);
    assert_eq!(progress, [0, 17]);
    assert_eq!(stream.totals().bytes_written, 17);
    assert_eq!(stream.totals().entries, 0);
    assert_eq!(stream.finish().unwrap_err(), ArchiveError::Cancelled);
}

#[test]
fn streaming_deflate_hint_does_no_work_after_failure_or_with_a_deadline() {
    let member = b"streamed content\n".repeat(900);
    let fixture = zip_fixture(&[EntryFixture::deflated(b"member", &member)], b"");
    for deadline in [false, true] {
        let file = TempArchive::new(&fixture.bytes);
        let snapshot = file.open();
        let mut limits = StreamLimits::user_started();
        if deadline {
            limits.operation_timeout = std::time::Duration::from_secs(60);
        }
        let cancel = CancellationToken::new();
        let mut stream = begin_stream(&snapshot, &limits, &cancel).unwrap();
        stream.preflight_entries(&mut [0].into_iter()).unwrap();
        if !deadline {
            assert!(
                stream
                    .copy_entry(12345, &mut std::io::sink(), &mut |_| {})
                    .is_err()
            );
        }
        let before = stream.totals();
        stream.prepare_entry(0);
        let after = stream.totals();
        assert_eq!(before.bytes_read, after.bytes_read, "deadline: {deadline}");
        assert_eq!(before.bytes_written, after.bytes_written);
        if deadline {
            let mut output = Vec::new();
            stream.copy_entry(0, &mut output, &mut |_| {}).unwrap();
            assert_eq!(output, member);
        }
        drop(stream);
        assert!(!cancel.is_cancelled());
    }
}

#[test]
fn streaming_deflate_hint_never_replaces_a_new_read_of_the_source() {
    use std::io::{Seek, SeekFrom};
    let data = b"bounded read-ahead\n".repeat(900);
    let fixture = zip_fixture(&[EntryFixture::deflated(b"member", &data)], b"");
    for bounded in [false, true] {
        let file = TempArchive::new(&fixture.bytes);
        let snapshot = file.open();
        let limits = if bounded {
            StreamLimits::default()
        } else {
            StreamLimits::user_started()
        };
        let mut stream = begin_stream(&snapshot, &limits, &CancellationToken::new()).unwrap();
        stream.preflight_entries(&mut [0].into_iter()).unwrap();
        let before = stream.totals();
        stream.prepare_entry(0);
        let after = stream.totals();
        assert_eq!(before.bytes_written, after.bytes_written);
        if bounded {
            assert_eq!(before.bytes_read, after.bytes_read);
        }
        let mut change = std::fs::OpenOptions::new()
            .write(true)
            .open(&file.path)
            .unwrap();
        change
            .seek(SeekFrom::Start(fixture.data_offsets[0] as u64))
            .unwrap();
        change.write_all(&[0x07]).unwrap();
        drop(change);
        let mut sink = Vec::new();
        assert!(stream.copy_entry(0, &mut sink, &mut |_| {}).is_err());
        assert_ne!(sink, data);
    }
}

#[test]
fn streaming_large_stored_and_deflate_entries_uses_bounded_sink_chunks() {
    let data = b"streamed payload\n".repeat(40_000);
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"stored", &data),
            EntryFixture::deflated(b"deflated", &data),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert!(snapshot.entries[0].size > ArchiveLimits::default().max_preview_bytes);
    let mut stream = begin_stream(
        &snapshot,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let mut last_progress = None;
    for id in [0, 1] {
        let mut sink = CountingSink::default();
        let result = stream
            .copy_entry(id, &mut sink, &mut |event| last_progress = Some(event))
            .unwrap();
        assert_eq!(result.bytes_written, data.len() as u64);
        assert!(result.crc32_verified);
        assert_eq!(sink.written, data.len() as u64);
        assert_eq!(sink.crc.finalize(), crc32fast::hash(&data));
        assert!(sink.largest_chunk <= 64 * 1024);
    }
    let totals = stream.finish().unwrap();
    assert_eq!(totals.entries, 2);
    assert_eq!(totals.bytes_written, data.len() as u64 * 2);
    assert!(totals.bytes_read > snapshot.compressed_size);
    assert_eq!(
        last_progress.unwrap().total_bytes_written,
        totals.bytes_written
    );
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn streaming_sink_failure_counts_partial_writes_and_poison_prevents_false_success() {
    struct FailingSink {
        written: usize,
    }
    impl Write for FailingSink {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if self.written == 17 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "injected sink failure",
                ));
            }
            let count = bytes.len().min(17 - self.written);
            self.written += count;
            Ok(count)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            panic!("unexpected flush")
        }
    }
    let fixture = zip_fixture(&[EntryFixture::stored(b"large", &vec![7; 512 * 1024])], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let mut stream = begin_stream(
        &snapshot,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let mut sink = FailingSink { written: 0 };
    let mut progress = Vec::new();
    let error = stream
        .copy_entry(0, &mut sink, &mut |event| progress.push(event))
        .unwrap_err();
    assert!(matches!(error, ArchiveError::Io(_)));
    assert_eq!(sink.written, 17);
    assert_eq!(stream.totals().bytes_written, 17);
    assert_eq!(stream.totals().entries, 0);
    assert_eq!(progress.last().unwrap().entry_bytes_written, 17);
    // An owned ZipFile would drain the remainder on Drop. This borrowed reader
    // stops near the failed chunk instead of consuming the large stored body.
    assert!(stream.totals().bytes_read < snapshot.entries[0].compressed_size);
    let before_retry = stream.totals();
    let mut untouched = CountingSink::default();
    assert_eq!(
        stream
            .copy_entry(0, &mut untouched, &mut |_| {})
            .unwrap_err(),
        error
    );
    assert_eq!(untouched.written, 0);
    assert_eq!(stream.totals(), before_retry);
    assert_eq!(stream.finish().unwrap_err(), error);
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn streaming_mid_entry_cancellation_stops_without_drop_draining() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"large", &vec![9; 512 * 1024])], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let cancel = CancellationToken::new();
    let mut stream = begin_stream(&snapshot, &StreamLimits::default(), &cancel).unwrap();
    let mut sink = CountingSink::default();
    let error = stream
        .copy_entry(0, &mut sink, &mut |event| {
            if event.entry_bytes_written != 0 {
                cancel.cancel();
            }
        })
        .unwrap_err();
    assert_eq!(error, ArchiveError::Cancelled);
    assert!(sink.written > 0 && sink.written < snapshot.entries[0].size);
    assert_eq!(stream.totals().bytes_written, sink.written);
    assert_eq!(stream.totals().entries, 0);
    assert!(stream.totals().bytes_read < snapshot.entries[0].compressed_size);
    assert_eq!(stream.finish().unwrap_err(), ArchiveError::Cancelled);
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn streaming_enforces_entry_count_and_output_limits_before_sink_writes() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"file", b"data")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    for limits in [
        StreamLimits {
            max_entries: 0,
            ..StreamLimits::default()
        },
        StreamLimits {
            max_entry_bytes: 3,
            ..StreamLimits::default()
        },
        StreamLimits {
            max_total_bytes: 3,
            ..StreamLimits::default()
        },
    ] {
        let mut stream = begin_stream(&snapshot, &limits, &CancellationToken::new()).unwrap();
        let mut sink = CountingSink::default();
        assert!(matches!(
            stream.copy_entry(0, &mut sink, &mut |_| {}),
            Err(ArchiveError::LimitExceeded(_))
        ));
        assert_eq!(sink.written, 0);
        assert_eq!(stream.totals().bytes_written, 0);
        assert!(matches!(
            stream.finish(),
            Err(ArchiveError::LimitExceeded(_))
        ));
    }
}

#[test]
fn streaming_total_output_budget_is_shared_across_selected_entries() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"one", b"1234"),
            EntryFixture::deflated(b"two", b"5678"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let limits = StreamLimits {
        max_total_bytes: 6,
        ..StreamLimits::default()
    };
    let mut stream = begin_stream(&snapshot, &limits, &CancellationToken::new()).unwrap();
    let mut first = CountingSink::default();
    assert!(
        stream
            .copy_entry(0, &mut first, &mut |_| {})
            .unwrap()
            .crc32_verified
    );
    let mut second = CountingSink::default();
    assert!(matches!(
        stream.copy_entry(1, &mut second, &mut |_| {}),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert_eq!(first.written, 4);
    assert_eq!(second.written, 0);
    assert_eq!(stream.totals().entries, 1);
    assert_eq!(stream.totals().bytes_written, 4);
    assert!(matches!(
        stream.finish(),
        Err(ArchiveError::LimitExceeded(_))
    ));
}

#[test]
fn streaming_physical_read_budget_is_shared_and_charged_on_failure() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"one", &vec![1; 64 * 1024]),
            EntryFixture::stored(b"two", &vec![2; 64 * 1024]),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let limits = StreamLimits {
        max_read_bytes: 100 * 1024,
        ..StreamLimits::default()
    };
    let mut stream = begin_stream(&snapshot, &limits, &CancellationToken::new()).unwrap();
    let mut first = CountingSink::default();
    stream.copy_entry(0, &mut first, &mut |_| {}).unwrap();
    let after_first = stream.totals();
    assert!(after_first.bytes_read > first.written);
    let mut second = CountingSink::default();
    assert!(matches!(
        stream.copy_entry(1, &mut second, &mut |_| {}),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert!(second.written > 0 && second.written < 64 * 1024);
    assert_eq!(stream.totals().bytes_read, limits.max_read_bytes);
    assert_eq!(
        stream.totals().bytes_written,
        first.written + second.written
    );
    assert_eq!(stream.totals().entries, 1);
    assert!(matches!(
        stream.finish(),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn streaming_crc_failure_retains_only_unverified_partial_output() {
    let mut fixture = zip_fixture(&[EntryFixture::stored(b"file", b"original")], b"");
    fixture.bytes[fixture.data_offsets[0]] ^= 1;
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let mut stream = begin_stream(
        &snapshot,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let mut sink = CountingSink::default();
    let error = stream.copy_entry(0, &mut sink, &mut |_| {}).unwrap_err();
    assert!(matches!(error, ArchiveError::InvalidArchive(_)));
    assert_eq!(sink.written, 8);
    assert_eq!(stream.totals().entries, 0);
    assert_eq!(stream.finish().unwrap_err(), error);
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn streaming_actual_expansion_cannot_write_beyond_the_declared_limit() {
    let mut entry = EntryFixture::deflated(b"understated", &vec![0; 128 * 1024]);
    entry.declared_size = Some(64 * 1024);
    let fixture = zip_fixture(&[entry], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let limits = StreamLimits {
        max_entry_bytes: 64 * 1024,
        max_total_bytes: 64 * 1024,
        ..StreamLimits::default()
    };
    let mut stream = begin_stream(&snapshot, &limits, &CancellationToken::new()).unwrap();
    let mut sink = CountingSink::default();
    assert!(matches!(
        stream.copy_entry(0, &mut sink, &mut |_| {}),
        Err(ArchiveError::InvalidArchive(_))
    ));
    assert_eq!(sink.written, 64 * 1024);
    assert_eq!(stream.totals().entries, 0);
    assert!(matches!(
        stream.finish(),
        Err(ArchiveError::InvalidArchive(_))
    ));
}

#[test]
fn streaming_reads_the_opened_file_after_its_path_is_replaced() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"file", b"data")], b"");
    let replacement = zip_fixture(&[EntryFixture::stored(b"file", b"DATA")], b"");
    assert_eq!(replacement.bytes.len(), fixture.bytes.len());
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let mut stream = begin_stream(
        &snapshot,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let modified = fs::metadata(&file.path).unwrap().modified().unwrap();
    fs::rename(&file.path, file.directory.join("original.zip")).unwrap();
    fs::write(&file.path, &replacement.bytes).unwrap();
    File::options()
        .write(true)
        .open(&file.path)
        .unwrap()
        .set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    // Between entries the stream checks the stamp of the handle it reads,
    // not the path. The rename moves that handle's change time on Unix, and
    // on Windows unless it lands in the same tick of the clock as the
    // file's creation, so the entry is refused; otherwise it is read from
    // the file that was opened, never from the one now at its path.
    let mut sink = Vec::new();
    match stream.copy_entry(0, &mut sink, &mut |_| {}) {
        Err(ArchiveError::SourceChanged) => assert!(sink.is_empty()),
        Ok(_) => assert_eq!(sink, b"data"),
        Err(other) => panic!("unexpected error: {other:?}"),
    }
    // The pass ends with the full check, which finds the replaced path.
    assert_eq!(stream.finish().unwrap_err(), ArchiveError::SourceChanged);
}

#[test]
fn streaming_finish_rechecks_real_metadata_even_when_mtime_is_restored() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"file", b"data")], b"comment");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let mut stream = begin_stream(
        &snapshot,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let mut sink = CountingSink::default();
    stream.copy_entry(0, &mut sink, &mut |_| {}).unwrap();
    assert_eq!(stream.totals().entries, 1);
    let modified = fs::metadata(&file.path).unwrap().modified().unwrap();
    let mut writer = File::options().write(true).open(&file.path).unwrap();
    writer.seek(SeekFrom::End(-1)).unwrap();
    writer.write_all(b"X").unwrap();
    writer
        .set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    assert_eq!(stream.finish().unwrap_err(), ArchiveError::SourceChanged);
}

#[test]
fn entry_hash_is_withheld_if_source_changes_after_reading_the_payload() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"file", b"data")], b"comment");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let modified = fs::metadata(&file.path).unwrap().modified().unwrap();
    let result = test_archive(
        &snapshot,
        &BTreeSet::from([0]),
        IntegrityMode::Sha256,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |progress| {
            if progress.bytes_done == 4 && progress.entries_done == 0 {
                let mut writer = File::options().write(true).open(&file.path).unwrap();
                writer.seek(SeekFrom::End(-1)).unwrap();
                writer.write_all(b"X").unwrap();
                writer
                    .set_times(FileTimes::new().set_modified(modified))
                    .unwrap();
            }
        },
    );
    // No digest is released for a file that changed while it was read.
    assert_eq!(result.unwrap_err(), ArchiveError::SourceChanged);
}

#[test]
fn streaming_classifies_raw_entry_modes_and_rejects_links_specials_and_conflicts() {
    let cases = [
        (b"regular".as_slice(), 0o104_755_u32, 0_u32, EntryKind::File),
        (
            b"directory/".as_slice(),
            0o040_755,
            0x10,
            EntryKind::Directory,
        ),
        (b"link".as_slice(), 0o120_777, 0, EntryKind::Symlink),
        (b"fifo".as_slice(), 0o010_644, 0, EntryKind::Special),
        (b"device".as_slice(), 0o020_600, 0, EntryKind::Special),
        (b"socket".as_slice(), 0o140_777, 0, EntryKind::Special),
        (b"conflict/".as_slice(), 0o100_644, 0, EntryKind::Special),
        (
            b"flag-conflict".as_slice(),
            0o100_644,
            0x10,
            EntryKind::Special,
        ),
        (b"link-dir/".as_slice(), 0o120_777, 0x10, EntryKind::Special),
        (b"permissions-only".as_slice(), 0o600, 0, EntryKind::File),
        (b"reparse".as_slice(), 0, 0x400, EntryKind::Special),
    ];
    let entries: Vec<_> = cases
        .iter()
        .map(|(name, _, _, kind)| {
            EntryFixture::stored(
                name,
                if *kind == EntryKind::Directory {
                    b""
                } else {
                    b"data"
                },
            )
        })
        .collect();
    let mut fixture = zip_fixture(&entries, b"");
    for (&central, &(_, mode, flags, _)) in fixture.central_headers.iter().zip(&cases) {
        fixture.bytes[central + 5] = 3;
        fixture.bytes[central + 38..central + 42]
            .copy_from_slice(&((mode << 16) | flags).to_le_bytes());
    }
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    for (id, &(_, mode, _, expected_kind)) in cases.iter().enumerate() {
        assert_eq!(snapshot.entries[id].kind, expected_kind);
        assert_eq!(snapshot.entries[id].unix_mode, (mode != 0).then_some(mode));
        let mut stream = begin_stream(
            &snapshot,
            &StreamLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        let mut sink = CountingSink::default();
        let result = stream.copy_entry(id as u64, &mut sink, &mut |_| {});
        if matches!(expected_kind, EntryKind::File | EntryKind::Directory) {
            assert!(result.unwrap().crc32_verified);
            assert_eq!(stream.finish().unwrap().entries, 1);
        } else {
            assert!(matches!(result, Err(ArchiveError::Unsupported(_))));
            assert_eq!(sink.written, 0);
            assert!(matches!(stream.finish(), Err(ArchiveError::Unsupported(_))));
        }
    }
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn streaming_rechecks_private_type_even_when_public_snapshot_fields_are_changed() {
    let mut fixture = zip_fixture(&[EntryFixture::stored(b"link", b"target")], b"");
    let central = fixture.central_headers[0];
    fixture.bytes[central + 5] = 3;
    fixture.bytes[central + 38..central + 42].copy_from_slice(&(0o120_777_u32 << 16).to_le_bytes());
    let file = TempArchive::new(&fixture.bytes);
    let mut snapshot = file.open();
    snapshot.entries[0].kind = EntryKind::File;
    snapshot.entries[0].unix_mode = Some(0o100_644);
    snapshot.entries[0].is_directory = false;
    let mut stream = begin_stream(
        &snapshot,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let mut sink = CountingSink::default();
    assert!(matches!(
        stream.copy_entry(0, &mut sink, &mut |_| {}),
        Err(ArchiveError::Unsupported(_))
    ));
    assert_eq!(sink.written, 0);
}

#[test]
fn streaming_rejects_nonempty_directory_entries_instead_of_discarding_data() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"directory/", b"data")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert_eq!(snapshot.entries[0].kind, EntryKind::Directory);
    let mut stream = begin_stream(
        &snapshot,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let mut sink = CountingSink::default();
    assert!(matches!(
        stream.copy_entry(0, &mut sink, &mut |_| {}),
        Err(ArchiveError::Unsupported(_))
    ));
    assert_eq!(sink.written, 0);
}

#[test]
fn streaming_session_honors_cancel_and_timeout_before_reads() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"file", b"data")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert!(matches!(
        begin_stream(&snapshot, &StreamLimits::default(), &cancel),
        Err(ArchiveError::Cancelled)
    ));
    let limits = StreamLimits {
        operation_timeout: Duration::ZERO,
        ..StreamLimits::default()
    };
    assert!(matches!(
        begin_stream(&snapshot, &limits, &CancellationToken::new()),
        Err(ArchiveError::LimitExceeded(_))
    ));
}

#[test]
fn rewrite_preserves_retained_raw_headers_payloads_and_comments_and_remaps_entry_ids() {
    let mut kept = EntryFixture::deflated(b"\x82.txt", b"first duplicate");
    kept.descriptor = Some(true);
    kept.extra = vec![0x55, 0x54, 5, 0, 1, 1, 0, 0, 0];
    kept.comment = b"entry \xff".to_vec();
    let mut last = EntryFixture::stored(b"last.txt", b"last");
    last.descriptor = Some(false);
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"\x82.txt", b"remove duplicate"),
            kept,
            last,
        ],
        b"archive \xff",
    );
    let file = TempArchive::new(&fixture.bytes);
    let mut policy = FilenamePolicy::default();
    policy.entries.insert(
        1,
        FilenameChoice {
            encoding: Some(FilenameEncoding::Cp866),
            recovery: false,
            representation: None,
        },
    );
    let cancel = CancellationToken::new();
    let source = open_archive(&file.path, &policy, &ArchiveLimits::default(), &cancel).unwrap();
    let output = file.directory.join("edited.zip");
    let saved = save_zip_without_entries(
        &source,
        &BTreeSet::from([0]),
        &output,
        &StreamLimits::default(),
        &cancel,
    )
    .unwrap();
    let before = &source.entries[1];
    let after = &saved.snapshot.entries[0];
    assert_eq!(before.raw_name_hex, after.raw_name_hex);
    assert_eq!(before.raw_extra_hex, after.raw_extra_hex);
    assert_eq!(before.raw_comment_hex, after.raw_comment_hex);
    assert_eq!(before.flags, after.flags);
    assert_eq!(before.name.display, after.name.display);
    assert_eq!(
        saved.snapshot.policy.entries.get(&0),
        policy.entries.get(&1)
    );
    assert_eq!(saved.snapshot.comment_hex, source.comment_hex);
    assert_eq!(saved.snapshot.path(), output);
    assert_eq!(saved.report.entries_retained, 2);
    assert_eq!(preview(&saved.snapshot, 0).bytes, b"first duplicate");
    assert_eq!(preview(&saved.snapshot, 1).bytes, b"last");
    let bytes = fs::read(output).unwrap();
    let locals = &fixture.bytes[before.local_header_offset as usize..fixture.central_offset];
    assert_eq!(&bytes[..locals.len()], locals);
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 2);
}

#[test]
fn rewrite_can_remove_every_record_but_refuses_corrupt_retained_data() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"damaged", b"data"),
            EntryFixture::stored(b"other", b"data"),
        ],
        b"archive comment",
    );
    let mut corrupt = fixture.bytes.clone();
    corrupt[fixture.data_offsets[0]] ^= 1;
    let file = TempArchive::new(&corrupt);
    let snapshot = file.open();
    let destination = file.directory.join("copy.zip");
    let limits = StreamLimits::default();
    let cancel = CancellationToken::new();
    assert!(
        save_zip_without_entries(
            &snapshot,
            &BTreeSet::from([1]),
            &destination,
            &limits,
            &cancel
        )
        .is_err()
    );
    assert!(!destination.exists());
    assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 1);
    let saved = save_zip_without_entries(
        &snapshot,
        &BTreeSet::from([0, 1]),
        &destination,
        &limits,
        &cancel,
    )
    .unwrap();
    assert!(saved.snapshot.entries.is_empty());
    assert_eq!(saved.snapshot.comment_hex, snapshot.comment_hex);
    assert_eq!(fs::read(&file.path).unwrap(), corrupt);
    assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 2);
}

#[test]
fn cancellation_and_a_concurrent_name_claim_cannot_publish_or_overwrite_the_copy() {
    let original = zip_fixture(&[EntryFixture::stored(b"source", b"data")], b"");
    let file = TempArchive::new(&original.bytes);
    let path = file.directory.join("copy.zip");
    let ids = BTreeSet::from([0]);
    let limits = StreamLimits::default();
    let cancel = CancellationToken::new();
    let result =
        provider::save_with_publish_hook(&file.path, &ids, &path, &limits, &cancel, || {
            cancel.cancel()
        });
    assert_eq!(result.unwrap_err(), ArchiveError::Cancelled);
    assert!(!path.exists());
    assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 1);
    let result = provider::save_with_publish_hook(
        &file.path,
        &ids,
        &path,
        &limits,
        &CancellationToken::new(),
        || fs::write(&path, b"concurrent").unwrap(),
    );
    assert!(matches!(result, Err(ArchiveError::DestinationExists(_))));
    assert_eq!(fs::read(&path).unwrap(), b"concurrent");
    assert_eq!(fs::read(&file.path).unwrap(), original.bytes);
    assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 2);
}

#[test]
fn rewrite_rechecks_source_metadata_before_publishing_the_verified_copy() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"entry", b"data")], b"o");
    let file = TempArchive::new(&fixture.bytes);
    let modified = fs::metadata(&file.path).unwrap().modified().unwrap();
    let destination = file.directory.join("copy.zip");
    let result = provider::save_with_publish_hook(
        &file.path,
        &BTreeSet::from([0]),
        &destination,
        &StreamLimits::default(),
        &CancellationToken::new(),
        || {
            let mut writer = OpenOptions::new().write(true).open(&file.path).unwrap();
            writer.seek(SeekFrom::End(-1)).unwrap();
            writer.write_all(b"n").unwrap();
            writer
                .set_times(FileTimes::new().set_modified(modified))
                .unwrap();
        },
    );
    assert_eq!(result.unwrap_err(), ArchiveError::SourceChanged);
    assert!(!destination.exists());
    assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 1);
    assert_eq!(fs::read(&file.path).unwrap().last(), Some(&b'n'));
}

struct FixtureProvider;

impl ArchiveProvider for FixtureProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: "fixture-adapter".into(),
            version: "1".into(),
            variants: vec![FormatCapabilities {
                id: "fixture".into(),
                label: "Fixture".into(),
                extension: "fixture".into(),
                operations: vec![
                    ArchiveCapability::List,
                    ArchiveCapability::Info,
                    ArchiveCapability::Preview,
                    ArchiveCapability::Extract,
                ],
                preview_compression: vec!["fixture-store".into()],
                extraction_compression: vec!["fixture-store".into()],
                write_compression: Vec::new(),
                encrypted_content: false,
                multi_disk: false,
                write_encryption: Vec::new(),
                encrypted_headers: false,
                solid_streams: false,
                metadata_policies: Vec::new(),
                write: false,
            }],
        }
    }

    fn recognizes(&self, prefix: &[u8]) -> bool {
        prefix.starts_with(b"fixture:")
    }

    fn open(
        &self,
        mut source: ProviderSource,
        _policy: &FilenamePolicy,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
        _password: Option<&crate::archive::ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError> {
        use std::io::Read;

        let mut record = [0; 12];
        source.file.read_exact(&mut record)?;
        assert!(
            self.recognizes(&record),
            "detection must rewind the authorized handle"
        );
        let payload: [u8; 4] = record[8..].try_into().unwrap();
        let name = b"content.txt";
        let crc32 = crc32fast::hash(&payload);
        Ok(OpenedArchive {
            format: "fixture".into(),
            metadata_revision: format!("{crc32:08x}"),
            contents: ArchiveContents {
                entries: vec![ArchiveEntry {
                    id: 0,
                    name: resolve_name(name, 0, &[], FilenameChoice::default()),
                    raw_name_hex: "636f6e74656e742e747874".into(),
                    raw_extra_hex: String::new(),
                    raw_comment_hex: String::new(),
                    flags: 0,
                    raw_local_name_hex: String::new(),
                    raw_local_extra_hex: String::new(),
                    local_flags: 0,
                    compressed_size: 4,
                    size: 4,
                    compression_method: 991,
                    crc32,
                    kind: EntryKind::File,
                    unix_mode: None,
                    posix_permissions: None,
                    is_directory: false,
                    encrypted: false,
                    local_header_offset: 0,
                    modified: None,
                    modified_time: Default::default(),
                    warnings: Vec::new(),
                    container: EntryFacts {
                        size: Some(4),
                        packed_size: Some(4),
                        checksums: vec![EntryChecksum::crc32(crc32)],
                        codec: None,
                    },
                    link: None,
                }],
                compressed_size: 4,
                uncompressed_size: 4,
                comment_hex: String::new(),
                warnings: Vec::new(),
            },
            disabled: vec![ArchiveCapability::Preview],
            session: Arc::new(FixtureSession(payload)),
        })
    }
}

#[derive(Debug)]
struct FixtureSession([u8; 4]);

impl ArchiveSession for FixtureSession {
    fn verify_metadata(
        &self,
        _limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        // This test adapter owns a frozen in-memory source.
        cancel.check()
    }
    fn check_entry(&self, access: EntryAccess, id: EntryId) -> Result<(), ArchiveError> {
        assert_eq!(access, EntryAccess::Extract);
        assert_eq!(id, 0);
        Ok(())
    }

    fn begin_stream<'a>(
        &'a self,
        _policy: &'a FilenamePolicy,
        _limits: &StreamLimits,
        _cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        Ok(Box::new(FixtureStream {
            data: self.0,
            totals: StreamTotals::default(),
        }))
    }
}

#[test]
fn metadata_listings_do_not_require_payload_extraction_capability() {
    let fixture = TempArchive::new(b"fixture:data");
    let mut registry = ProviderRegistry::default();
    registry.register(FixtureProvider).unwrap();
    let cancel = CancellationToken::new();
    let mut snapshot = registry
        .open(
            &fixture.path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &cancel,
        )
        .unwrap();
    let properties =
        archive_properties(&snapshot, &BTreeSet::new(), &BTreeSet::from([0]), &cancel).unwrap();
    assert_eq!(properties.provider, "fixture-adapter");
    assert_eq!(properties.format, "fixture");
    assert_eq!(properties.volume_count, None);
    assert_eq!(properties.header_encrypted, None);
    assert_eq!(properties.comment.encoding, None);
    assert!(entry_properties(&snapshot, &snapshot.entries[0]).payload_read_supported); // codec 991 belongs to this adapter
    snapshot.capabilities = snapshot
        .capabilities
        .clone()
        .with_disabled(&[ArchiveCapability::Extract, ArchiveCapability::Preview]);
    assert!(!entry_properties(&snapshot, &snapshot.entries[0]).payload_read_supported);
    let mut sink = Vec::new();
    let report = write_listing(
        &snapshot,
        &ListingRequest::all(&snapshot),
        ListingFormat::Csv,
        &ListingLimits::default(),
        &cancel,
        &mut sink,
    )
    .unwrap();
    assert_eq!(report.records, 1);
    assert!(String::from_utf8(sink).unwrap().contains("content.txt"));

    #[derive(Debug)]
    struct PreviewOnly;
    impl ArchiveSession for PreviewOnly {
        fn check_entry(&self, access: EntryAccess, id: EntryId) -> Result<(), ArchiveError> {
            assert_eq!(access, EntryAccess::Preview);
            assert_eq!(id, 0);
            Ok(())
        }
    }
    snapshot.session = Arc::new(PreviewOnly);
    snapshot.capabilities = snapshot
        .capabilities
        .clone()
        .with_disabled(&[ArchiveCapability::Extract]);
    assert!(entry_properties(&snapshot, &snapshot.entries[0]).payload_read_supported);
}

struct FixtureStream {
    data: [u8; 4],
    totals: StreamTotals,
}

impl EntryStream for FixtureStream {
    fn preflight_entries(
        &mut self,
        entries: &mut dyn Iterator<Item = EntryId>,
    ) -> Result<(), ArchiveError> {
        for entry in entries {
            if entry != 0 {
                return Err(ArchiveError::EntryNotFound(entry));
            }
        }
        Ok(())
    }

    fn copy_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        assert_eq!(entry, 0);
        sink.write_all(&self.data)?;
        self.totals = StreamTotals {
            entries: 1,
            bytes_written: 4,
            bytes_read: 4,
            bytes_discarded: 0,
        };
        progress(StreamProgress {
            entry_id: entry,
            bytes_discarded: 0,
            entry_bytes_written: 4,
            total_bytes_written: 4,
            entry_size: 4,
        });
        Ok(StreamedEntry {
            entry_id: entry,
            bytes_written: 4,
            crc32_verified: false,
        })
    }

    fn totals(&self) -> StreamTotals {
        self.totals
    }

    fn download_mark(&self) -> Result<Option<crate::archive::DownloadMark>, ArchiveError> {
        Ok(None)
    }

    fn finish(self: Box<Self>) -> Result<StreamTotals, ArchiveError> {
        Ok(self.totals)
    }
}

#[test]
fn registered_adapter_uses_its_own_detection_metadata_capabilities_and_stream() {
    let file = TempArchive::new(b"fixture:data");
    let mut registry = ProviderRegistry::with_builtins();
    registry.register(FixtureProvider).unwrap();
    assert!(registry.register(FixtureProvider).is_err());
    let cancel = CancellationToken::new();
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    assert!(matches!(
        open_archive(&file.path, &policy, &limits, &cancel),
        Err(ArchiveError::Unsupported(_))
    ));
    let snapshot = registry
        .open(&file.path, &policy, &limits, &cancel)
        .unwrap();
    let capabilities = snapshot.capabilities();
    assert_eq!(capabilities.provider, "fixture-adapter");
    assert_eq!(capabilities.format.id, "fixture");
    assert!(capabilities.supports(ArchiveCapability::Extract));
    assert!(!capabilities.supports(ArchiveCapability::Preview));
    assert!(
        capabilities
            .clone()
            .with_disabled(&[])
            .supports(ArchiveCapability::Preview)
    );
    assert!(matches!(
        preview_entry(&snapshot, 0, &limits, &cancel),
        Err(ArchiveError::Unsupported(_))
    ));
    assert_eq!(snapshot.entry(0).unwrap().compression_method, 991);
    let destination = file.directory.join("output");
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(report.bytes_written, 4);
    assert!(!report.crc32_verified);
    assert_eq!(fs::read(destination.join("content.txt")).unwrap(), b"data");
    assert_eq!(fs::read(&file.path).unwrap(), b"fixture:data");

    let mut inventory = Vec::new();
    write_archive_inventory(&snapshot, &limits, &cancel, &mut inventory).unwrap();
    let inventory: serde_json::Value = serde_json::from_slice(&inventory).unwrap();
    let new_file = file.directory.join("verified");
    let mut warnings = Vec::new();
    let error = export_entry(
        &snapshot,
        0,
        inventory["view_revision"].as_str().unwrap(),
        &new_file,
        &StreamLimits::default(),
        &cancel,
        &mut warnings,
    )
    .unwrap_err();
    assert!(matches!(error, ArchiveError::Unsupported(reason) if reason.contains("CRC")));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(!new_file.exists());
    assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 2);
}
#[test]
fn listings_preserve_duplicate_ids_unresolved_names_and_escape_delimiters() {
    let mut controls = EntryFixture::stored("literal\\n\t\u{202e}\u{2069}.txt".as_bytes(), b"ccc");
    controls.flags = 1 << 11;
    let fixture = TempArchive::new(
        &zip_fixture(
            &[
                EntryFixture::stored(b"same,\"name\n.txt", b"a"),
                EntryFixture::stored(b"same,\"name\n.txt", b"bb"),
                controls,
                EntryFixture::stored(b"\xff.bin", b"d"),
            ],
            b"",
        )
        .bytes,
    );
    let snapshot = fixture.open();
    let request = ListingRequest::all(&snapshot);
    let mut csv = Vec::new();
    let report = write_listing(
        &snapshot,
        &request,
        ListingFormat::Csv,
        &ListingLimits::default(),
        &CancellationToken::new(),
        &mut csv,
    )
    .unwrap();
    assert_eq!(report.records, 4);
    let csv = String::from_utf8(csv).unwrap();
    assert_eq!(csv.matches("\"same,\"\"name\n.txt\"").count(), 2);
    assert!(csv.contains("\"0\",\"same,"));
    assert!(csv.contains("\"1\",\"same,"));
    assert!(csv.contains("\"Provisional\""));
    let mut text = Vec::new();
    write_listing(
        &snapshot,
        &request,
        ListingFormat::Text,
        &ListingLimits::default(),
        &CancellationToken::new(),
        &mut text,
    )
    .unwrap();
    let text = String::from_utf8(text).unwrap();
    assert_eq!(text.lines().count(), 6); // header, manifest, four records
    assert!(text.contains("same,\"name\\n.txt"));
    assert!(text.contains("literal\\\\n\\t\\u{202e}\\u{2069}.txt"));
    assert!(!text.contains(['\u{202e}', '\u{2069}']));
    let properties = archive_properties(
        &snapshot,
        &BTreeSet::new(),
        &BTreeSet::from([1]),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(properties.archive.records, 4);
    assert_eq!(properties.archive.original_bytes, 7);
    assert_eq!(properties.selection.records, 1);
    assert_eq!(properties.selection.original_bytes, 2);
    assert_eq!(properties.payload_integrity, "not_verified");
    assert_eq!(properties.volume_count, Some(1));
}

#[test]
fn listing_failures_never_publish_or_overwrite_a_destination() {
    let bytes = zip_fixture(&[EntryFixture::stored(b"file.txt", b"payload")], b"").bytes;
    let fixture = TempArchive::new(&bytes);
    let snapshot = fixture.open();
    let request = ListingRequest::all(&snapshot);
    let output = fixture.directory.join("listing.csv");
    let cancel = CancellationToken::new();
    assert!(matches!(
        export_listing(
            &snapshot,
            &request,
            ListingFormat::Csv,
            &output,
            &ListingLimits {
                max_output_bytes: 12,
                ..ListingLimits::default()
            },
            &cancel
        ),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert!(!output.exists());
    assert_eq!(fs::read_dir(&fixture.directory).unwrap().count(), 1);
    let cancelled = CancellationToken::new();
    let result = super::listing::export_listing_inner(
        &snapshot,
        &request,
        ListingFormat::Csv,
        &output,
        &ListingLimits::default(),
        &cancelled,
        &WorkProgressSink::default(),
        || cancelled.cancel(),
    );
    assert_eq!(result.unwrap_err(), ArchiveError::Cancelled);
    assert!(!output.exists());
    assert_eq!(fs::read_dir(&fixture.directory).unwrap().count(), 1);
    let result = super::listing::export_listing_inner(
        &snapshot,
        &request,
        ListingFormat::Csv,
        &output,
        &ListingLimits::default(),
        &cancel,
        &WorkProgressSink::default(),
        || fs::write(&output, b"other writer").unwrap(),
    );
    assert!(matches!(result, Err(ArchiveError::DestinationExists(_))));
    assert_eq!(fs::read(&output).unwrap(), b"other writer");
    assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
    fs::remove_file(&output).unwrap();
    let result = super::listing::export_listing_inner(
        &snapshot,
        &request,
        ListingFormat::Csv,
        &output,
        &ListingLimits::default(),
        &cancel,
        &WorkProgressSink::default(),
        || fs::write(&fixture.path, b"changed source").unwrap(),
    );
    assert!(matches!(result, Err(ArchiveError::SourceChanged)));
    assert!(!output.exists());
    assert_eq!(fs::read_dir(&fixture.directory).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn listing_rejects_replaced_staging_file_and_existing_links() {
    let fixture =
        TempArchive::new(&zip_fixture(&[EntryFixture::stored(b"file.txt", b"payload")], b"").bytes);
    let snapshot = fixture.open();
    let request = ListingRequest::all(&snapshot);
    let output = fixture.directory.join("listing.txt");
    let victim = fixture.directory.join("victim.txt");
    fs::write(&victim, b"keep").unwrap();
    let result = super::listing::export_listing_inner(
        &snapshot,
        &request,
        ListingFormat::Text,
        &output,
        &ListingLimits::default(),
        &CancellationToken::new(),
        &WorkProgressSink::default(),
        || {
            let stage = fs::read_dir(&fixture.directory)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|path| {
                    path.file_name()
                        .unwrap()
                        .to_string_lossy()
                        .starts_with(".arcforge-listing-")
                })
                .unwrap()
                .join("listing");
            fs::remove_file(&stage).unwrap();
            std::os::unix::fs::symlink(&victim, &stage).unwrap();
        },
    );
    assert!(result.is_err());
    assert!(!output.exists());
    assert_eq!(fs::read(&victim).unwrap(), b"keep");
    for symlink in [false, true] {
        if symlink {
            std::os::unix::fs::symlink(&victim, &output).unwrap();
        } else {
            fs::hard_link(&victim, &output).unwrap();
        }
        assert!(matches!(
            export_listing(
                &snapshot,
                &request,
                ListingFormat::Text,
                &output,
                &ListingLimits::default(),
                &CancellationToken::new()
            ),
            Err(ArchiveError::DestinationExists(_))
        ));
        assert_eq!(fs::read(&victim).unwrap(), b"keep");
        fs::remove_file(&output).unwrap();
    }
}

#[test]
fn listing_rejects_unknown_ids_timeout_sink_failure_and_changed_source_during_write() {
    let fixture =
        TempArchive::new(&zip_fixture(&[EntryFixture::stored(b"file.txt", b"payload")], b"").bytes);
    let snapshot = fixture.open();
    let request = ListingRequest::all(&snapshot);
    let mut invalid = request.clone();
    invalid.scope = ListingScope::Selection;
    invalid.entry_ids = vec![99];
    assert_eq!(
        write_listing(
            &snapshot,
            &invalid,
            ListingFormat::Csv,
            &ListingLimits::default(),
            &CancellationToken::new(),
            &mut Vec::new()
        )
        .unwrap_err(),
        ArchiveError::EntryNotFound(99)
    );
    assert!(matches!(
        write_listing(
            &snapshot,
            &request,
            ListingFormat::Csv,
            &ListingLimits {
                operation_timeout: Duration::ZERO,
                ..ListingLimits::default()
            },
            &CancellationToken::new(),
            &mut Vec::new()
        ),
        Err(ArchiveError::LimitExceeded(_))
    ));
    struct BrokenSink;
    impl Write for BrokenSink {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("injected write failure"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    assert!(matches!(
        write_listing(
            &snapshot,
            &request,
            ListingFormat::Csv,
            &ListingLimits::default(),
            &CancellationToken::new(),
            &mut BrokenSink
        ),
        Err(ArchiveError::Io(_))
    ));
    struct ReplacingSink<'a>(&'a Path);
    impl Write for ReplacingSink<'_> {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            fs::write(self.0, b"source replaced")?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    assert_eq!(
        write_listing(
            &snapshot,
            &request,
            ListingFormat::Csv,
            &ListingLimits::default(),
            &CancellationToken::new(),
            &mut ReplacingSink(&fixture.path)
        )
        .unwrap_err(),
        ArchiveError::SourceChanged
    );
}
#[test]
fn properties_keep_unknown_comments_and_unsupported_payloads_explicit() {
    let mut legacy = EntryFixture::stored(b"legacy.txt", b"a");
    legacy.comment = vec![0xff];
    let mut utf8 = EntryFixture::stored(b"utf8.txt", b"b");
    utf8.flags = 1 << 11;
    utf8.comment = "π".as_bytes().to_vec();
    let mut invalid = EntryFixture::stored(b"invalid.txt", b"c");
    invalid.flags = 1 << 11;
    invalid.comment = vec![0xff];
    let mut encrypted = EntryFixture::stored(b"secret.txt", b"d");
    encrypted.flags = 1;
    let fixture =
        TempArchive::new(&zip_fixture(&[legacy, utf8, invalid, encrypted], &[0xff]).bytes);
    let snapshot = fixture.open();
    let properties = archive_properties(
        &snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(properties.comment.byte_length, 1);
    assert_eq!(properties.comment.encoding, None);
    assert_eq!(properties.comment.text, None);
    assert_eq!(properties.archive.encrypted_entries, 1);
    let legacy = entry_properties(&snapshot, &snapshot.entries[0]);
    assert_eq!(legacy.comment.byte_length, 1);
    assert_eq!(legacy.comment.text, None);
    let utf8 = entry_properties(&snapshot, &snapshot.entries[1]);
    assert_eq!(utf8.comment.encoding, Some("utf-8"));
    assert_eq!(utf8.comment.text.as_deref(), Some("π"));
    assert_eq!(
        entry_properties(&snapshot, &snapshot.entries[2])
            .comment
            .text,
        None
    );
    let encrypted = entry_properties(&snapshot, &snapshot.entries[3]);
    assert!(encrypted.content_encrypted);
    assert!(!encrypted.payload_read_supported);
    assert!(encrypted.payload_limitation.is_some());
    assert!(!encrypted.crc32_verified);
    assert_eq!(encrypted.cryptographic_hash, None);
}
