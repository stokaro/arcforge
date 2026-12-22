use super::*;

#[test]
fn a_volume_name_never_separates_folders_or_stays_empty() {
    let name = |name| String::from_utf16(&volume_name(name)).unwrap();
    assert_eq!(name("Caf\u{e9}: a/b.zip"), "Cafe\u{301}- a-b.zip");
    assert_eq!(name(" \u{1}\n "), "Archive");
    assert_eq!(volume_name(&"\u{1d6}".repeat(200)).len(), 255);
}

#[test]
fn a_date_outside_the_range_of_the_volume_takes_the_nearest_one() {
    assert_eq!(date(0), 2_082_844_800);
    assert_eq!(date(-3_000_000_000), 1);
    assert_eq!(date(i64::MIN), 1);
    assert_eq!(date(9_000_000_000), u32::MAX);
    assert_eq!(date(i64::MAX), u32::MAX);
}
