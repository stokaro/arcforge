//! Text-only examples. No input contains boot code or refers to a device.
use super::*;

macro_rules! reference {
    ($file:literal) => {
        include_bytes!(concat!("../../../../../tests/fixtures/firmware/", $file)).as_slice()
    };
}

fn read(file: &TempArchive, limits: &ArchiveLimits) -> Result<ArchiveSnapshot, ArchiveError> {
    open_archive(
        &file.path,
        &FilenamePolicy::default(),
        limits,
        &CancellationToken::new(),
    )
}

fn bytes(doc: &ArchiveSnapshot, path: &str) -> Vec<u8> {
    let entry = doc
        .entries
        .iter()
        .find(|e| e.name.display == path)
        .unwrap_or_else(|| {
            panic!(
                "missing {path} in {:?}",
                doc.entries
                    .iter()
                    .map(|e| &e.name.display)
                    .collect::<Vec<_>>()
            )
        });
    preview_entry(
        doc,
        entry.id,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
    .bytes
}

fn malformed(bytes: &[u8], reason: &str) {
    let file = TempArchive::new(bytes);
    let error = read(&file, &Default::default()).expect_err("bad data was accepted");
    assert!(
        matches!(error,ArchiveError::InvalidArchive(ref s) if s.contains(reason)),
        "expected {reason}, got {error:?}"
    );
}

fn record(ty: u8, address: u16, data: &[u8]) -> Vec<u8> {
    let [a, b] = address.to_be_bytes();
    let mut fields = vec![data.len() as u8, a, b, ty];
    fields.extend_from_slice(data);
    fields.push(sum(&fields).wrapping_neg());
    let mut s = String::from(":");
    for byte in fields {
        use std::fmt::Write;
        write!(s, "{byte:02X}").unwrap();
    }
    s.push('\n');
    s.into_bytes()
}

fn sum(data: &[u8]) -> u8 {
    data.iter().copied().fold(0, u8::wrapping_add)
}

fn detail(doc: &ArchiveSnapshot, path: &str, label: &str) -> String {
    let id = doc
        .entries
        .iter()
        .find(|e| e.name.display == path)
        .unwrap()
        .id;
    let props = doc.session.metadata_properties(Some(id));
    props
        .format_details
        .iter()
        .find(|d| d.label == label)
        .unwrap_or_else(|| panic!("{label} for {path}: {:?}", props.format_details))
        .value
        .clone()
}

#[test]
fn intel_hex_preserves_each_line_and_collects_only_adjacent_bytes() {
    let input = reference!("notes.ihex");
    let file = TempArchive::new(input);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(doc.capabilities().format.id, "ihex");
    assert!(!doc.capabilities().format.write);
    assert_eq!(doc.entries.len(), 4);
    let source = (1..=3)
        .flat_map(|i| bytes(&doc, &format!("Records/{i:06}.hex")))
        .collect::<Vec<_>>();
    assert_eq!(source, input);
    let at = "Data/0x00000000.bin";
    assert_eq!(bytes(&doc, at), b"A line of blue text.\n");
    assert!(detail(&doc, at, "Source records").contains('2'));
    assert!(detail(&doc, at, "Transformation").contains("hex"));
    assert_eq!(fs::read(&file.path).unwrap(), input);
}

#[test]
fn intel_hex_gaps_and_high_addresses_cost_no_storage() {
    let file = TempArchive::new(reference!("sparse.ihex"));
    let limits = ArchiveLimits {
        decoder_memory: DecoderMemory::Allowed(64 * 1024),
        ..Default::default()
    };
    let doc = read(&file, &limits).unwrap();
    assert_eq!(doc.entries.len(), 7);
    assert_eq!(bytes(&doc, "Data/0x00010200.bin"), b"offset one\n");
    let high = "Data/0xFFFFFE00.bin";
    assert_eq!(bytes(&doc, high), b"offset two\n");
    assert!(detail(&doc, high, "Address").contains("FFFFFE00"));
    assert!(doc.entries.iter().all(|e| e.size < 100));
}

#[test]
fn intel_hex_segments_unknown_records_and_starts_are_distinct() {
    let extra = record(0x71, 0, b"opaque");
    let input = [
        record(2, 0, &[0x12, 0x34]),
        record(0, 0x20, b"tag"),
        extra.clone(),
        record(3, 0, &[0x12, 0x34, 0, 0x20]),
        record(1, 0, &[]),
    ]
    .concat();
    let file = TempArchive::new(&input[..input.len() - 1]);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(bytes(&doc, "Data/0x00012360.bin"), b"tag");
    assert_eq!(bytes(&doc, "Records/000003.hex"), extra);
    assert_eq!(bytes(&doc, "Records/000005.hex"), b":00000001FF");
    assert!(doc.warnings.iter().any(|w| w.contains("71")));
    assert!(
        doc.session
            .metadata_properties(None)
            .format_details
            .iter()
            .any(|d| d.label == "Start address" && d.value.contains("12360"))
    );
}

/// The first damage, or what a warning says, and the data at address 0.
fn hex(parts: &[Vec<u8>]) -> (TempArchive, ArchiveSnapshot) {
    let file = TempArchive::new(&parts.concat());
    let doc = read(&file, &Default::default()).unwrap();
    (file, doc)
}

#[test]
fn a_damaged_intel_hex_record_leaves_the_others_alone() {
    let eof = record(1, 0, &[]);
    let row = record(0, 0, b"four");
    let next = record(0, 6, b"six");
    for (line, reason) in [
        (b":020004004100B8\n".to_vec(), "checksum"),
        (b":0200040041B9\n".to_vec(), "length"),
        (b":02000400410xB9\n".to_vec(), "digits"),
        (record(2, 0, &[1]), "length"),
        (record(5, 0, &[1]), "length"),
    ] {
        let (_file, doc) = hex(&[row.clone(), line.clone(), next.clone(), eof.clone()]);
        assert_eq!(bytes(&doc, "Data/0x00000000.bin"), b"four", "{reason}");
        assert_eq!(bytes(&doc, "Data/0x00000006.bin"), b"six", "{reason}");
        assert_eq!(bytes(&doc, "Records/000002.hex"), line);
        let damage = doc.session.damage().unwrap();
        assert!(
            damage.contains(reason) && damage.contains("line 2"),
            "{damage}"
        );
    }
    let (_file, doc) = hex(&[row.clone(), next]);
    assert!(doc.session.damage().unwrap().contains("no end record"));
    assert_eq!(bytes(&doc, "Data/0x00000006.bin"), b"six");
    malformed(b":010000004100\n", "checksum");
}

#[test]
fn two_intel_hex_records_for_one_address_are_reported() {
    let eof = record(1, 0, &[]);
    let row = record(0, 0, b"four");
    // The same data once more is odd and changes nothing.
    let (_file, doc) = hex(&[row.clone(), record(0, 2, b"ur"), eof.clone()]);
    assert_eq!(bytes(&doc, "Data/0x00000000.bin"), b"four");
    assert!(doc.warnings[0].contains("same data"), "{:?}", doc.warnings);
    assert!(doc.session.damage().is_none());
    // GNU objcopy takes the later record, too.
    let (_file, doc) = hex(&[record(0, 2, b"other"), row, eof]);
    assert_eq!(bytes(&doc, "Data/0x00000000.bin"), b"fourher");
    assert!(doc.session.damage().unwrap().contains("other data"));
}

/// GNU objcopy uses segments below 1 MiB and 32-bit addresses above that.
#[test]
fn intel_hex_with_both_kinds_of_addresses_opens() {
    let eof = record(1, 0, &[]);
    let (_file, doc) = hex(&[
        record(2, 0, &[0xf0, 0]),
        record(0, 0xfffe, b"ab"),
        record(2, 0, &[0, 0]),
        record(4, 0, &[0, 0x10]),
        record(0, 0, b"cd"),
        eof.clone(),
    ]);
    assert_eq!(bytes(&doc, "Data/0x000FFFFE.bin"), b"abcd");
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    // Without the empty segment programs do not agree.
    let (_file, doc) = hex(&[
        record(2, 0, &[0x10, 0]),
        record(4, 0, &[0, 2]),
        record(0, 0, b"cd"),
        eof,
    ]);
    assert_eq!(bytes(&doc, "Data/0x00020000.bin"), b"cd");
    assert!(doc.warnings[0].contains("add the two"));
}

#[test]
fn text_around_the_intel_hex_records_is_kept_and_mentioned() {
    let eof = record(1, 0, &[]);
    let row = record(0, 0, b"four");
    let (file, doc) = hex(&[
        row.clone(),
        b"\r\n; a comment\n".to_vec(),
        eof.clone(),
        b"\nBuilt on a Monday.\n".to_vec(),
        row.clone(),
    ]);
    assert_eq!(bytes(&doc, "Data/0x00000000.bin"), b"four");
    assert_eq!(bytes(&doc, "Records/000003.hex"), b"; a comment\n");
    let rest = bytes(&doc, "Behind the end record.txt");
    assert!(rest.starts_with(b"\nBuilt") && fs::read(&file.path).unwrap().ends_with(&rest));
    assert_eq!(doc.warnings.len(), 2, "{:?}", doc.warnings);
    assert!(doc.session.damage().is_none());
    // Empty lines and the mark of CP/M for the end of a text say nothing.
    let (_file, doc) = hex(&[row, eof, b"\r\n\x1a\x1a\0".to_vec()]);
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    assert_eq!(doc.entries.len(), 3);
}

#[test]
fn the_lines_of_a_large_intel_hex_file_are_not_listed_one_by_one() {
    let mut input = Vec::new();
    for i in 0..30_000u32 {
        if i % 4096 == 0 {
            input.extend(record(4, 0, &((i / 4096) as u16).to_be_bytes()));
        }
        input.extend(record(0, (i * 16) as u16, &i.to_be_bytes().repeat(4)));
    }
    input.extend(record(1, 0, &[]));
    assert!(input.len() > 1 << 20);
    let (_file, doc) = hex(&[input]);
    assert_eq!(doc.entries.len(), 1);
    let limits = ArchiveLimits {
        max_preview_bytes: 1 << 20,
        ..Default::default()
    };
    let data = preview_entry(&doc, 0, &limits, &CancellationToken::new())
        .unwrap()
        .bytes;
    assert_eq!(data.len(), 480_000);
    assert!(data.ends_with(&29_999u32.to_be_bytes()));
    assert!(detail(&doc, "Data/0x00000000.bin", "Source records").starts_with("2-4097, 4099-"));
}

const ROOT: &str = "Files/001/Sections/001";

#[test]
fn a_volume_and_its_file_show_the_same_section_and_keep_the_original_data() {
    for input in [reference!("notes.fv"), reference!("notes.ffs")] {
        let file = TempArchive::new(input);
        let doc = read(&file, &Default::default()).unwrap();
        assert_eq!(doc.capabilities().format.id, "uefi");
        assert!(!doc.capabilities().format.write);
        assert_eq!(bytes(&doc, "Files/001/File.ffs"), reference!("notes.ffs"));
        assert_eq!(
            bytes(&doc, &format!("{ROOT}/Section.bin")),
            &reference!("notes.ffs")[24..]
        );
        let name = format!("{ROOT}/Data.bin");
        assert_eq!(bytes(&doc, &name), b"A line of blue text.\n");
        assert_eq!(
            detail(&doc, &name, "Source offset"),
            if input.len() == 4096 { "100" } else { "28" }
        );
        assert!(doc.session.unlisted_part().is_some());
        assert_eq!(fs::read(&file.path).unwrap(), input);
    }
}

#[test]
fn nested_sections_keep_raw_bytes_and_identify_the_decoded_child() {
    let image = reference!("nested.fv");
    let file = TempArchive::new(image);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(
        bytes(&doc, &format!("{ROOT}/Decoded/001/Data.bin")),
        b"One record.\n"
    );
    let guided = "Files/001/Sections/002";
    assert_eq!(
        bytes(&doc, &format!("{guided}/Section.bin")),
        &image[124..72 + reference_size(image)]
    );
    let child = format!("{guided}/Decoded/001/Data.bin");
    assert_eq!(bytes(&doc, &child), b"Archive section\n".repeat(20));
    assert!(detail(&doc, &child, "Transformation").contains("LZMA"));
    assert_eq!(detail(&doc, &child, "Source offset"), "124");
}

fn reference_size(bytes: &[u8]) -> usize {
    u32::from_le_bytes([bytes[92], bytes[93], bytes[94], 0]) as usize
}

fn fixture_with_sections(body: &[u8]) -> Vec<u8> {
    let mut v = reference!("notes.fv").to_vec();
    v[96..].fill(0xff);
    v[96..96 + body.len()].copy_from_slice(body);
    v[92..95].copy_from_slice(&((body.len() + 24) as u32).to_le_bytes()[..3]);
    v[88..90].fill(0);
    v[88] = sum(&v[72..95]).wrapping_neg();
    v[89] = sum(body).wrapping_neg();
    v
}

#[test]
fn unknown_sections_remain_raw_and_unsupported_compression_is_visible() {
    let image = fixture_with_sections(&[8, 0, 0, 0x72, 1, 2, 3, 4, 10, 0, 0, 1, 4, 0, 0, 0, 9, 7]);
    let file = TempArchive::new(&image);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(bytes(&doc, &format!("{ROOT}/Section.bin")), &image[96..104]);
    assert_eq!(
        bytes(&doc, "Files/001/Sections/002/Section.bin"),
        &image[104..114]
    );
    assert!(doc.warnings.iter().any(|w| w.contains("0x72")));
    assert!(doc.warnings.iter().any(|w| w.contains("compression 9")));
}

/// The damage of the first item, with what else is listed.
fn damaged(input: &[u8]) -> (TempArchive, ArchiveSnapshot, String) {
    let file = TempArchive::new(input);
    let doc = read(&file, &Default::default()).unwrap();
    let damage = doc.session.damage().expect("no damage").to_owned();
    (file, doc, damage)
}

#[test]
fn what_is_wrong_with_one_part_of_a_volume_is_said_there() {
    let note = format!("{ROOT}/Data.bin");
    for (at, reason) in [
        (50, "checksum of the volume header"),
        (88, "checksum of the file header"),
        (100, "checksum of the file does not match"),
    ] {
        let mut v = reference!("notes.fv").to_vec();
        v[at] ^= 1;
        let (_file, doc, damage) = damaged(&v);
        assert!(damage.contains(reason), "{damage}");
        assert_eq!(bytes(&doc, &note).len(), 21, "{reason}");
        assert_eq!(bytes(&doc, "Files/001/File.ffs").len(), 49, "{reason}");
    }
    let mut v = reference!("notes.fv").to_vec();
    v[56] = 2;
    reevaluate_header(&mut v);
    let (_file, doc, damage) = damaged(&v);
    assert!(damage.contains("block map"), "{damage}");
    assert_eq!(bytes(&doc, &note).len(), 21);
    let (_file, doc, damage) = damaged(&reference!("notes.fv")[..200]);
    assert!(damage.contains("image ends before"), "{damage}");
    assert_eq!(bytes(&doc, &note), b"A line of blue text.\n");
    // The rest of a volume cannot be told apart without the length of a file.
    let mut v = reference!("notes.fv").to_vec();
    v[94] = 0xff;
    let (_file, doc, damage) = damaged(&v);
    assert!(damage.contains("file header"), "{damage}");
    assert_eq!(bytes(&doc, "Rest.bin"), &v[72..]);
    for (body, reason, listed) in [
        (
            &[4, 0, 0, 0x19, 3, 0, 0, 0x19][..],
            "length of a section",
            "Rest.bin",
        ),
        (
            &[10, 0, 0, 1, 4, 0, 0, 0, 0, 1],
            "another length",
            "001/Section.bin",
        ),
        (
            &[
                24, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0,
            ],
            "wrong place",
            "001/Section.bin",
        ),
    ] {
        let (_file, doc, damage) = damaged(&fixture_with_sections(body));
        assert!(damage.contains(reason), "{damage}");
        let end = if listed.starts_with('R') { 4 } else { 0 };
        assert_eq!(
            bytes(&doc, &format!("Files/001/Sections/{listed}")),
            &body[end..]
        );
    }
}

#[test]
fn deleted_and_unfinished_files_are_left_out() {
    // All bits of a state are set in turn. The volume has them inverted.
    for (state, listed) in [(0xe8, false), (0xf0, true), (0xfc, false), (0xd8, false)] {
        let mut v = reference!("notes.fv").to_vec();
        v[95] = state;
        if state == 0xd8 {
            // Then only the header is skipped, and the rest is free.
            v[96..124].fill(0xff);
        }
        let file = TempArchive::new(&v);
        let doc = read(&file, &Default::default()).unwrap();
        assert_eq!(doc.entries.len() > 1, listed, "{state:#x}");
        assert_eq!(doc.warnings.is_empty(), listed, "{:?}", doc.warnings);
        assert!(doc.session.damage().is_none());
    }
}

#[test]
fn data_that_are_no_sections_stay_as_they_are() {
    // Makers put their own data into files that should have sections.
    let v = fixture_with_sections(b"\xff\xff\x00 data of a maker");
    let file = TempArchive::new(&v);
    let doc = read(&file, &Default::default()).unwrap();
    assert!(doc.session.damage().is_none());
    assert_eq!(
        bytes(&doc, "Files/001/Sections/Rest.bin"),
        b"\xff\xff\x00 data of a maker"
    );
}

const IMAGE: &[u8] = reference!("image.fd");
const TEXT: &[u8] = b"Compressed line\n";

#[test]
fn an_image_shows_each_volume_and_what_is_between_them() {
    let file = TempArchive::new(IMAGE);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(doc.capabilities().format.id, "uefi");
    assert!(
        doc.warnings.iter().all(|w| w.contains("deleted")),
        "{:?}",
        doc.warnings
    );
    assert!(doc.session.damage().is_none());
    let settings = "0x00000000 Variable storage";
    let guid = "c9857d9d-44ce-4a05-acbb-8c5192427ae0";
    for (name, data) in [("Timeout", &b"\x05\0"[..]), ("Lang", b"eng")] {
        let path = format!("{settings}/Variables/{name}-{guid}.bin");
        assert_eq!(bytes(&doc, &path), data);
        assert!(detail(&doc, &path, "Attributes").contains("kept"));
    }
    assert_eq!(
        bytes(&doc, &format!("{settings}/Variables.bin")).len(),
        2048
    );
    assert!(bytes(&doc, &format!("{settings}/Other data.bin")).starts_with(b"Copy of a write."));
    assert_eq!(bytes(&doc, "0x00001000 Empty space.bin"), [0xff; 4096]);
    assert!(bytes(&doc, "0x00004000 Other data.bin").starts_with(b"No volume here."));

    let volume = "0x00002000 Volume";
    let header = format!("{volume}/Volume header.bin");
    assert_eq!(bytes(&doc, &header), &IMAGE[0x2000..0x2078]);
    assert_eq!(
        detail(&doc, &header, "Volume GUID"),
        "0B7AB5A2-4D5C-4FE6-9D4B-4F2B8A3F6C11"
    );
    let note = format!("{volume}/Files/001 NotesDxe/Sections/002/Data.bin");
    assert_eq!(bytes(&doc, &note), b"A line of blue text.\n");
    assert_eq!(detail(&doc, &note, "Source offset"), 0x209c.to_string());
    let text = TEXT.repeat(40);
    let calls: Vec<u8> = (0..40i32)
        .flat_map(|i| [vec![0xe8], (4096 - 5 * i).to_le_bytes().to_vec()].concat())
        .collect();
    for (number, how, data) in [
        (2, "Tiano", &text),
        (3, "Tiano", &text),
        (4, "Original", &text),
        (7, "LZMA (x86)", &calls),
        (8, "Brotli", &text),
    ] {
        let path = format!("{volume}/Files/{number:03}/Sections/001/Decoded/001/Data.bin");
        assert_eq!(&bytes(&doc, &path), data, "{number}");
        let found = detail(&doc, &path, "Transformation");
        assert!(found.starts_with(how), "{number}: {found}");
    }
    let inner = format!("{volume}/Files/005/Sections/001/Decoded/001/Volume");
    assert_eq!(
        bytes(
            &doc,
            &format!("{inner}/Files/001 Inner/Sections/001/Data.bin")
        ),
        b"Deep line.\n"
    );
    assert_eq!(
        bytes(&doc, &format!("{volume}/Files/006/Data.bin")),
        b"Raw line.\n"
    );
}

/// The images for ARM start with a jump and empty space, and the disk of a
/// virtual machine is larger than the firmware.
#[test]
fn a_volume_after_empty_space_is_found() {
    for fill in [0, 0xff] {
        for start in [4096, 8192, 65536] {
            let mut input = vec![fill; start];
            input[..4].copy_from_slice(&[0, 4, 0, 0x14]);
            input.extend(reference!("notes.fv"));
            input.resize(start + 3 * 4096, 0);
            let file = TempArchive::new(&input);
            let doc = read(&file, &Default::default()).unwrap();
            assert_eq!(doc.capabilities().format.id, "uefi");
            let path = format!("0x{start:08X} Volume/{ROOT}/Data.bin");
            assert_eq!(bytes(&doc, &path), b"A line of blue text.\n");
            assert_eq!(bytes(&doc, "0x00000000 Other data.bin").len(), start);
            let rest = format!("0x{:08X} Empty space.bin", start + 4096);
            assert_eq!(bytes(&doc, &rest), vec![0; 8192]);
        }
    }
    // Nothing but empty space is no firmware.
    let file = TempArchive::new(&vec![0; 65536]);
    assert!(matches!(
        read(&file, &Default::default()),
        Err(ArchiveError::Unsupported(_))
    ));
}

/// A program for a virtual machine can be a file of a disk image, and its
/// volume can start anywhere.
#[test]
fn a_volume_of_firmware_in_a_disk_image_does_not_hide_the_file_system() {
    use std::io::Read as _;
    let unpacked = |packed: &[u8]| {
        let mut bytes = Vec::new();
        flate2::read::GzDecoder::new(packed)
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    };
    let iso = unpacked(include_bytes!(
        "../../../../../tests/fixtures/disk/optical-plain.iso.gz"
    ));
    let ext = unpacked(include_bytes!(
        "../../../../../tests/fixtures/disk/ext4-1024.img.gz"
    ));
    for (mut image, format) in [(iso, "iso9660"), (ext, "ext4")] {
        let volume = reference!("notes.fv");
        image.resize(image.len().max(0x40000 + volume.len()), 0);
        for place in [0x20000, 0x40000] {
            let mut image = image.clone();
            image[place..place + volume.len()].copy_from_slice(volume);
            let file = TempArchive::new(&image);
            let doc = read(&file, &Default::default()).unwrap();
            assert_eq!(doc.capabilities().format.id, format, "{place:#x}");
        }
    }
}

/// Each volume is found without reading the image again.
#[test]
fn many_small_volumes_are_found_in_one_pass() {
    let mut volume = reference!("notes.fv")[..72].to_vec();
    volume[32..40].copy_from_slice(&72u64.to_le_bytes());
    volume[56..64].copy_from_slice(&[1, 0, 0, 0, 72, 0, 0, 0]);
    reevaluate_header(&mut volume);
    let count = 20_000;
    let image = volume.repeat(count);
    let file = TempArchive::new(&image);
    let limits = ArchiveLimits {
        max_read_bytes: 4 * image.len() as u64,
        ..Default::default()
    };
    let doc = read(&file, &limits).unwrap();
    assert_eq!(doc.entries.len(), count);
}

/// A cut can be in any header, also with other bytes in the free space.
#[test]
fn an_image_that_is_cut_at_any_length_is_read_or_refused() {
    let samples: [&[u8]; 4] = [
        reference!("notes.fv"),
        reference!("nested.fv"),
        reference!("notes.ffs"),
        IMAGE,
    ];
    for sample in samples {
        for fill in [None, Some(0), Some(0x5a)] {
            let mut data = sample[..sample.len().min(400)].to_vec();
            if let Some(fill) = fill {
                let end = data.iter().rposition(|byte| *byte != 0xff);
                data[end.unwrap() + 1..].fill(fill);
            }
            for len in 0..=data.len() {
                let file = TempArchive::new(&data[..len]);
                if let Ok(doc) = read(&file, &Default::default()) {
                    for row in &doc.entries {
                        let _ = preview_entry(
                            &doc,
                            row.id,
                            &Default::default(),
                            &CancellationToken::new(),
                        );
                    }
                }
            }
        }
    }
}

/// The third version of the file system has files of more than 16 MiB.
#[test]
fn a_file_of_more_than_16_mib_is_read() {
    let data = vec![0x5a; (16 << 20) + 5];
    let mut section = vec![0xff, 0xff, 0xff, 0x19];
    section.extend((data.len() as u32 + 8).to_le_bytes());
    section.extend(&data);
    let mut volume = reference!("notes.fv").to_vec();
    volume.truncate(72 + 24);
    volume[16..32].copy_from_slice(&[
        0x7a, 0xc0, 0x73, 0x54, 0xcb, 0x3d, 0xca, 0x4d, 0xbd, 0x6f, 0x1e, 0x96, 0x89, 0xe7, 0x34,
        0x9a,
    ]);
    volume[91] = 0x41;
    volume[92..95].fill(0);
    volume.extend((section.len() as u64 + 32).to_le_bytes());
    volume[88..90].fill(0);
    volume[88] = sum(&volume[72..95])
        .wrapping_add(sum(&volume[96..104]))
        .wrapping_neg();
    volume[89] = sum(&section).wrapping_neg();
    volume.extend(section);
    volume.resize(volume.len().next_multiple_of(4096), 0xff);
    let len = volume.len() as u64;
    volume[32..40].copy_from_slice(&len.to_le_bytes());
    volume[56..60].copy_from_slice(&((len / 4096) as u32).to_le_bytes());
    reevaluate_header(&mut volume);
    let file = TempArchive::new(&volume);
    let doc = read(&file, &Default::default()).unwrap();
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    let id = doc
        .entries
        .iter()
        .find(|e| e.name.display == format!("{ROOT}/Data.bin"))
        .unwrap();
    assert_eq!(id.size, data.len() as u64);
}

#[test]
fn nested_sections_obey_the_whole_jobs_depth_time_and_memory_limits() {
    let mut body = vec![4, 0, 0, 0x19];
    for _ in 0..40 {
        let n = body.len() as u32;
        let mut outer = (n + 9).to_le_bytes().to_vec();
        outer[3] = 1;
        outer.extend(n.to_le_bytes());
        outer.push(0);
        outer.extend(body);
        body = outer;
    }
    let file = TempArchive::new(&fixture_with_sections(&body));
    let doc = read(&file, &Default::default()).unwrap();
    let deepest = doc.entries.last().unwrap();
    assert!(deepest.warnings[0].contains("32 levels"));
    assert!(doc.session.damage().is_none());
    let file = TempArchive::new(reference!("nested.fv"));
    for limits in [
        ArchiveLimits {
            max_entries: 5,
            ..Default::default()
        },
        ArchiveLimits {
            max_read_bytes: 100,
            ..Default::default()
        },
        ArchiveLimits {
            max_metadata_bytes: 300,
            ..Default::default()
        },
        ArchiveLimits {
            operation_timeout: std::time::Duration::ZERO,
            ..Default::default()
        },
    ] {
        assert!(matches!(
            read(&file, &limits),
            Err(ArchiveError::LimitExceeded(_))
        ));
    }
    let small = ArchiveLimits {
        decoder_memory: DecoderMemory::Allowed(32768),
        ..Default::default()
    };
    assert!(matches!(
        read(&file, &small),
        Err(ArchiveError::MemoryNeeded { .. })
    ));
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert!(matches!(
        open_archive(
            &file.path,
            &Default::default(),
            &Default::default(),
            &cancel
        ),
        Err(ArchiveError::Cancelled)
    ));
}

#[test]
fn memory_refusal_includes_the_held_file_and_reuses_the_original_policy() {
    let file = TempArchive::new(reference!("nested.fv"));
    for (policy, wanted) in [
        (
            DecoderMemory::Allowed(32768),
            MemoryLimit::Allowed { bytes: 32768 },
        ),
        (
            DecoderMemory::Background(32768),
            MemoryLimit::Background { bytes: 32768 },
        ),
    ] {
        let mut options = ArchiveLimits {
            decoder_memory: policy,
            ..Default::default()
        };
        let Err(ArchiveError::MemoryNeeded { needed, limit }) = read(&file, &options) else {
            panic!("expected a decoder refusal");
        };
        assert_eq!(limit, wanted);
        options.decoder_memory = DecoderMemory::Allowed(needed);
        let doc = read(&file, &options).unwrap();
        assert_eq!(
            bytes(&doc, "Files/001/Sections/002/Decoded/001/Data.bin"),
            b"Archive section\n".repeat(20)
        );
    }
}

#[test]
fn linear_data_may_cross_a_64k_boundary_without_wrapping() {
    let input = [
        record(4, 0, &[0, 1]),
        record(0, 0xffff, b"ab"),
        record(4, 0, &[0, 2]),
        record(0, 1, b"c"),
        record(1, 0, &[]),
    ]
    .concat();
    let file = TempArchive::new(&input);
    let doc = read(&file, &Default::default()).unwrap();
    let path = "Data/0x0001FFFF.bin";
    assert_eq!(bytes(&doc, path), b"abc");
    assert_eq!(
        detail(&doc, path, "Address"),
        "0x0001FFFF through 0x00020001"
    );
    // In a segment the data goes on at its start.
    let (_file, doc) = hex(&[
        record(2, 0, &[0, 1]),
        record(0, 0xffff, b"ab"),
        record(1, 0, &[]),
    ]);
    assert_eq!(bytes(&doc, "Data/0x0001000F.bin"), b"a");
    assert_eq!(bytes(&doc, "Data/0x00000010.bin"), b"b");
    assert!(doc.warnings[0].contains("segment"));
}

#[test]
fn a_volume_marker_in_an_ordinary_file_remains_file_content() {
    let mut input = reference!("notes.ffs").to_vec();
    input[40..44].copy_from_slice(b"_FVH");
    input[17] = sum(&input[24..]).wrapping_neg();
    let file = TempArchive::new(&input);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(bytes(&doc, "Files/001/File.ffs"), input);
}

#[test]
fn a_guided_section_cannot_exceed_the_remaining_output_or_hide_a_trailer() {
    let image = reference!("nested.fv");
    let mut body = image[96..72 + reference_size(image)].to_vec();
    let mut huge = body.clone();
    huge[57..65].copy_from_slice(&u64::MAX.to_le_bytes());
    let file = TempArchive::new(&fixture_with_sections(&huge));
    let doc = read(&file, &ArchiveLimits::user_started()).unwrap();
    assert!(doc.entries.last().unwrap().warnings[0].contains("1 GiB"));
    assert!(doc.session.damage().is_none());
    let file = TempArchive::new(image);
    let small = ArchiveLimits {
        max_metadata_bytes: 512 + 4096 + 200,
        ..Default::default()
    };
    assert!(
        matches!(read(&file,&small),Err(ArchiveError::LimitExceeded(s)) if s.contains("decoded section bytes"))
    );
    body.push(0x01);
    body[28] += 1;
    let file = TempArchive::new(&fixture_with_sections(&body));
    let doc = read(&file, &Default::default()).unwrap();
    assert!(
        doc.warnings[0].contains("other data behind"),
        "{:?}",
        doc.warnings
    );
    assert_eq!(
        bytes(&doc, "Files/001/Sections/002/Decoded/001/Data.bin"),
        b"Archive section\n".repeat(20)
    );
}

#[test]
fn data_behind_the_free_space_or_the_file_are_listed() {
    let mut volume = reference!("notes.fv").to_vec();
    volume[300] = 0x21;
    let file = TempArchive::new(&volume);
    let doc = read(&file, &Default::default()).unwrap();
    let found = bytes(&doc, "Data after the free space.bin");
    assert!(found[..24].contains(&0x21), "{found:?}");
    assert!(volume.ends_with(&found));
    let mut single = reference!("notes.ffs").to_vec();
    single.push(0);
    let file = TempArchive::new(&single);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(bytes(&doc, "Files/001/File.ffs"), reference!("notes.ffs"));
    assert_eq!(bytes(&doc, "Rest.bin"), [0]);
}

fn reevaluate_header(volume: &mut [u8]) {
    volume[50..52].fill(0);
    let sum = volume[..72]
        .as_chunks::<2>()
        .0
        .iter()
        .fold(0u16, |n, w| n.wrapping_add(u16::from_le_bytes(*w)));
    volume[50..52].copy_from_slice(&sum.wrapping_neg().to_le_bytes());
}

#[test]
fn two_files_with_the_same_guid_are_both_listed() {
    let mut image = reference!("notes.fv").to_vec();
    let file = reference!("notes.ffs");
    image[128..128 + file.len()].copy_from_slice(file);
    let twice = TempArchive::new(&image);
    let doc = read(&twice, &Default::default()).unwrap();
    for number in [1, 2] {
        assert_eq!(bytes(&doc, &format!("Files/00{number}/File.ffs")), file);
    }

    // Padding files have no identity and can share a GUID.
    for at in [72, 128] {
        image[at + 18] = 0xf0;
        image[at + 16] = 0;
        image[at + 16] = sum(&image[at..at + 23])
            .wrapping_sub(image[at + 17])
            .wrapping_neg();
    }
    let file = TempArchive::new(&image);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(doc.entries.len(), 3);
    assert_eq!(
        bytes(&doc, "Files/002 Padding/File.ffs"),
        &image[128..128 + reference!("notes.ffs").len()]
    );
}

#[test]
fn a_revision_two_ffs3_volume_with_zero_erase_polarity_preserves_raw_data() {
    let mut image = reference!("notes.fv").to_vec();
    image[16..32].copy_from_slice(&[
        0x7a, 0xc0, 0x73, 0x54, 0xcb, 0x3d, 0xca, 0x4d, 0xbd, 0x6f, 0x1e, 0x96, 0x89, 0xe7, 0x34,
        0x9a,
    ]);
    image[45] &= !8;
    image[95] = 7;
    let end = 72 + reference_size(&image);
    image[end..].fill(0);
    reevaluate_header(&mut image);
    let file = TempArchive::new(&image);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(
        bytes(&doc, &format!("{ROOT}/Data.bin")),
        b"A line of blue text.\n"
    );
    assert!(
        doc.session
            .metadata_properties(None)
            .format_details
            .iter()
            .any(|d| d.label == "File system" && d.value == "FFS3")
    );
}

#[test]
fn siblings_cannot_each_spend_the_whole_decoded_section_budget() {
    let image = reference!("nested.fv");
    let guided = &image[124..72 + reference_size(image)];
    let mut sections = guided.to_vec();
    sections.resize(guided.len().next_multiple_of(4), 0);
    sections.extend(guided);
    let file = TempArchive::new(&fixture_with_sections(&sections));
    let limits = ArchiveLimits {
        max_metadata_bytes: 512 + 4096 + 500,
        ..Default::default()
    };
    assert!(
        matches!(read(&file,&limits),Err(ArchiveError::LimitExceeded(s)) if s.contains("decoded section bytes"))
    );
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(
        bytes(&doc, "Files/001/Sections/002/Decoded/001/Data.bin"),
        b"Archive section\n".repeat(20)
    );
}
