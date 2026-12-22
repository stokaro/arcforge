//! MDS v1.3 layouts also read in research/optical-fixtures/check_sets.py.
use super::*;

const TRACK: usize = 112;
const CUT: usize = 93 * 2048;

fn write_u32(b: &mut [u8], at: usize, n: u32) {
    b[at..at + 4].copy_from_slice(&n.to_le_bytes());
}

fn names_at(b: &mut Vec<u8>, at: usize) {
    b.truncate(at);
    b.resize(at + 32, 0);
    for (i, name) in [b"part1.mdf\0", b"part2.mdf\0"].iter().enumerate() {
        let start = u32::try_from(b.len()).unwrap();
        write_u32(b, at + i * 16, start);
        b.extend_from_slice(*name);
    }
}

fn dvd() -> (Vec<u8>, Vec<u8>) {
    let mut b = image(MDS_DVD);
    write_u32(&mut b, 88 + 4, 256);
    write_u32(&mut b, TRACK + 12, 256);
    write_u32(&mut b, TRACK + 48, 2);
    names_at(&mut b, TRACK + 80);
    let len = 256 * 2048;
    (b, shake(b"ArcForge split DVD", len, len))
}

#[test]
fn split_dvd_combines_sectors_and_detects_a_changed_second_part() {
    let (b, data) = dvd();
    let f = Folder::new();
    let mds = f.write("Disc.mds", &b);
    f.write("part1.mdf", &data[..CUT]);
    assert!(open(&mds, &budget(), None).is_err());
    let last = f.write("part2.mdf", &data[CUT..]);
    let doc = open(&mds, &budget(), None).unwrap();
    assert_eq!(doc.source_files().len(), 3);
    let id = entry(&doc, "Track 01.iso");
    assert!(read_entry(&doc, id).unwrap() == data);
    let stopped = budget();
    stopped.cancellation().cancel();
    assert!(matches!(
        open(&mds, &stopped, None),
        Err(ArchiveError::Cancelled)
    ));
    replace(&last, &vec![0; data.len() - CUT]);
    assert_eq!(read_entry(&doc, id), Err(ArchiveError::SourceChanged));
}

#[test]
fn split_dvd_refuses_partial_sectors_and_false_tables() {
    let (b, data) = dvd();
    for cut in [0, CUT - 1, data.len()] {
        let f = Folder::new();
        let mds = f.write("Disc.mds", &b);
        f.write("part1.mdf", &data[..cut]);
        f.write("part2.mdf", &data[cut..]);
        assert!(open(&mds, &budget(), None).is_err(), "cut {cut}");
    }
    let f = Folder::new();
    f.write("part1.mdf", &data[..CUT]);
    f.write("part2.mdf", &data[CUT..]);
    for (offset, value) in [
        (TRACK + 48, 0),
        (TRACK + 48, u32::MAX),
        (TRACK + 52, u32::MAX),
        (TRACK + 12, 255),
        (TRACK + 12, 257),
        (TRACK + 80 + 16, 224),
    ] {
        let mut bad = b.clone();
        write_u32(&mut bad, offset, value);
        let mds = f.write("Disc.mds", &bad);
        assert!(
            open(&mds, &budget(), None).is_err(),
            "field {offset} = {value}"
        );
    }
}

fn two_tracks() -> Vec<u8> {
    let mut b = image(MDS_CD);
    let first = TRACK + 3 * 80;
    let second = first + 80;
    write_u32(&mut b, 88, 0);
    write_u32(&mut b, 88 + 4, 150);
    for (track, sector, footer) in [(first, 0, 528), (second, 75, 544)] {
        b[track] = 0xa9;
        b[track + 2] = 0x10;
        write_u32(&mut b, track + 36, sector);
        b[track + 40..track + 48].fill(0);
        write_u32(&mut b, track + 52, footer);
    }
    for at in [512, 520] {
        write_u32(&mut b, at, 0);
        write_u32(&mut b, at + 4, 75);
    }
    names_at(&mut b, 528);
    b
}

#[test]
fn the_last_part_can_also_start_an_unrelated_data_track() {
    let mut b = two_tracks();
    let first = TRACK + 3 * 80;
    let second = first + 80;
    write_u32(&mut b, first + 48, 2);
    b[second] = 0xaa;
    b[second + 2] = 0x14;
    b[second + 16..second + 18].copy_from_slice(&2048u16.to_le_bytes());
    write_u32(&mut b, second + 40, 25 * 2352);
    let pcm = audio();
    let data = vec![7u8; 75 * 2048];
    let f = Folder::new();
    let mds = f.write("Disc.mds", &b);
    f.write("part1.mdf", &pcm[..50 * 2352]);
    let mut tail = pcm[50 * 2352..].to_vec();
    tail.extend(&data);
    f.write("part2.mdf", &tail);
    let doc = open(&mds, &budget(), None).unwrap();
    assert!(read_entry(&doc, entry(&doc, "Track 01.wav")).unwrap() == wav(&pcm));
    assert!(read_entry(&doc, entry(&doc, "Track 02.iso")).unwrap() == data);
}

#[test]
fn a_split_track_must_reach_its_last_file() {
    let mut b = two_tracks();
    write_u32(&mut b, TRACK + 3 * 80 + 48, 2);
    let f = Folder::new();
    let mds = f.write("Disc.mds", &b);
    f.write("part1.mdf", &audio());
    f.write("part2.mdf", &audio());
    assert!(matches!(
        open(&mds, &budget(), None),
        Err(ArchiveError::InvalidArchive(_))
    ));
}

#[test]
fn distinct_cd_files_use_local_offsets_and_cannot_alias() {
    let b = two_tracks();
    let f = Folder::new();
    let mds = f.write("CD.mds", &b);
    let data = audio();
    let mut reversed = data.clone();
    reversed.reverse();
    let first = f.write("part1.mdf", &data);
    let last = f.write("part2.mdf", &reversed);
    {
        let doc = open(&mds, &budget(), None).unwrap();
        for (name, expected) in [("Track 01.wav", &data), ("Track 02.wav", &reversed)] {
            let sound = entry(&doc, name);
            assert!(read_entry(&doc, sound).unwrap() == wav(expected));
        }
    }
    std::fs::remove_file(&last).unwrap();
    std::fs::hard_link(first, last).unwrap();
    assert!(open(&mds, &budget(), None).is_err());
}
