//! Small independent TNEF streams with just the message and one attachment.
use super::*;

fn attribute(out: &mut Vec<u8>, level: u8, id: u32, bytes: &[u8]) {
    out.push(level);
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
    let sum = bytes
        .iter()
        .fold(0u16, |sum, &b| sum.wrapping_add(b.into()));
    out.extend_from_slice(&sum.to_le_bytes());
}

fn message(value: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x9f, 0x3e, 0x22, 1, 0];
    attribute(&mut out, 1, 0x0002_800c, b"Plain body");
    let mut props = Vec::new();
    for word in [2u32, 0x0017_0003, 1, 0x1009_0102, 1, value.len() as u32] {
        props.extend_from_slice(&word.to_le_bytes());
    }
    props.extend_from_slice(value);
    props.resize(props.len().next_multiple_of(4), 0);
    attribute(&mut out, 1, 0x0006_9003, &props);
    attribute(&mut out, 2, 0x0006_9002, &[0; 14]);
    attribute(&mut out, 2, 0x0001_8010, b"Message.rtf\0");
    attribute(&mut out, 2, 0x0006_800f, b"Other file");
    out
}

fn property(kind: &[u8; 4], raw: u32, crc: u32, contents: &[u8]) -> Vec<u8> {
    let mut value = Vec::new();
    value.extend_from_slice(&(12 + contents.len() as u32).to_le_bytes());
    value.extend_from_slice(&raw.to_le_bytes());
    value.extend_from_slice(kind);
    value.extend_from_slice(&crc.to_le_bytes());
    value.extend_from_slice(contents);
    value
}

fn compressed() -> Vec<u8> {
    // First six dictionary bytes, two literals, overlapping copy of x, close
    // brace, end reference at 207 + 15. CRC from zlib with both XORs undone.
    property(
        b"LZFu",
        15,
        0x1a97_5303,
        &[0x29, 0, 4, b' ', b'x', 0x0d, 0x64, b'}', 0x0d, 0xe0],
    )
}

#[test]
fn tnef_lists_rtf_before_a_namesake_attachment_and_preserves_every_byte() {
    let dir = Folder::new();
    let raw = br"{\rtf1 xxxxxxx}";
    for (name, value) in [
        ("compressed.dat", compressed()),
        // Readers ignore the CRC of MELA data.
        (
            "stored.dat",
            property(b"MELA", raw.len() as u32, u32::MAX, raw),
        ),
    ] {
        let bytes = message(&value);
        let path = dir.write(name, &bytes);
        let doc = open(&path, &budget(), None).unwrap();
        assert_eq!(
            paths(&doc),
            ["Message.txt", "Message.rtf", "Message (2).rtf"]
        );
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        let body = entry(&doc, "Message.rtf");
        assert_eq!(
            detail(&doc, body, "MAPI property").as_deref(),
            Some("PR_RTF_COMPRESSED")
        );
        assert_eq!(read_entry(&doc, body).unwrap(), raw);
        assert_eq!(
            read_entry(&doc, entry(&doc, "Message.txt")).unwrap(),
            b"Plain body"
        );
        assert_eq!(
            read_entry(&doc, entry(&doc, "Message (2).rtf")).unwrap(),
            b"Other file"
        );
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
}

#[test]
fn tnef_damaged_rtf_is_identified_without_losing_other_parts() {
    let dir = Folder::new();
    let mut bad_crc = compressed();
    bad_crc[12] ^= 0x40;
    let mut bad_size = compressed();
    bad_size[0] += 1;
    let mut bad_output = compressed();
    bad_output[4] -= 1;
    for (i, (value, reason)) in [
        (bad_crc, "CRC"),
        (bad_size, "size"),
        (bad_output, "size"),
        (vec![0; 12], "header"),
        (property(b"MELA", 42, 0, b"short"), "size"),
        (property(b"none", 0, 0, b""), "type"),
    ]
    .into_iter()
    .enumerate()
    {
        let file = dir.write(&format!("damage-{i}.dat"), &message(&value));
        let doc = open(&file, &budget(), None).unwrap();
        assert!(
            doc.warnings
                .iter()
                .any(|w| w.contains("RTF") && w.contains(reason)),
            "{i}: {:?}",
            doc.warnings
        );
        assert_eq!(paths(&doc), ["Message.txt", "Message.rtf"]);
        assert_eq!(
            read_entry(&doc, entry(&doc, "Message.rtf")).unwrap(),
            b"Other file"
        );
    }
}

fn lzfu(decoded: u32, contents: &[u8]) -> Vec<u8> {
    // Independent bitwise CRC-32, without initial and final complements.
    let mut crc = 0u32;
    for byte in contents {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    property(b"LZFu", decoded, crc, contents)
}

#[test]
fn tnef_requires_a_complete_token_and_end_marker_even_with_a_valid_crc() {
    let dir = Folder::new();
    for (n, data) in [&[0x01, 0x00][..], &[0, b'x'], &[1, 0xff, 0xff]]
        .into_iter()
        .enumerate()
    {
        let path = dir.write(&format!("short-{n}.dat"), &message(&lzfu(1, data)));
        let doc = open(&path, &budget(), None).unwrap();
        assert_eq!(doc.entries.len(), 2);
        assert!(
            doc.warnings
                .iter()
                .any(|w| w.contains("RTF") && w.contains("reference"))
        );
    }
}

#[test]
fn tnef_empty_rtf_accepts_both_terminal_encodings() {
    let dir = Folder::new();
    // MS-OXRTFCP 2.3.3.2 permits the writer to put a single null byte
    // before the end marker for an empty input. It isn't part of the body.
    for (n, tokens) in [&[1, 0x0c, 0xf0][..], &[2, 0, 0x0d, 0], &[2, 0, 0x0d, 0, 0]]
        .into_iter()
        .enumerate()
    {
        let path = dir.write(&format!("empty-{n}.dat"), &message(&lzfu(0, tokens)));
        let doc = open(&path, &budget(), None).unwrap();
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        assert!(
            read_entry(&doc, entry(&doc, "Message.rtf"))
                .unwrap()
                .is_empty()
        );
    }
}

fn literals(groups: usize) -> (Vec<u8>, Vec<u8>) {
    let mut encoded = Vec::new();
    let mut expected = Vec::new();
    for i in 0..groups {
        let bytes = (i as u64).to_le_bytes();
        encoded.push(0);
        encoded.extend_from_slice(&bytes);
        expected.extend_from_slice(&bytes);
    }
    (encoded, expected)
}

#[test]
fn tnef_copies_over_the_dictionary_edge_and_extracts_both_namesakes() {
    use crate::archive::{
        ExtractionLimits, ExtractionSelection, ExtractionStatus, extract_archive,
    };
    let dir = Folder::new();
    // The literal lands at 4095 and the following reference spans the wrap.
    let (mut data, mut expected) = literals(486);
    data.extend_from_slice(&[6, b'z', 0xff, 0xff, 0x01, 0x10]);
    expected.extend_from_slice(&[b'z'; 18]);
    let bytes = message(&lzfu(expected.len() as u32, &data));
    let path = dir.write("wrap.dat", &bytes);
    let doc = open(&path, &budget(), None).unwrap();
    let destination = dir.0.join("saved");
    let report = extract_archive(
        &doc,
        &ExtractionSelection::All,
        &destination,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(fs::read(destination.join("Message.rtf")).unwrap(), expected);
    assert_eq!(
        fs::read(destination.join("Message (2).rtf")).unwrap(),
        b"Other file"
    );
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn tnef_streams_across_a_split_reference_with_limits_and_cancellation() {
    use crate::archive::DecoderMemory;
    let dir = Folder::new();
    let (mut data, mut expected) = literals(3640);
    data.push(0xc0);
    data.extend_from_slice(b"ABCDEF");
    expected.extend_from_slice(b"ABCDEF");
    assert_eq!(data.len(), 32767);
    let offset = ((207 + expected.len() - 1) & 4095) as u16;
    data.extend_from_slice(&((offset << 4) | 15).to_be_bytes());
    expected.extend_from_slice(&[b'F'; 17]);
    let end = ((207 + expected.len()) & 4095) as u16;
    data.extend_from_slice(&(end << 4).to_be_bytes());
    let path = dir.write("split.dat", &message(&lzfu(expected.len() as u32, &data)));
    let doc = open(&path, &budget(), None).unwrap();
    let body = entry(&doc, "Message.rtf");
    assert_eq!(read_entry(&doc, body).unwrap(), expected);
    for limits in [
        StreamLimits {
            max_read_bytes: data.len() as u64 - 1,
            ..StreamLimits::default()
        },
        StreamLimits {
            max_entry_bytes: expected.len() as u64 - 1,
            ..StreamLimits::default()
        },
        StreamLimits {
            decoder_memory: DecoderMemory::Background(4096),
            ..StreamLimits::default()
        },
    ] {
        let stop = CancellationToken::new();
        let mut reader = begin_stream(&doc, &limits, &stop).unwrap();
        let mut target = Vec::new();
        assert!(matches!(
            reader.copy_entry(body, &mut target, &mut |_| {}),
            Err(ArchiveError::LimitExceeded(_) | ArchiveError::MemoryNeeded { .. })
        ));
        assert!(target.is_empty());
    }
    let stop = CancellationToken::new();
    let mut reader = begin_stream(&doc, &StreamLimits::default(), &stop).unwrap();
    let mut target = Vec::new();
    assert!(matches!(
        reader.copy_entry(body, &mut target, &mut |_| stop.cancel()),
        Err(ArchiveError::Cancelled)
    ));
    assert!(target.len() < expected.len());
    drop(reader);
    replace(&path, b"Another message");
    assert!(matches!(
        read_entry(&doc, body),
        Err(ArchiveError::SourceChanged)
    ));
}

#[test]
fn tnef_an_unavailable_message_property_does_not_hide_attachment_data() {
    let dir = Folder::new();
    let mut bytes = vec![0x78, 0x9f, 0x3e, 0x22, 1, 0];
    attribute(&mut bytes, 2, 0x0006_9002, &[0; 14]);
    let mut fields = Vec::new();
    // PT_ERROR on an unrelated property, followed by PR_ATTACH_DATA_BIN.
    for word in [2u32, 0x1009_000a, 0x8004_010f, 0x3701_0102, 1, 4] {
        fields.extend_from_slice(&word.to_le_bytes());
    }
    fields.extend_from_slice(b"file");
    attribute(&mut bytes, 2, 0x0006_9005, &fields);
    let path = dir.write("only-property.dat", &bytes);
    let doc = open(&path, &budget(), None).unwrap();
    assert_eq!(paths(&doc), ["Attachment 1.bin"]);
    assert_eq!(read_entry(&doc, doc.entries[0].id).unwrap(), b"file");
}

#[test]
fn tnef_rtf_compression_is_advertised_for_the_checked_entry() {
    let dir = Folder::new();
    let path = dir.write("computed.dat", &message(&compressed()));
    let doc = open(&path, &budget(), None).unwrap();
    let body = doc.entry(entry(&doc, "Message.rtf")).unwrap();
    let codec = body.container.codec.as_ref().unwrap();
    assert_eq!(codec, "LZFu");
    let format = &doc.capabilities.format;
    assert!(format.preview_compression.contains(codec));
    assert!(format.extraction_compression.contains(codec));
}

#[test]
fn tnef_reserves_decoder_and_output_space_before_expanding_a_body() {
    let dir = Folder::new();
    let path = dir.write("small.dat", &message(&compressed()));
    let traversal = TraversalBudget::new(
        TraversalLimits {
            max_decoded_bytes: 1,
            ..Default::default()
        },
        &CancellationToken::new(),
    );
    assert!(matches!(
        open(&path, &traversal, None),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert_eq!(traversal.usage().decoded_bytes, 0);
    let allowed = budget();
    let _doc = open(&path, &allowed, None).unwrap();
    assert_eq!(allowed.usage().decoded_bytes, 15);
    assert!(allowed.usage().peak_memory_bytes >= 8192);
    let restricted = TraversalBudget::new(
        TraversalLimits {
            max_memory_bytes: 4096,
            ..Default::default()
        },
        &CancellationToken::new(),
    );
    assert!(matches!(
        open(&path, &restricted, None),
        Err(ArchiveError::LimitExceeded(_))
    ));
}
