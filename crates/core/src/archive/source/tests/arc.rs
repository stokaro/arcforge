//! ARC archives (#1048) inside other files, and other files inside them.
use super::*;

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/arc")
        .join(name);
    fs::read(path).unwrap()
}

/// An ARC archive with one stored file.
fn arc(name: &str, data: &[u8]) -> Vec<u8> {
    let mut crc = delharc::crc::Crc16::default();
    crc.digest(data);
    let mut field = [0_u8; 13];
    field[..name.len()].copy_from_slice(name.as_bytes());
    let size = u32::try_from(data.len()).unwrap().to_le_bytes();
    let mut bytes = vec![0x1a, 2];
    bytes.extend_from_slice(&field);
    bytes.extend_from_slice(&size);
    bytes.extend_from_slice(&[0x43, 0x2a, 0x83, 0x20]);
    bytes.extend_from_slice(&crc.sum16().to_le_bytes());
    bytes.extend_from_slice(&size);
    bytes.extend_from_slice(data);
    bytes.extend_from_slice(&[0x1a, 0]);
    bytes
}

#[test]
fn an_arc_archive_opens_inside_a_zip_and_a_zip_inside_it() {
    let folder = Folder::new();
    let inner = fixture("crunched.arc");
    let path = folder.write("outer.zip", &zip(&[("OLD.ARC", &inner)]));
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    let doc = nested(&parent, entry(&parent, "OLD.ARC"), &traversal, None).unwrap();
    assert_eq!(doc.capabilities.provider, "arc-rs");
    assert_eq!(
        read_entry(&doc, entry(&doc, "mixed.txt")).unwrap().len(),
        61_912
    );

    let path = folder.write("OUTER.ARC", &arc("NEW.ZIP", &zip(&[("deep.txt", b"deep")])));
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    assert_eq!(parent.capabilities.provider, "arc-rs");
    let doc = nested(&parent, entry(&parent, "NEW.ZIP"), &traversal, None).unwrap();
    assert_eq!(read_entry(&doc, entry(&doc, "deep.txt")).unwrap(), b"deep");
}

/// ARC starts with one byte, so the name of a file does not decide, and
/// neither does that byte.
#[test]
fn one_byte_of_arc_does_not_take_a_file_from_another_format() {
    let folder = Folder::new();
    // The name of a member, a TAR header and its checksum.
    let mut block = [0_u8; 512];
    block[..6].copy_from_slice(b"\x1a\x02name");
    block[100..107].copy_from_slice(b"0000644");
    block[124..135].copy_from_slice(b"00000000004");
    block[136..147].copy_from_slice(b"00000000000");
    block[156] = b'0';
    block[257..265].copy_from_slice(b"ustar\x0000");
    block[148..156].fill(b' ');
    let sum: u32 = block.iter().map(|&byte| u32::from(byte)).sum();
    block[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut tar = block.to_vec();
    tar.extend_from_slice(b"data");
    tar.resize(4 * 512, 0);
    let path = folder.write("files.arc", &tar);
    let doc = open(&path, &budget(), None).unwrap();
    assert_eq!(doc.capabilities.provider, "tar-rs");

    // A ZIP with the name of an ARC archive.
    let path = folder.write("new.arc", &zip(&[("a.txt", b"a")]));
    let doc = open(&path, &budget(), None).unwrap();
    assert_eq!(doc.capabilities.provider, "zip-rs");

    // FreeArc, and text that starts with the end mark of CP/M.
    for bytes in [&b"ArC\x01\x02\x00\x00\x00"[..], b"\x1a\x02 the end\r\n"] {
        let mut bytes = bytes.to_vec();
        bytes.resize(600, b' ');
        let path = folder.write("other.arc", &bytes);
        let error = open(&path, &budget(), None).map(|_| ()).unwrap_err();
        assert!(matches!(error, ArchiveError::Unsupported(_)), "{error:?}");
    }
}
