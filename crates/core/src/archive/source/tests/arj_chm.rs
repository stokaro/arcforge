//! ARJ archives (#994) and CHM help files (#995) inside other files, and
//! other files inside them.
use super::*;

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name);
    fs::read(path).unwrap()
}

/// An ARJ header around `fixed`, as the format writes it.
fn arj_header(fixed: &[u8], name: &str) -> Vec<u8> {
    let mut body = fixed.to_vec();
    body.extend_from_slice(name.as_bytes());
    body.extend_from_slice(&[0, 0]);
    let mut bytes = vec![0x60, 0xea];
    bytes.extend_from_slice(&(body.len() as u16).to_le_bytes());
    bytes.extend_from_slice(&body);
    bytes.extend_from_slice(&crc32fast::hash(&body).to_le_bytes());
    bytes.extend_from_slice(&[0, 0]);
    bytes
}

/// An ARJ archive with one stored file.
fn arj(name: &str, data: &[u8]) -> Vec<u8> {
    let mut fixed = [0_u8; 30];
    fixed[..7].copy_from_slice(&[30, 11, 1, 0, 0, 0, 2]);
    let mut bytes = arj_header(&fixed, "OUTER.ARJ");
    fixed[6] = 0;
    for at in [12, 16] {
        fixed[at..at + 4].copy_from_slice(&(data.len() as u32).to_le_bytes());
    }
    fixed[20..24].copy_from_slice(&crc32fast::hash(data).to_le_bytes());
    bytes.extend(arj_header(&fixed, name));
    bytes.extend_from_slice(data);
    bytes.extend_from_slice(&[0x60, 0xea, 0, 0]);
    bytes
}

#[test]
fn an_arj_archive_opens_inside_a_zip_and_a_zip_inside_it() {
    let folder = Folder::new();
    let inner = fixture("arj/method1.arj");
    let path = folder.write("outer.zip", &zip(&[("old.arj", &inner)]));
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    let doc = nested(&parent, entry(&parent, "old.arj"), &traversal, None).unwrap();
    assert_eq!(doc.capabilities.provider, "arj-rs");
    assert_eq!(
        read_entry(&doc, entry(&doc, "text.txt")).unwrap().len(),
        5631
    );

    let path = folder.write("OUTER.ARJ", &arj("NEW.ZIP", &zip(&[("deep.txt", b"deep")])));
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    assert_eq!(parent.capabilities.provider, "arj-rs");
    let doc = nested(&parent, entry(&parent, "NEW.ZIP"), &traversal, None).unwrap();
    assert_eq!(read_entry(&doc, entry(&doc, "deep.txt")).unwrap(), b"deep");
}

/// The volumes of a set (#1050) are found beside each other in the archive
/// around them, and a set with a password gets it.
#[test]
fn an_arj_set_opens_inside_a_zip_from_any_volume() {
    let folder = Folder::new();
    let read = |name: &str| fixture(&format!("arj/{name}"));
    let path = folder.write(
        "outer.zip",
        &zip(&[
            ("parts.a01", b"another file with this name"),
            ("disks/PARTS.ARJ", &read("parts.arj")),
            ("disks/parts.a01", &read("parts.a01")),
            ("disks/parts.a02", &read("parts.a02")),
            ("locked.arj", &read("locked.arj")),
            ("locked.a01", &read("locked.a01")),
            ("locked.a02", &read("locked.a02")),
            ("alone/parts.a02", &read("parts.a02")),
        ]),
    );
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    for name in ["disks/PARTS.ARJ", "disks/parts.a01", "disks/parts.a02"] {
        let doc = nested(&parent, entry(&parent, name), &traversal, None).unwrap();
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        // No file of the folder is a part of it.
        assert_eq!(doc.source_files(), Vec::<PathBuf>::new());
        let large = read_entry(&doc, entry(&doc, "large.bin")).unwrap();
        assert_eq!(large.len(), 24_000, "{name}");
    }
    let doc = nested(&parent, entry(&parent, "alone/parts.a02"), &traversal, None).unwrap();
    assert!(
        doc.warnings[0].contains("“parts.arj” and “parts.a01” are missing"),
        "{:?}",
        doc.warnings
    );
    assert!(read_entry(&doc, entry(&doc, "noise.bin")).is_ok());
    assert!(read_entry(&doc, entry(&doc, "large.bin")).is_err());

    let password = ArchivePassword::new("secret".into()).unwrap();
    let inner = entry(&parent, "locked.a01");
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let mut request = OpenRequest::new(&policy, &limits, &traversal);
    request.password = Some(&password);
    let doc = builtin_registry()
        .open_nested(&parent, inner, &request)
        .unwrap();
    let large = read_entry(&doc, entry(&doc, "large.bin")).unwrap();
    assert_eq!(large.len(), 24_000);
}

/// The signature of ARJ is two bytes, so only a checked header counts.
#[test]
fn two_bytes_of_arj_do_not_take_a_file_from_another_format() {
    let folder = Folder::new();
    // A TAR whose first name starts with the two bytes.
    let mut block = [0_u8; 512];
    block[..5].copy_from_slice(b"\x60\xeaabc");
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
    let path = folder.write("files.tar", &tar);
    let doc = open(&path, &budget(), None).unwrap();
    assert_eq!(doc.capabilities.provider, "tar-rs");
    let found = detect_file(&path, &budget()).unwrap();
    assert_eq!(found.interpretations.len(), 1, "{found:?}");
}

#[test]
fn a_chm_file_opens_inside_a_zip() {
    let folder = Folder::new();
    let inner = fixture("chm/pages.chm");
    let path = folder.write("outer.zip", &zip(&[("help.chm", &inner)]));
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    let doc = nested(&parent, entry(&parent, "help.chm"), &traversal, None).unwrap();
    assert_eq!(doc.capabilities.provider, "chm-rs");
    assert_eq!(
        read_entry(&doc, entry(&doc, "sub/long.html"))
            .unwrap()
            .len(),
        89_873
    );
    assert_eq!(
        read_entry(&doc, entry(&doc, "index.html")).unwrap().len(),
        64
    );
}
