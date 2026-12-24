//! InstallShield files inside other files, and other files inside them.
use super::*;

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/installshield")
        .join(name);
    fs::read(path).unwrap()
}

#[test]
fn an_installshield_3_archive_opens_inside_a_zip() {
    let folder = Folder::new();
    let path = folder.write("outer.zip", &zip(&[("DATA.Z", &fixture("medium.Z"))]));
    let traversal = budget();
    let parent = open(&path, &traversal, None).unwrap();
    let doc = nested(&parent, entry(&parent, "DATA.Z"), &traversal, None).unwrap();
    assert_eq!(doc.capabilities.provider, "installshield-rs");
    let read = read_entry(&doc, entry(&doc, "README.txt")).unwrap();
    assert_eq!(read.len(), 407);
}
