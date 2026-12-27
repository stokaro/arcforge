//! Raw sectors without the sheet that describes them.
use super::*;

fn alone(name: &str, data: &[u8]) -> (Folder, ArchiveSnapshot) {
    let f = Folder::new();
    let doc = open(&f.write(name, data), &budget(), None).unwrap();
    assert_eq!(doc.capabilities().format.id, "cd-sectors");
    (f, doc)
}

fn paths(doc: &ArchiveSnapshot) -> Vec<&str> {
    doc.entries.iter().map(|e| &*e.name.display).collect()
}

/// The sheet has a pregap for the sound that the sectors alone do not show, so
/// only the data tracks are the same.
#[test]
fn the_tracks_of_a_bin_file_are_found_without_its_sheet() {
    for (sheet, files) in IMAGES {
        let f = Folder::new();
        for (name, packed) in *files {
            f.write(name, &image(packed));
        }
        let whole = open(&f.0.join(sheet), &budget(), None).unwrap();
        for (name, packed) in *files {
            let data = image(packed);
            if !name.ends_with(".bin") || data[..12] != [&[0], &[0xff; 10][..], &[0]].concat() {
                continue;
            }
            let (_f, doc) = alone(name, &data);
            let first = &doc.entries[0];
            let wanted = read_entry(&whole, entry(&whole, &first.name.display)).unwrap();
            assert!(read_entry(&doc, first.id).unwrap() == wanted, "{name}");
            let sound = paths(&doc).iter().any(|path| path.ends_with(".wav"));
            assert_eq!(doc.warnings.len(), usize::from(sound), "{:?}", doc.warnings);
            let stored: u64 = doc.entries.iter().map(|row| row.size).sum();
            assert!(stored > data.len() as u64 * 3 / 4, "{name}");
        }
    }
}

#[test]
fn a_raw_image_opens_as_its_file_system_one_level_down() {
    let (_f, doc) = alone("disc.bin", &image(CUE_MODE1));
    assert_eq!(paths(&doc)[0], "Track 01.iso");
    let inner = nested(&doc, 0, &budget(), None).unwrap();
    assert_eq!(inner.capabilities().format.id, "iso9660");
    assert_eq!(
        read_entry(&inner, entry(&inner, "README.TXT")).unwrap(),
        b"ArcForge optical input\n"
    );
}

#[test]
fn a_cut_raw_image_keeps_its_whole_sectors() {
    let data = image(CUE_MODE1);
    let (_f, doc) = alone("disc.bin", &data[..100 * 2352 + 7]);
    assert_eq!(paths(&doc), ["Track 01.iso"]);
    assert_eq!(doc.entries[0].size, 100 * 2048);
    assert!(
        doc.session
            .damage()
            .unwrap()
            .contains("ends within a sector")
    );
}

/// The twelve bytes of the sync pattern can be a part of other data. A sector
/// has an address and a mode behind them.
#[test]
fn a_sync_pattern_alone_is_no_disc() {
    let data = image(CUE_MODE1);
    let f = Folder::new();
    for (at, value) in [(12, 0xaa), (13, 0x60), (14, 0x75), (15, 0), (15, 3)] {
        let mut other = data[..4704].to_vec();
        other[at] = value;
        let path = f.write("data.bin", &other);
        assert!(open(&path, &budget(), None).is_err(), "{at} {value:#x}");
    }
}

/// Sectors in Mode 2 without contents, each with the form that `form2` gives.
fn mode2(count: u32, form2: impl Fn(u32) -> bool) -> Vec<u8> {
    let bcd = |value: u32| (((value / 10) << 4) | (value % 10)) as u8;
    let mut data = Vec::new();
    for sector in 0..count {
        let at = sector + 150;
        let mut raw = [0; 2352];
        raw[1..11].fill(0xff);
        raw[12..16].copy_from_slice(&[bcd(at / 4500), bcd(at / 75 % 60), bcd(at % 75), 2]);
        let kind = if form2(sector) { 0x20 } else { 0 };
        (raw[18], raw[22]) = (kind, kind);
        data.extend(raw);
    }
    data
}

/// The film of a video disc is a track of its own. A game has films among its
/// files, in the same track.
#[test]
fn a_film_behind_the_files_is_a_track_and_one_among_them_is_not() {
    for (data, wanted) in [
        (
            mode2(400, |n| n >= 230),
            &["Track 01.iso", "Track 02.dat"][..],
        ),
        (mode2(400, |n| n >= 399), &["Track 01.iso", "Track 02.dat"]),
        (mode2(400, |n| n % 8 == 7), &["Track 01.iso"]),
        (mode2(400, |n| (100..200).contains(&n)), &["Track 01.iso"]),
        (mode2(400, |_| true), &["Track 01.dat"]),
    ] {
        let (_f, doc) = alone("disc.bin", &data);
        assert_eq!(paths(&doc), wanted);
        let sectors: u64 = (doc.entries.iter())
            .map(|row| {
                row.size
                    / if row.name.display.ends_with("iso") {
                        2048
                    } else {
                        2324
                    }
            })
            .sum();
        assert_eq!(sectors, 400);
    }
}
