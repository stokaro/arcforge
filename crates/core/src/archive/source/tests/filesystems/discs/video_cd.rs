//! ISO directory on the first track, MPEG payload in another file after a gap.
use super::*;

const START: u32 = 196 + 150;
const FRAMES: u32 = 30;
const FILE: &str = "AVSEQ01.DAT";

fn video(start: u32, length: u32, xa: bool, damage: bool) -> (Folder, ArchiveSnapshot) {
    let f = Folder::new();
    let mut iso = image(PLAIN);
    let at = iso.windows(12).position(|w| w == b"README.TXT;1").unwrap() - 33;
    iso[at..24 * 2048].fill(0);
    // XA records on a VCD have an ISO length measured in 2048-byte
    // sectors. The Form 2 payload is 2324 bytes per sector.
    let record = &mut iso[at..at + 60];
    record[0] = 60;
    for (i, n) in [(2, start), (10, length)] {
        record[i..i + 4].copy_from_slice(&n.to_le_bytes());
        record[i + 4..i + 8].copy_from_slice(&n.to_be_bytes());
    }
    record[18..25].copy_from_slice(&[125, 1, 1, 0, 0, 0, 0]);
    record[28..33].copy_from_slice(&[1, 0, 0, 1, 13]);
    record[33..46].copy_from_slice(b"AVSEQ01.DAT;1");
    if xa {
        record[50..55].copy_from_slice(&[0x15, 0x55, b'X', b'A', 1]);
    }
    f.write("Data.iso", &iso);
    let mut mpeg = image(MOTOROLA);
    mpeg.truncate(FRAMES as usize * 2352);
    if damage {
        mpeg[4 * 2352 + 88] ^= 1;
    }
    f.write("Video.bin", &mpeg);
    let cue = f.write(
        "Video.cue",
        br#"FILE "Data.iso" BINARY
 TRACK 01 MODE1/2048
 INDEX 01 00:00:00
FILE "Video.bin" BINARY
 TRACK 02 MODE2/2352
 PREGAP 00:02:00
 INDEX 01 00:00:00
"#,
    );
    let doc = open(&cue, &budget(), None).unwrap();
    (f, doc)
}

fn files(doc: &ArchiveSnapshot) -> ArchiveSnapshot {
    nested(doc, entry(doc, "Track 01.iso"), &budget(), None).unwrap()
}

#[test]
fn the_disc_has_xa_files_but_the_individual_tracks_stay_separate() {
    let (f, doc) = video(START, FRAMES * 2048, true, false);
    let inner = files(&doc);
    let id = entry(&inner, FILE);
    assert!(inner.warnings.is_empty(), "{:?}", inner.warnings);
    assert!(read_entry(&inner, id).unwrap() == form2());
    assert!(read_entry(&doc, entry(&doc, "Track 02.dat")).unwrap() == form2());
    assert!(
        read_entry(&doc, entry(&doc, "Track 01.iso")).unwrap()
            == fs::read(f.0.join("Data.iso")).unwrap()
    );
    // Changing only the other file invalidates the nested file system.
    fs::write(f.0.join("Video.bin"), b"short").unwrap();
    assert!(matches!(
        read_entry(&inner, id),
        Err(ArchiveError::SourceChanged)
    ));
}

#[test]
fn the_disc_view_checks_full_raw_sectors_and_honors_stream_limits() {
    let (_f, doc) = video(START, FRAMES * 2048, true, true);
    let inner = files(&doc);
    let result = read_entry(&inner, entry(&inner, FILE));
    assert!(
        matches!(result, Err(ArchiveError::InvalidArchive(e)) if e.contains("sector 4 fails its EDC"))
    );

    let (_f, doc) = video(START, FRAMES * 2048, true, false);
    let inner = files(&doc);
    let id = entry(&inner, FILE);
    let run = |limit: u64, cancel: &CancellationToken| -> Result<(), ArchiveError> {
        let limits = StreamLimits {
            max_read_bytes: limit,
            ..StreamLimits::default()
        };
        let mut stream = begin_stream(&inner, &limits, cancel)?;
        stream.preflight_entries(&mut std::iter::once(id))?;
        stream.copy_entry(id, &mut std::io::sink(), &mut |_| {})?;
        stream.finish()?;
        Ok(())
    };
    let cancel = CancellationToken::new();
    assert!(matches!(
        run(u64::from(FRAMES) * 2352 - 1, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));
    cancel.cancel();
    assert!(matches!(
        run(u64::MAX, &cancel),
        Err(ArchiveError::Cancelled)
    ));
}

#[test]
fn absent_sectors_wrong_forms_and_partial_xa_records_never_export_substitute_bytes() {
    for (start, length, xa) in [
        (START - 1, 2048, true),
        (START + 1, FRAMES * 2048, true),
        (START, 2048, false),
        (START, 2047, true),
        (37, 2048, true),
    ] {
        let (_f, doc) = video(start, length, xa, false);
        let inner = files(&doc);
        let id = entry(&inner, FILE);
        assert!(read_entry(&inner, id).is_err(), "{start} {length} {xa}");
        assert!(!inner.entry(id).unwrap().warnings.is_empty());
        assert!(!inner.warnings.is_empty());
    }
}

#[test]
fn an_extent_can_cross_an_adjacent_track_but_not_its_pregap() {
    for gap in ["", " PREGAP 00:00:01\n"] {
        let f = Folder::new();
        let mut iso = image(PLAIN);
        let at = iso.windows(12).position(|w| w == b"README.TXT;1").unwrap() - 33;
        for (i, n) in [(at + 2, 195u32), (at + 10, 2051)] {
            iso[i..i + 4].copy_from_slice(&n.to_le_bytes());
            iso[i + 4..i + 8].copy_from_slice(&n.to_be_bytes());
        }
        let tail = b"end";
        iso[195 * 2048..].fill(42);
        f.write("First.iso", &iso);
        let mut second = vec![0; 2048];
        second[..3].copy_from_slice(tail);
        f.write("Last.iso", &second);
        let cue = f.write(
            "Two.cue",
            format!(
                "FILE \"First.iso\" BINARY\n TRACK 01 MODE1/2048\n INDEX 01 00:00:00\n\
             FILE \"Last.iso\" BINARY\n TRACK 02 MODE1/2048\n{gap} INDEX 01 00:00:00\n"
            )
            .as_bytes(),
        );
        let doc = open(&cue, &budget(), None).unwrap();
        let inner = files(&doc);
        if gap.is_empty() {
            let mut expected = vec![42; 2048];
            expected.extend(tail);
            assert_eq!(
                read_entry(&inner, entry(&inner, "README.TXT")).unwrap(),
                expected
            );
        } else {
            assert!(read_entry(&inner, entry(&inner, "README.TXT")).is_err());
            assert!(!inner.warnings.is_empty());
        }
    }
}

#[test]
fn a_partial_slice_cannot_see_other_tracks() {
    let (_f, doc) = video(START, FRAMES * 2048, true, false);
    let inner = files(&doc);
    let source = &inner.origin.as_ref().unwrap().source;
    assert_eq!(source.disc_tracks().len(), 2);
    for offset in [0, 1] {
        let part = SourceSlice::new(Arc::clone(source), offset, source.len() - 1).unwrap();
        assert!(part.disc_tracks().is_empty());
    }
}

#[test]
fn opening_the_iso_alone_keeps_unrelated_files_and_empty_xa_records() {
    for size in [FRAMES * 2048, 0] {
        let (f, _) = video(START, size, true, false);
        let doc = open(&f.0.join("Data.iso"), &budget(), None).unwrap();
        assert!(names(&doc).iter().any(|name| name == "BLANK.TXT"));
        if size == 0 {
            assert_eq!(read_entry(&doc, entry(&doc, FILE)).unwrap(), b"");
            assert!(doc.warnings.is_empty());
        } else {
            assert!(read_entry(&doc, entry(&doc, FILE)).is_err());
            assert_eq!(doc.warnings.len(), 1);
        }
    }
}

#[test]
fn a_sector_rejected_after_read_counts_as_input_only() {
    let (_f, doc) = video(START, FRAMES * 2048, true, true);
    for (inner, name) in [(&files(&doc), FILE), (&doc, "Track 02.dat")] {
        let id = entry(inner, name);
        let cancel = CancellationToken::new();
        let mut stream = begin_stream(inner, &StreamLimits::default(), &cancel).unwrap();
        let mut bytes = Vec::new();
        assert!(matches!(
            stream.copy_entry(id, &mut bytes, &mut |_| {}),
            Err(ArchiveError::InvalidArchive(_))
        ));
        assert_eq!(bytes.len(), 4 * 2324);
        assert_eq!(stream.totals().bytes_read, 5 * 2352);
    }
}

#[test]
fn equal_length_tracks_keep_distinct_source_identities() {
    let (f, _) = video(START, FRAMES * 2048, true, false);
    let mut second = image(PLAIN);
    second[90 * 2048] ^= 1;
    f.write("Second.iso", &second);
    let cue = f.write(
        "Equal.cue",
        br#"FILE "Data.iso" BINARY
 TRACK 01 MODE1/2048
 INDEX 01 00:00:00
FILE "Second.iso" BINARY
 TRACK 02 MODE1/2048
 INDEX 01 00:00:00
"#,
    );
    let doc = open(&cue, &budget(), None).unwrap();
    let inner = files(&doc);
    let source = &inner.origin.as_ref().unwrap().source;
    let tracks = source.disc_tracks();
    assert_eq!(tracks.len(), 2);
    for (i, track) in tracks.iter().enumerate() {
        let label = format!("Track {:02}.iso", i + 1);
        assert!(matches!(track.identity().layers.as_slice(),
            [..,SourceLayer::Entry{entry_id,name,..},SourceLayer::LogicalDisk{..}]
                if *entry_id==entry(&doc,&label) && *name==label));
    }
    assert_eq!(tracks[0].identity(), source.identity());
    assert_ne!(tracks[0].identity(), tracks[1].identity());
}

#[test]
fn the_disc_table_is_included_in_the_traversal_budget() {
    let (_f, doc) = video(START, FRAMES * 2048, true, false);
    let inner = files(&doc);
    assert!(inner.session.map_bytes() >= 2 * size_of::<Arc<dyn ReadSource>>() as u64);
}
