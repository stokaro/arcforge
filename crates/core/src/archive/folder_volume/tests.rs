use super::*;

#[test]
fn a_volume_name_never_separates_folders_or_stays_empty() {
    let name = |name| String::from_utf16(&volume_name(name)).unwrap();
    assert_eq!(name("Caf\u{e9}: a/b.zip"), "Cafe\u{301}- a-b.zip");
    assert_eq!(name(" \u{1}\n "), "Archive");
    assert_eq!(volume_name(&"\u{1d6}".repeat(200)).len(), 255);
}
