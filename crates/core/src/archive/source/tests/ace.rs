//! ACE archives (#1052) inside other files, and other files inside them.
use super::*;

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/ace")
        .join(name);
    fs::read(path).unwrap()
}

/// A header with its CRC and its size.
fn header(body: &[u8]) -> Vec<u8> {
    let crc = (crc32fast::hash(body) ^ u32::MAX) as u16;
    let size = u16::try_from(body.len()).unwrap();
    [&crc.to_le_bytes()[..], &size.to_le_bytes(), body].concat()
}

/// An ACE archive with one stored file.
fn ace(name: &str, data: &[u8]) -> Vec<u8> {
    let mut main = b"\0\0\0**ACE**\x14\x14\x02\0".to_vec();
    main.extend_from_slice(&[0; 13]);
    let mut file = vec![1, 1, 0];
    let size = u32::try_from(data.len()).unwrap().to_le_bytes();
    file.extend_from_slice(&size);
    file.extend_from_slice(&size);
    // The time and the attributes.
    file.extend_from_slice(&[0xa3, 0x20, 0x43, 0x2a, 0x20, 0, 0, 0]);
    file.extend_from_slice(&(crc32fast::hash(data) ^ u32::MAX).to_le_bytes());
    file.extend_from_slice(&[0, 0, 10, 0, 0, 0]);
    file.extend_from_slice(&u16::try_from(name.len()).unwrap().to_le_bytes());
    file.extend_from_slice(name.as_bytes());
    [header(&main), header(&file), data.to_vec()].concat()
}

#[test]
fn an_ace_archive_opens_inside_a_zip_and_a_zip_inside_it() {
    let folder = Folder::new();
    let path = folder.write("outer.zip", &zip(&[("OLD.ACE", &fixture("solid.ace"))]));
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    let doc = nested(&parent, entry(&parent, "OLD.ACE"), &traversal, None).unwrap();
    assert_eq!(doc.capabilities.provider, "ace-rs");
    let read = read_entry(&doc, entry(&doc, "THIRD.TXT")).unwrap();
    assert_eq!(read.len(), 4800);

    let path = folder.write("OUTER.ACE", &ace("NEW.ZIP", &zip(&[("deep.txt", b"deep")])));
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    assert_eq!(parent.capabilities.provider, "ace-rs");
    let doc = nested(&parent, entry(&parent, "NEW.ZIP"), &traversal, None).unwrap();
    assert_eq!(read_entry(&doc, entry(&doc, "deep.txt")).unwrap(), b"deep");
}

/// The pictures of a train simulator have the extension of ACE, and a name
/// decides nothing.
#[test]
fn the_extension_of_ace_takes_no_other_file() {
    let folder = Folder::new();
    let path = folder.write("new.ace", &zip(&[("a.txt", b"a")]));
    let doc = open(&path, &budget(), None).unwrap();
    assert_eq!(doc.capabilities.provider, "zip-rs");
    for bytes in [
        &b"SIMISA@@@@@@@@@@\x01\0\0\0"[..],
        b"SIMISA@F\0\0\0\0@@@@",
        b"text about **ACE** files",
    ] {
        let mut bytes = bytes.to_vec();
        bytes.resize(600, 0);
        let path = folder.write("texture.ace", &bytes);
        let error = open(&path, &budget(), None).map(|_| ()).unwrap_err();
        assert!(matches!(error, ArchiveError::Unsupported(_)), "{error:?}");
    }
}
