//! 7z blocks with BCJ2, PPMd, Deflate64, Swap2 and Swap4, several filters, and
//! the methods of the 7-Zip forks (#1112). `sevenz-corpus.txt` has the archives,
//! which `scripts/generate_sevenz_fixtures.py` made with 7-Zip and py7zr.

use super::everyday::packed;
use super::sevenz::{next_header, with_start_header_crcs};
use super::sevenz_codecs::password;
use super::*;

const CORPUS: &str = include_str!("../../../../../tests/fixtures/sevenz-corpus.txt");
pub(super) const PASSWORD: &str = "seven";

/// The name of an archive, its method, and the line for its filters in Info.
type Case = (
    &'static str,
    &'static str,
    Option<(&'static str, &'static str)>,
);

pub(super) const CASES: [Case; 17] = [
    ("bcj2.7z", "lzma2", Some(("Filter", "BCJ2"))),
    ("bcj2-files.7z", "lzma2", Some(("Filter", "BCJ2"))),
    ("bcj2-bare.7z", "stored", Some(("Filter", "BCJ2"))),
    ("bcj2-ppmd-aes.7z", "ppmd", Some(("Filter", "BCJ2"))),
    ("bcj2-names.7z", "lzma2", Some(("Filter", "BCJ2"))),
    ("ppmd.7z", "ppmd", None),
    ("ppmd-small.7z", "ppmd", None),
    ("deflate64.7z", "deflate64", None),
    ("swap2.7z", "lzma2", Some(("Filter", "Swap2"))),
    ("swap4.7z", "ppmd", Some(("Filter", "Swap4"))),
    ("chain.7z", "lzma2", Some(("Filters", "BCJ x86, Delta"))),
    (
        "chain-aes.7z",
        "deflate",
        Some(("Filters", "Swap4, Delta, BCJ ARM64")),
    ),
    ("two-methods.7z", "ppmd", None),
    ("arm64-start.7z", "lzma2", Some(("Filter", "BCJ ARM64"))),
    ("zstd.7z", "zstd", Some(("Filter", "BCJ x86"))),
    ("brotli.7z", "brotli", Some(("Filter", "BCJ x86"))),
    ("brotli-frames.7z", "brotli", None),
];

pub(super) fn file(name: &str) -> Vec<u8> {
    packed(CORPUS, name)
}

fn open(bytes: &[u8]) -> Result<(TempArchive, ArchiveSnapshot), ArchiveError> {
    let file = TempArchive::new(bytes);
    let cancel = CancellationToken::new();
    let snapshot = open_archive_with_password(
        &file.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &cancel,
        Some(&password(PASSWORD)),
    )?;
    Ok((file, snapshot))
}

/// The data of each file, in order.
fn read_all(snapshot: &ArchiveSnapshot) -> Result<Vec<(String, Vec<u8>)>, ArchiveError> {
    let cancel = CancellationToken::new();
    let mut stream = begin_stream(snapshot, &StreamLimits::user_started(), &cancel)?;
    let mut found = Vec::new();
    for entry in &snapshot.entries {
        let mut data = Vec::new();
        stream.copy_entry(entry.id, &mut data, &mut |_| {})?;
        found.push((entry.name.display.clone(), data));
    }
    stream.finish()?;
    Ok(found)
}

fn expected() -> Vec<(String, Vec<u8>)> {
    ["program.bin", "text.txt"]
        .map(|name| (name.to_owned(), file(name)))
        .to_vec()
}

#[test]
fn every_coder_of_a_7z_block_is_read() {
    for (name, codec, filters) in CASES {
        let (_file, snapshot) = open(&file(name)).unwrap_or_else(|error| panic!("{name}: {error}"));
        let found = read_all(&snapshot).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(found == expected(), "{name} has other data");
        for (id, (_, data)) in expected().into_iter().enumerate() {
            let entry = &snapshot.entries[id];
            assert_eq!(entry.container.codec.as_deref(), Some(codec), "{name}");
            let preview = preview_entry_payload(
                &snapshot,
                entry.id,
                &ArchiveLimits::default(),
                &CancellationToken::new(),
            )
            .unwrap_or_else(|error| panic!("{name}: {error}"));
            assert!(*preview.bytes == data && preview.crc32_verified, "{name}");
            let details = entry_properties(&snapshot, entry).format_details;
            let shown = details
                .iter()
                .find(|detail| detail.label.starts_with("Filter"))
                .map(|detail| (detail.label, detail.value.as_str()));
            assert_eq!(shown, filters, "{name}");
        }
    }
}

/// Bytes that were damaged on the way give an error or, where nothing depends on
/// them, the same data. They never stop the program, and never give other data.
#[test]
fn a_damaged_7z_gives_an_error_and_no_other_data() {
    let expected = expected();
    let mut state = 1112_u32;
    let mut damaged = 0;
    for (name, _, _) in CASES {
        let bytes = file(name);
        // A key takes too long to derive for each of them.
        let step = if name.contains("aes") || name.contains("names") {
            101
        } else {
            5
        };
        for at in (32..bytes.len()).step_by(step) {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let mut changed = bytes.clone();
            changed[at] ^= 1 << (state >> 16 & 7);
            // Damage in the header is found by its checksum, so half of them
            // get a new one.
            if state >> 24 & 1 == 1 {
                changed = with_start_header_crcs(changed);
            }
            let Ok((_file, snapshot)) = open(&changed) else {
                damaged += 1;
                continue;
            };
            match read_all(&snapshot) {
                Err(_) => damaged += 1,
                Ok(found) => {
                    for ((_, found), (_, data)) in found.iter().zip(&expected) {
                        assert!(found == data || at >= next_header(&bytes), "{name} at {at}");
                    }
                }
            }
        }
    }
    assert!(damaged > 1000, "{damaged}");
}

#[test]
fn a_7z_cut_short_gives_an_error() {
    for (name, _, _) in CASES {
        let bytes = file(name);
        let header = next_header(&bytes);
        // The packed data loses its end, and the header says so.
        let mut cut = bytes[..header - 40].to_vec();
        cut.extend_from_slice(&bytes[header..]);
        cut[12..20].copy_from_slice(&((header - 40 - 32) as u64).to_le_bytes());
        let cut = with_start_header_crcs(cut);
        let result = open(&cut).and_then(|(_file, snapshot)| read_all(&snapshot));
        assert!(result.is_err(), "{name}");
    }
}

#[test]
fn a_method_that_is_not_read_is_named_and_the_listing_stays() {
    let (_file, snapshot) = open(&file("lz4.7z")).unwrap();
    assert_eq!(snapshot.entries[1].name.display, "text.txt");
    let error = snapshot.check_entry(EntryAccess::Extract, 0).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::Unsupported(reason) if reason.contains("the LZ4 compression method")),
        "{error:?}"
    );
}

/// All coders of a block run at once, so what each takes is added.
#[test]
fn the_memory_of_a_block_is_that_of_all_its_coders() {
    let cancel = CancellationToken::new();
    for (name, least, most) in [
        // Buffers for four streams, and three decoders with small windows.
        ("bcj2.7z", 1 << 20, 3 << 19),
        // PPMd, Deflate64 and BZip2 over them.
        ("bcj2-ppmd-aes.7z", (1 << 20) + 3_700 * 1024, 6 << 20),
        ("ppmd.7z", 1 << 16, 1 << 19),
        ("deflate64.7z", 1 << 18, 1 << 19),
        ("zstd.7z", 1 << 20, 4 << 20),
        ("brotli.7z", 16 << 20, 18 << 20),
    ] {
        let (_file, snapshot) = open(&file(name)).unwrap();
        let preview = |bytes| {
            let limits = ArchiveLimits {
                decoder_memory: DecoderMemory::Allowed(bytes),
                ..ArchiveLimits::user_started()
            };
            preview_entry_payload(&snapshot, 0, &limits, &cancel)
        };
        // Enough for the packed header, which is read again, and for no block.
        let needed = match preview(96 * 1024) {
            Err(ArchiveError::MemoryNeeded { needed, .. }) => needed,
            other => panic!("{name}: {:?}", other.map(|_| ())),
        };
        assert!((least..most).contains(&needed), "{name}: {needed}");
        assert!(preview(needed - 1).is_err(), "{name}");
        assert!(
            *preview(needed).unwrap().bytes == file("program.bin"),
            "{name}"
        );
    }
}
