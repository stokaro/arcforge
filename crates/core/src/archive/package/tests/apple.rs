//! Apple's own aa produces the fixtures. Only the damaged and legacy
//! headers and the package wrapper are synthetic.
use super::super::super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, DecoderMemory, EntryVerdict,
    IntegrityMode, StreamLimits, TestOutcome, open_archive, preview_entry, test_archive,
};
use super::fixtures::{Folder, open_bytes};

macro_rules! example {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../../../../tests/fixtures/apple-archive/",
            $name
        ))
        .as_slice()
    };
}

const PLAIN: &[u8] = example!("plain.aar");
const BLOCKS: &[u8] = example!("lzfse.aar");

fn preview(document: &ArchiveSnapshot, name: &str) -> Vec<u8> {
    let entry = document
        .entries
        .iter()
        .find(|e| e.name.display == name)
        .unwrap_or_else(|| {
            panic!(
                "{name} missing from {:?}",
                document
                    .entries
                    .iter()
                    .map(|e| &e.name.display)
                    .collect::<Vec<_>>()
            )
        });
    preview_entry(
        document,
        entry.id,
        &Default::default(),
        &CancellationToken::new(),
    )
    .unwrap()
    .bytes
}

fn verify(document: &ArchiveSnapshot) -> super::super::super::TestReport {
    test_archive(
        document,
        &Default::default(),
        IntegrityMode::Test,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

#[test]
fn the_plain_archive_and_the_legacy_magic_show_the_root_children_and_link_target() {
    let folder = Folder::new();
    let mut blob = PLAIN.to_vec();
    for magic in [b"AA01", b"YAA1"] {
        for at in 0..=blob.len() - 4 {
            if &blob[at..at + 4] == b"AA01" {
                blob[at..at + 4].copy_from_slice(magic);
            }
        }
        let doc = open_bytes(&folder, "unlabeled", &blob).unwrap();
        assert_eq!(doc.capabilities().format.id, "aar");
        assert_eq!(doc.entries.len(), 4);
        assert!(preview(&doc, "Documents/Empty").is_empty());
        assert_eq!(preview(&doc, "Documents/Notes.txt"), b"Blue color\n");
        let link = doc
            .entries
            .iter()
            .find(|e| e.name.display == "Documents/Shortcut")
            .unwrap();
        let properties = doc.session.metadata_properties(Some(link.id));
        assert!(
            properties
                .format_details
                .iter()
                .any(|d| d.value.contains("Notes.txt")),
            "{:?}",
            properties.format_details
        );
        let report = verify(&doc);
        assert!(
            report
                .entries
                .iter()
                .any(|e| matches!(e.verdict, EntryVerdict::Verified { bytes: 11 })),
            "{report:?}"
        );
    }
}

#[test]
fn the_same_files_come_out_of_every_native_compression_and_a_package() {
    let folder = Folder::new();
    for (name, bytes, repeats, prefix) in [
        ("short", example!("short.aar"), 200, ""),
        ("lzfse", BLOCKS, 20000, ""),
        ("lz4", example!("lz4.aar"), 20000, ""),
        ("linked", example!("linked.aar"), 20000, ""),
        ("lzma", example!("lzma.aar"), 20000, ""),
        ("zlib", example!("zlib.aar"), 20000, ""),
        ("component.pkg", example!("example.pkg"), 20000, "Example/"),
    ] {
        let doc = open_bytes(&folder, name, bytes).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(
            doc.capabilities().format.id,
            if prefix.is_empty() { "aar" } else { "pkg" }
        );
        assert_eq!(
            preview(&doc, &format!("{prefix}Documents/Notes.txt")),
            b"Blue color\n"
        );
        assert!(
            preview(&doc, &format!("{prefix}Documents/Pattern.bin"))
                == b"0123456789".repeat(repeats),
            "{name}"
        );
        let report = verify(&doc);
        assert!(
            report.entries.iter().any(
                |e| matches!(e.verdict,EntryVerdict::Verified{bytes} if bytes==10*repeats as u64)
            ),
            "{name}: {report:?}"
        );
        assert_ne!(report.outcome, TestOutcome::Damaged, "{report:?}");
    }
}

#[test]
fn every_recorded_digest_is_checked_even_if_the_rest_agree() {
    let folder = Folder::new();
    for key in [b"CKSF", b"SH1G", b"SH2H", b"SH3I", b"SH5J"] {
        let mut bytes = PLAIN.to_vec();
        let at = bytes.windows(4).rposition(|window| window == key).unwrap();
        bytes[at + 4] ^= 1;
        let doc = open_bytes(&folder, "changed.aar", &bytes).unwrap();
        let report = verify(&doc);
        assert_eq!(report.outcome, TestOutcome::Damaged, "{key:?}: {report:?}");
    }
}

fn entry(fields: &[u8], data: &[u8]) -> Vec<u8> {
    let mut bytes = b"AA01".to_vec();
    bytes.extend(((fields.len() + 6) as u16).to_le_bytes());
    bytes.extend(fields);
    bytes.extend(data);
    bytes
}

#[test]
fn a_blob_before_the_file_is_skipped_and_the_next_header_is_still_aligned() {
    let folder = Folder::new();
    let mut bytes = entry(
        b"TYP1FPATP\x01\0aUID1\x14GID2\xf5\x01MOD2\xa4\x01XATA\x04\0DATA\x03\0",
        b"skipone",
    );
    bytes.extend(entry(b"TYP1FPATP\x01\0bDATA\x03\0", b"two"));
    let doc = open_bytes(&folder, "attrs.aar", &bytes).unwrap();
    assert_eq!(preview(&doc, "a"), b"one");
    assert_eq!(preview(&doc, "b"), b"two");
    let props = doc.session.metadata_properties(Some(doc.entries[0].id));
    for (key, value) in [("Owner", "20"), ("Group", "501")] {
        assert!(
            props
                .format_details
                .iter()
                .any(|f| f.label == key && f.value == value),
            "{:?}",
            props.format_details
        );
    }
    assert_eq!(verify(&doc).outcome, TestOutcome::Unverified);
}

#[test]
fn lengths_and_duplicate_fields_are_checked_before_a_body_is_used() {
    let folder = Folder::new();
    for bytes in [
        b"AA01\xff\xffTYP1F".to_vec(),
        entry(b"TYP1FPATP\xff\xffx", b""),
        entry(b"TYP1FPATP\x01\0xDATA\x02\0", b"x"),
        entry(b"TYP1FPATP\x01\0xPATP\x01\0yDATA\0\0", b""),
        entry(b"TYP1FPATP\x01\0xSIZ1\x02DATA\x01\0", b"y"),
        entry(b"TYP1FPATP\x01\0xDATC\xff\xff\xff\xff\xff\xff\xff\xff", b""),
        entry(b"TYP1FPATP\x01\0xSH2G12345678901234567890DATA\0\0", b""),
        entry(b"TYP1LPATP\x01\0x", b""),
        [PLAIN, b"AA0"].concat(),
    ] {
        assert!(
            matches!(
                open_bytes(&folder, "cut", &bytes),
                Err(ArchiveError::InvalidArchive(_))
            ),
            "{bytes:?}"
        );
    }
}

#[test]
fn a_missing_or_inconsistent_chunk_and_a_damaged_block_are_reported() {
    let folder = Folder::new();
    for damaged in [
        BLOCKS[..BLOCKS.len() - 1].to_vec(),
        [BLOCKS, b"x"].concat(),
        {
            let mut data = BLOCKS.to_vec();
            data[19] += 1;
            data
        },
        {
            let mut data = BLOCKS.to_vec();
            data[28] ^= 1;
            data
        },
        {
            let mut data = BLOCKS.to_vec();
            data[12..20].fill(0xff);
            data
        },
    ] {
        let result = open_bytes(&folder, "cut.aar", &damaged);
        assert!(
            matches!(result, Err(ArchiveError::InvalidArchive(_))),
            "{:?}",
            result.as_ref().err()
        );
    }
}

#[test]
fn metadata_members_and_decoder_memory_remain_bounded() {
    let folder = Folder::new();
    let path = folder.write("multi.aar", BLOCKS);
    for limits in [
        ArchiveLimits {
            max_metadata_bytes: 30,
            ..Default::default()
        },
        ArchiveLimits {
            max_entries: 2,
            ..Default::default()
        },
        ArchiveLimits {
            max_read_bytes: 300,
            ..Default::default()
        },
    ] {
        let result = open_archive(
            &path,
            &Default::default(),
            &limits,
            &CancellationToken::new(),
        );
        assert!(
            matches!(result, Err(ArchiveError::LimitExceeded(_))),
            "{:?}",
            result.as_ref().err()
        );
    }
    let limits = ArchiveLimits {
        decoder_memory: DecoderMemory::Allowed(1024),
        ..Default::default()
    };
    let result = open_archive(
        &path,
        &Default::default(),
        &limits,
        &CancellationToken::new(),
    );
    assert!(
        matches!(result, Err(ArchiveError::MemoryNeeded { .. })),
        "{:?}",
        result.as_ref().err()
    );
}

#[test]
fn a_pbzx_chunk_can_also_contain_lzfse_bytes() {
    let folder = Folder::new();
    let mut bytes = BLOCKS.to_vec();
    bytes[..4].copy_from_slice(b"pbzx");
    let doc = open_bytes(&folder, "other.aar", &bytes).unwrap();
    assert_eq!(preview(&doc, "Documents/Notes.txt"), b"Blue color\n");
    assert_eq!(
        doc.entries
            .iter()
            .find(|e| e.name.display.ends_with("Notes.txt"))
            .unwrap()
            .container
            .codec
            .as_deref(),
        Some("lzfse")
    );
    let meta = doc.session.metadata_properties(None);
    assert!(meta.format_details.iter().any(|d| d.label == "Compression"
        && d.value.contains("pbzx")
        && d.value.contains("LZFSE")
        && !d.value.contains("XZ")));
}

#[test]
fn previews_distinguish_the_members_own_checksum_from_an_unchecked_range() {
    let folder = Folder::new();
    let raw = entry(b"TYP1FPATP\x01\0aDATA\x03\0", b"one");
    for (name, data, checked) in [
        ("untested.aar", raw.as_slice(), false),
        ("checked.aar", PLAIN, true),
        ("component.pkg", example!("example.pkg"), true),
    ] {
        let doc = open_bytes(&folder, name, data).unwrap();
        let file = doc
            .entries
            .iter()
            .find(|e| e.name.display.ends_with("Notes.txt") || e.name.display == "a")
            .unwrap();
        let result = preview_entry(
            &doc,
            file.id,
            &Default::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(result.crc32_verified, checked, "{name}");
    }
}

#[test]
fn compressed_apple_members_share_the_stream_they_are_read_from() {
    let folder = Folder::new();
    for (name, data, solid) in [
        ("raw.aar", PLAIN, false),
        ("compressed.aar", BLOCKS, true),
        ("component.pkg", example!("example.pkg"), true),
    ] {
        let doc = open_bytes(&folder, name, data).unwrap();
        let group = |suffix: &str| {
            doc.session.solid_group(
                doc.entries
                    .iter()
                    .find(|e| e.name.display.ends_with(suffix))
                    .unwrap()
                    .id,
            )
        };
        assert_eq!(group("Notes.txt").is_some(), solid, "{name}");
        if solid {
            assert_eq!(group("Notes.txt"), group("Pattern.bin"));
        }
    }
}

#[test]
fn the_xar_payload_checksum_covers_the_apple_frame_before_its_internal_decoder() {
    use super::build::{gzip, xar, xar_file};
    use sha2::{Digest, Sha256};
    let folder = Folder::new();
    let info = br#"<pkg-info identifier="example.bundle" version="1" install-location="/"/>"#;
    let raw = "application/octet-stream";
    for (encoding, bytes) in [(raw, BLOCKS.to_vec()), ("application/x-gzip", gzip(BLOCKS))] {
        let start = info.len() as u64;
        for valid in [true, false] {
            let hash = Sha256::digest(if valid { BLOCKS } else { PLAIN });
            let checks = format!(
                r#"<archived-checksum style="sha256">{:x}</archived-checksum><extracted-checksum style="sha256">{hash:x}</extracted-checksum></data>"#,
                Sha256::digest(&bytes)
            );
            let table = xar_file("PackageInfo", 0, start, start, raw)
                + &xar_file(
                    "Payload",
                    start,
                    bytes.len() as u64,
                    BLOCKS.len() as u64,
                    encoding,
                )
                .replace("</data>", &checks);
            let image = xar(&table, &[info.as_slice(), &bytes].concat());
            let doc = open_bytes(&folder, "nested.pkg", &image).unwrap();
            assert!(
                doc.entries
                    .iter()
                    .any(|e| e.name.display == "Documents/Notes.txt")
            );
            assert_eq!(
                verify(&doc).outcome == TestOutcome::Damaged,
                !valid,
                "{encoding} {valid}"
            );
        }
    }
}

#[test]
fn a_package_reads_each_apple_chunk_just_once_to_list_its_members() {
    let folder = Folder::new();
    let image = example!("example.pkg");
    let path = folder.write("small.pkg", image);
    let open = super::fixtures::open(&path).unwrap();
    // Charge detection separately. The package provider reads the table
    // twice (XML and checksum), the file header and both encoding probes.
    let provider = open.session.bytes_read_opening().unwrap();
    let detection = open.bytes_read_opening().unwrap() - provider;
    let table = u64::from_be_bytes(image[8..16].try_into().unwrap());
    let budget = image.len() as u64 + table + 512 + 128 + 2 * 6;
    assert!(
        provider <= budget,
        "package read {provider} bytes, allowed {budget}"
    );
    let limits = ArchiveLimits {
        max_read_bytes: detection + budget,
        ..Default::default()
    };
    let doc = open_archive(
        &path,
        &Default::default(),
        &limits,
        &CancellationToken::new(),
    )
    .unwrap();
    assert!(
        doc.entries
            .iter()
            .any(|e| e.name.display == "Example/Documents/Notes.txt")
    );
}

#[test]
fn a_new_link_target_changes_the_apple_index_even_at_the_same_time() {
    use std::fs;
    let folder = Folder::new();
    let path = folder.write("raw.aar", PLAIN);
    let doc = super::fixtures::open(&path).unwrap();
    let before = fs::metadata(&path).unwrap().modified().unwrap();
    let mut blob = PLAIN.to_vec();
    let at = blob.windows(9).rposition(|w| w == b"Notes.txt").unwrap();
    blob[at] = b'V';
    fs::write(&path, blob).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(before)
        .unwrap();
    assert_eq!(
        crate::archive::revalidate_archive(&doc, &Default::default(), &CancellationToken::new())
            .err(),
        Some(ArchiveError::SourceChanged)
    );
}

#[test]
fn the_xz_window_is_checked_again_before_streaming_a_payload() {
    let folder = Folder::new();
    let doc = open_bytes(&folder, "chunked.aar", example!("lzma.aar")).unwrap();
    let limits = StreamLimits {
        decoder_memory: DecoderMemory::Allowed(1024),
        ..Default::default()
    };
    let mut stream =
        crate::archive::begin_stream(&doc, &limits, &CancellationToken::new()).unwrap();
    let mut files = doc
        .entries
        .iter()
        .filter(|e| e.name.display.ends_with("Notes.txt"))
        .map(|e| e.id);
    assert!(matches!(
        stream.preflight_entries(&mut files),
        Err(ArchiveError::MemoryNeeded { .. })
    ));
}

#[test]
fn a_declared_but_unavailable_file_is_not_exported_as_empty() {
    let folder = Folder::new();
    let bytes = entry(b"TYP1FPATP\x01\0xSIZ1\x20", b"");
    assert!(matches!(
        open_bytes(&folder, "manifest.aar", &bytes),
        Err(ArchiveError::Unsupported(_))
    ));
}

#[test]
fn a_suffix_after_the_end_marker_is_not_a_valid_apple_chunk() {
    let folder = Folder::new();
    for stream in [example!("short.aar"), example!("linked.aar")] {
        let mut bytes = stream.to_vec();
        let size = bytes.len() as u64 - 28;
        bytes[20..28].copy_from_slice(&(size + 4).to_be_bytes());
        bytes.extend_from_within(bytes.len() - 4..);
        assert!(matches!(
            open_bytes(&folder, "padded.aar", &bytes),
            Err(ArchiveError::InvalidArchive(_))
        ));
    }
}

#[test]
fn memory_for_a_full_block_is_checked_again_before_preview() {
    let folder = Folder::new();
    for stream in [BLOCKS, example!("linked.aar"), example!("lzma.aar")] {
        let doc = open_bytes(&folder, "compressed.aar", stream).unwrap();
        let file = doc
            .entries
            .iter()
            .find(|e| e.name.display == "Documents/Notes.txt")
            .unwrap()
            .id;
        assert!(doc.preview_within(file, &Default::default()));
        let limits = ArchiveLimits {
            decoder_memory: DecoderMemory::Allowed(1024),
            ..Default::default()
        };
        assert!(!doc.preview_within(file, &limits));
        assert!(matches!(
            preview_entry(&doc, file, &limits, &CancellationToken::new()),
            Err(ArchiveError::MemoryNeeded { .. })
        ));
    }
}
