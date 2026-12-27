//! Disc images that keep tracks: CUE sheets, Nero NRG, Alcohol MDS and
//! UltraISO ISZ. research/optical-fixtures/wrappers.py wrote each one around
//! the optical fixtures and checked it with libmirage, isoinfo, bchunk,
//! nrg2iso, mdf2iso and libcdio before packing it.
use super::*;

use sha3::Shake256;
use sha3::digest::{ExtendableOutput as _, Update as _, XofReader};

mod cdg;

macro_rules! disk {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../../../../../tests/fixtures/disk/optical-",
            $name,
            ".gz"
        ))
    };
}

mod raw;
mod sound;
mod split_isz;
mod split_mds;
mod video_cd;

const ISZ_ZLIB: &[u8] = disk!("isz-zlib.isz");
const ISZ_BZIP2: &[u8] = disk!("isz-bzip2.isz");
const MDS_CD: &[u8] = disk!("mds-cd.mds");
const MDS_DVD: &[u8] = disk!("mds-dvd.mds");
const CUE_MODE1: &[u8] = disk!("cue-mode1.bin");
const MOTOROLA: &[u8] = disk!("cue-motorola.bin");
const PLAIN: &[u8] = disk!("plain.iso");
const HDIUTIL: &[u8] = disk!("hdiutil-joliet.iso");
const SESSION2: &[u8] = disk!("session2.iso");

/// Files by name, with their compressed bytes.
type Files = &'static [(&'static str, &'static [u8])];

/// The files of each image, as the image names them.
const IMAGES: &[(&str, Files)] = &[
    (
        "cue-mode1.cue",
        &[
            ("cue-mode1.cue", disk!("cue-mode1.cue")),
            ("cue-mode1.bin", CUE_MODE1),
        ],
    ),
    (
        "cue-split.cue",
        &[
            ("cue-split.cue", disk!("cue-split.cue")),
            ("cue-split-data.bin", disk!("cue-split-data.bin")),
            ("cue-split-audio.bin", disk!("cue-split-audio.bin")),
        ],
    ),
    (
        "cue-cooked.cue",
        &[
            ("cue-cooked.cue", disk!("cue-cooked.cue")),
            ("cue-cooked.bin", disk!("cue-cooked.bin")),
        ],
    ),
    (
        "cue-bare.cue",
        &[
            ("cue-bare.cue", disk!("cue-bare.cue")),
            ("cue-bare.bin", disk!("cue-bare.bin")),
        ],
    ),
    (
        "cue-motorola.cue",
        &[
            ("cue-motorola.cue", disk!("cue-motorola.cue")),
            ("cue-motorola.bin", MOTOROLA),
        ],
    ),
    ("nrg-dao.nrg", &[("nrg-dao.nrg", disk!("nrg-dao.nrg"))]),
    ("nrg-tao.nrg", &[("nrg-tao.nrg", disk!("nrg-tao.nrg"))]),
    (
        "nrg-subchannel.nrg",
        &[("nrg-subchannel.nrg", disk!("nrg-subchannel.nrg"))],
    ),
    (
        "mds-cd.mds",
        &[("mds-cd.mds", MDS_CD), ("mds-cd.mdf", disk!("mds-cd.mdf"))],
    ),
    (
        "mds-sessions.mds",
        &[
            ("mds-sessions.mds", disk!("mds-sessions.mds")),
            ("mds-sessions.mdf", disk!("mds-sessions.mdf")),
        ],
    ),
    (
        "mds-dvd.mds",
        &[
            ("mds-dvd.mds", MDS_DVD),
            ("mds-dvd.mdf", disk!("mds-dvd.mdf")),
        ],
    ),
    ("isz-zlib.isz", &[("isz-zlib.isz", ISZ_ZLIB)]),
    ("isz-bzip2.isz", &[("isz-bzip2.isz", ISZ_BZIP2)]),
];

/// What each track holds and the disc sector of its index 1, as libmirage
/// lays the disc out.
#[derive(Clone, Copy, Debug)]
enum Holds {
    Plain,
    Joliet,
    Session2,
    Audio,
    BigAudio,
    Form2,
}

/// Track files, what each holds and its start sector.
type Tracks = &'static [(&'static str, Holds, u64)];

const TRACKS: &[(&str, Tracks)] = &[
    (
        "cue-mode1.cue",
        &[
            ("Track 01.iso", Holds::Plain, 0),
            ("Track 02.wav", Holds::Audio, 346),
        ],
    ),
    (
        "cue-split.cue",
        &[
            ("Track 01.iso", Holds::Plain, 0),
            ("Track 02.wav", Holds::Audio, 346),
        ],
    ),
    ("cue-cooked.cue", &[("Track 01.iso", Holds::Plain, 0)]),
    ("cue-bare.cue", &[("Track 01.iso", Holds::Plain, 0)]),
    (
        "cue-motorola.cue",
        &[
            ("Track 01.dat", Holds::Form2, 0),
            ("Track 02.aiff", Holds::BigAudio, 180),
        ],
    ),
    (
        "nrg-dao.nrg",
        &[
            ("Track 01.iso", Holds::Plain, 0),
            ("Track 02.wav", Holds::Audio, 346),
        ],
    ),
    ("nrg-tao.nrg", &[("Track 01.iso", Holds::Plain, 0)]),
    (
        "nrg-subchannel.nrg",
        &[
            ("Track 01.iso", Holds::Plain, 0),
            ("Track 02.wav", Holds::Audio, 196),
        ],
    ),
    (
        "mds-cd.mds",
        &[
            ("Track 01.iso", Holds::Plain, 0),
            ("Track 02.wav", Holds::Audio, 346),
        ],
    ),
    (
        "mds-sessions.mds",
        &[
            ("Track 01.iso", Holds::Plain, 0),
            ("Track 02.iso", Holds::Session2, SECOND),
        ],
    ),
    // A DVD track fills its MDF.
    ("mds-dvd.mds", &[("Track 01.iso", Holds::Joliet, 0)]),
];

/// The second session's track: after the first session's 196 sectors, its
/// lead-out, the next lead-in and the track's pregap.
const SECOND: u64 = 196 + 6750 + 4500 + 150;

fn shake(label: &[u8], unit: usize, len: usize) -> Vec<u8> {
    let mut block = vec![0; unit];
    let mut hasher = Shake256::default();
    hasher.update(label);
    XofReader::read(&mut hasher.finalize_xof(), &mut block);
    block.iter().copied().cycle().take(len).collect()
}

/// One second of CD audio, as the generator writes it.
fn audio() -> Vec<u8> {
    shake(b"ArcForge audio", 1009, 75 * 2352)
}

fn form2() -> Vec<u8> {
    shake(b"ArcForge Form 2", 1013, 30 * 2324)
}

fn swapped(samples: &[u8]) -> Vec<u8> {
    samples.chunks(2).flat_map(|s| [s[1], s[0]]).collect()
}

fn wav(samples: &[u8]) -> Vec<u8> {
    let len = u32::try_from(samples.len()).unwrap();
    let mut out = b"RIFF".to_vec();
    out.extend((36 + len).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(44_100u32.to_le_bytes());
    out.extend(176_400u32.to_le_bytes());
    out.extend(4u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(len.to_le_bytes());
    out.extend(samples);
    out
}

fn aiff(samples: &[u8]) -> Vec<u8> {
    let len = u32::try_from(samples.len()).unwrap();
    let mut out = b"FORM".to_vec();
    out.extend((46 + len).to_be_bytes());
    out.extend(b"AIFFCOMM");
    out.extend(18u32.to_be_bytes());
    out.extend(2u16.to_be_bytes());
    out.extend((len / 4).to_be_bytes());
    out.extend(16u16.to_be_bytes());
    out.extend([0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0]);
    out.extend(b"SSND");
    out.extend((8 + len).to_be_bytes());
    out.extend([0; 8]);
    out.extend(samples);
    out
}

fn expected(holds: Holds) -> Vec<u8> {
    match holds {
        Holds::Plain => image(PLAIN),
        Holds::Joliet => image(HDIUTIL),
        Holds::Session2 => image(SESSION2),
        Holds::Audio => wav(&audio()),
        Holds::BigAudio => aiff(&swapped(&audio())),
        Holds::Form2 => form2(),
    }
}

fn files(name: &str) -> Files {
    IMAGES.iter().find(|(n, _)| *n == name).unwrap().1
}

/// Write the files of `name` into a new folder, `change` applied to each
/// one's bytes, and return the folder with the selected file's path.
fn written(name: &str, change: impl Fn(&str, &mut Vec<u8>)) -> (Folder, PathBuf) {
    let f = Folder::new();
    for (file, packed) in files(name) {
        let mut bytes = image(packed);
        change(file, &mut bytes);
        f.write(file, &bytes);
    }
    let path = f.0.join(name);
    (f, path)
}

fn opened(name: &str) -> (Folder, ArchiveSnapshot) {
    let (f, path) = written(name, |_, _| {});
    let doc = open(&path, &budget(), None).unwrap_or_else(|e| panic!("{name}: {e}"));
    (f, doc)
}

fn detail(doc: &ArchiveSnapshot, id: Option<EntryId>, label: &str) -> Option<String> {
    doc.session
        .metadata_properties(id)
        .format_details
        .into_iter()
        .find(|d| d.label == label)
        .map(|d| d.value)
}

fn names(doc: &ArchiveSnapshot) -> Vec<String> {
    doc.entries.iter().map(|e| e.name.display.clone()).collect()
}

#[test]
fn every_track_of_every_image_reads_the_bytes_it_was_written_from() {
    for (name, tracks) in TRACKS {
        let (_f, doc) = opened(name);
        let want: Vec<String> = tracks.iter().map(|t| t.0.to_owned()).collect();
        assert_eq!(names(&doc), want, "{name}");
        assert_eq!(
            detail(&doc, None, "Tracks"),
            Some(tracks.len().to_string()),
            "{name}"
        );
        for (track, holds, start) in *tracks {
            let id = entry(&doc, track);
            let bytes = read_entry(&doc, id).unwrap_or_else(|e| panic!("{name} {track}: {e}"));
            assert!(bytes == expected(*holds), "{name} {track}: not {holds:?}");
            assert_eq!(
                detail(&doc, Some(id), "Start sector"),
                Some(start.to_string()),
                "{name} {track}"
            );
            assert_eq!(
                doc.entry(id).unwrap().size,
                bytes.len() as u64,
                "{name} {track}"
            );
        }
        assert!(!doc.capabilities().format.write, "{name}");
    }
}

#[test]
fn an_isz_image_inflates_zlib_and_bzip2_chunks_to_the_original_image() {
    for (name, codec) in [("isz-zlib.isz", "zlib"), ("isz-bzip2.isz", "bzip2")] {
        let (_f, doc) = opened(name);
        assert_eq!(names(&doc), ["Image.iso"], "{name}");
        let id = entry(&doc, "Image.iso");
        assert!(
            read_entry(&doc, id).unwrap() == expected(Holds::Joliet),
            "{name}"
        );
        let facts = doc.session.metadata_properties(None).format_details;
        assert!(
            facts.iter().any(|d| d.value.contains(codec)),
            "{name}: {facts:?}"
        );
        // A damaged chunk fails its zlib or bzip2 check when read.
        let (_f, path) = written(name, |_, bytes| {
            let at = bytes.len() - 200;
            bytes[at] ^= 0x10;
        });
        let doc = open(&path, &budget(), None).unwrap();
        let err = read_entry(&doc, entry(&doc, "Image.iso")).unwrap_err();
        assert!(
            matches!(err, ArchiveError::InvalidArchive(_)),
            "{name}: {err:?}"
        );
    }
}

#[test]
fn a_data_track_reads_its_file_system_and_files_from_previous_sessions() {
    for name in [
        "cue-mode1.cue",
        "nrg-subchannel.nrg",
        "mds-cd.mds",
        "cue-bare.cue",
    ] {
        let (_f, doc) = opened(name);
        let inner = nested(&doc, entry(&doc, "Track 01.iso"), &budget(), None)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(inner.capabilities().format.id, "iso9660", "{name}");
        assert_eq!(
            read_entry(&inner, entry(&inner, "README.TXT")).unwrap(),
            b"ArcForge optical input\n",
            "{name}"
        );
        assert!(inner.warnings.is_empty(), "{name}: {:?}", inner.warnings);
    }

    // The second session's directory, written at disc sector SECOND, also
    // lists the first session's files where they are, in track 1. The
    // second track holds only its own file and the empty ones.
    let (_f, doc) = opened("mds-sessions.mds");
    let inner = nested(&doc, entry(&doc, "Track 02.iso"), &budget(), None).unwrap();
    assert_eq!(
        read_entry(&inner, entry(&inner, "Session 2.txt")).unwrap(),
        b"Written in the second session.\n"
    );
    assert_eq!(read_entry(&inner, entry(&inner, "BLANK.TXT")).unwrap(), b"");
    assert_eq!(
        read_entry(&inner, entry(&inner, "README.TXT")).unwrap(),
        b"ArcForge optical input\n"
    );
    assert!(inner.warnings.is_empty(), "{:?}", inner.warnings);
    assert!(read_entry(&doc, entry(&doc, "Track 02.iso")).unwrap() == image(SESSION2));
}

#[test]
fn a_raw_sector_that_fails_its_checks_fails_the_read_and_subchannel_bytes_are_skipped() {
    // Sector 20 of the Mode 1 track: its EDC no longer matches.
    let (_f, path) = written("cue-mode1.cue", |file, bytes| {
        if file.ends_with(".bin") {
            bytes[20 * 2352 + 100] ^= 1;
        }
    });
    let doc = open(&path, &budget(), None).unwrap();
    match read_entry(&doc, entry(&doc, "Track 01.iso")) {
        Err(ArchiveError::InvalidArchive(e)) => {
            assert!(e.contains("sector 20 fails its EDC"), "{e}")
        }
        other => panic!("{other:?}"),
    }

    // One at an end does not keep the disc from opening.
    let (_f, path) = written("cue-mode1.cue", |file, bytes| {
        if file.ends_with(".bin") {
            bytes[14] ^= 0x80;
            bytes[2352 + 100] ^= 1;
        }
    });
    let doc = open(&path, &budget(), None).unwrap();
    assert!(read_entry(&doc, entry(&doc, "Track 02.wav")).is_ok());
    assert!(read_entry(&doc, entry(&doc, "Track 01.iso")).is_err());

    // Form 2 sectors may leave their EDC zero; the even ones carry one.
    let (_f, path) = written("cue-motorola.cue", |file, bytes| {
        if file.ends_with(".bin") {
            bytes[3 * 2352 + 100] ^= 1;
        }
    });
    let doc = open(&path, &budget(), None).unwrap();
    let mut want = form2();
    want[3 * 2324 + 76] ^= 1;
    assert!(read_entry(&doc, entry(&doc, "Track 01.dat")).unwrap() == want);
    let (_f, path) = written("cue-motorola.cue", |file, bytes| {
        if file.ends_with(".bin") {
            bytes[4 * 2352 + 100] ^= 1;
        }
    });
    let doc = open(&path, &budget(), None).unwrap();
    match read_entry(&doc, entry(&doc, "Track 01.dat")) {
        Err(ArchiveError::InvalidArchive(e)) => {
            assert!(e.contains("sector 4 fails its EDC"), "{e}")
        }
        other => panic!("{other:?}"),
    }

    // A wrong address is a misplaced sector.
    let (_f, path) = written("nrg-tao.nrg", |_, bytes| bytes[7 * 2352 + 14] ^= 1);
    let doc = open(&path, &budget(), None).unwrap();
    match read_entry(&doc, entry(&doc, "Track 01.iso")) {
        Err(ArchiveError::InvalidArchive(e)) => assert!(e.contains("wrong address"), "{e}"),
        other => panic!("{other:?}"),
    }

    // The 96 bytes after each sector carry no data a track file reads.
    let (_f, path) = written("nrg-subchannel.nrg", |_, bytes| {
        let pregap = 150 * 2448;
        for sector in [0, 5, 195, 196] {
            bytes[pregap + sector * 2448 + 2352..pregap + sector * 2448 + 2448].fill(0xA5);
        }
    });
    let doc = open(&path, &budget(), None).unwrap();
    assert!(read_entry(&doc, entry(&doc, "Track 01.iso")).unwrap() == expected(Holds::Plain));
    assert!(read_entry(&doc, entry(&doc, "Track 02.wav")).unwrap() == expected(Holds::Audio));
}

#[test]
fn a_track_file_changed_after_the_open_ends_the_document() {
    let (f, path) = written("cue-split.cue", |_, _| {});
    let doc = open(&path, &budget(), None).unwrap();
    let mut audio = image(files("cue-split.cue")[2].1);
    audio[0] ^= 1;
    replace(&f.0.join("cue-split-audio.bin"), &audio);
    assert_eq!(
        read_entry(&doc, entry(&doc, "Track 02.wav")),
        Err(ArchiveError::SourceChanged)
    );
}

fn refused(name: &str, change: impl Fn(&str, &mut Vec<u8>), message: &str, unsupported: bool) {
    let (_f, path) = written(name, change);
    let err = match open(&path, &budget(), None) {
        Err(ArchiveError::Unsupported(e)) if unsupported => e,
        Err(ArchiveError::InvalidArchive(e)) if !unsupported => e,
        Err(e) => panic!("{name}: wanted {message}, got {e:?}"),
        Ok(_) => panic!("{name}: accepted {message}"),
    };
    assert!(err.contains(message), "{name}: wanted {message}, got {err}");
}

/// Replace `old` with `new` in a CUE sheet.
fn sheet(old: &'static str, new: &'static str) -> impl Fn(&str, &mut Vec<u8>) {
    move |file, bytes| {
        if file.ends_with(".cue") {
            let text = String::from_utf8(bytes.clone()).unwrap();
            assert!(text.contains(old), "{text}");
            *bytes = text.replacen(old, new, 1).into_bytes();
        }
    }
}

#[test]
fn cue_sheets_refuse_unknown_modes_and_tracks_outside_their_files() {
    refused(
        "cue-mode1.cue",
        sheet("BINARY", "WAVE"),
        "CUE track mode MODE1/2352 in a WAVE or AIFF file",
        true,
    );
    refused(
        "cue-mode1.cue",
        sheet("AUDIO", "UNKNOWN"),
        "CUE track mode UNKNOWN is not supported",
        true,
    );
    refused(
        "cue-mode1.cue",
        sheet("INDEX 01 00:04:46", "INDEX 01 00:09:00"),
        "cue-mode1.bin ends before track 2",
        false,
    );
    refused(
        "cue-mode1.cue",
        sheet("INDEX 00 00:02:46", "INDEX 00 00:05:00"),
        "CUE sheet line",
        false,
    );
    refused(
        "cue-cooked.cue",
        sheet("    INDEX 01 00:00:00\n", ""),
        "CUE track 1 has no index 1",
        false,
    );
    refused(
        "cue-cooked.cue",
        sheet("MODE1/2048", "MODE1/2352"),
        "sync",
        false,
    );
}

#[test]
fn a_cue_sheet_reads_only_files_beside_it() {
    for name in ["../cue-mode1.bin", "/etc/passwd", "sub/cue-mode1.bin"] {
        let (_f, path) = written("cue-mode1.cue", |file, bytes| {
            if file.ends_with(".cue") {
                let text = String::from_utf8(bytes.clone()).unwrap();
                *bytes = text.replacen("cue-mode1.bin", name, 1).into_bytes();
            }
        });
        match open(&path, &budget(), None) {
            Err(ArchiveError::SidecarDenied { selectable, .. }) => assert!(!selectable, "{name}"),
            other => panic!("{name}: {:?}", other.map(|d| names(&d))),
        }
    }
    let (f, path) = written("cue-mode1.cue", |_, _| {});
    fs::remove_file(f.0.join("cue-mode1.bin")).unwrap();
    assert!(open(&path, &budget(), None).is_err());
}

#[test]
fn nrg_mds_and_isz_refuse_what_they_cannot_read() {
    // The Nero cue chunk must name each disc-at-once track.
    refused(
        "nrg-dao.nrg",
        |_, bytes| {
            let at = bytes.windows(4).rposition(|w| w == b"CUEX").unwrap();
            // Track 2's index 1 entry becomes track 3's.
            bytes[at + 8 + 4 * 8 + 1] = 3;
        },
        "Nero cue chunk without track 2",
        false,
    );
    // A track mode Nero does not write.
    refused(
        "nrg-tao.nrg",
        |_, bytes| {
            let at = bytes.windows(4).rposition(|w| w == b"ETNF").unwrap();
            bytes[at + 8 + 11] = 0x42;
        },
        "unknown Nero track mode 0x42",
        false,
    );
    // DAEMON Tools' encrypted MDX descriptors are version 2.
    refused(
        "mds-cd.mds",
        |file, bytes| {
            if file.ends_with(".mds") {
                bytes[16] = 2;
            }
        },
        "MDS version 2.3 is not supported",
        true,
    );
    // The MDF ends before the audio track does.
    refused(
        "mds-cd.mds",
        |file, bytes| {
            if file.ends_with(".mdf") {
                bytes.truncate(bytes.len() - 2352);
            }
        },
        "MDS track 2 goes past the end of its MDF",
        false,
    );
    refused(
        "isz-zlib.isz",
        |_, bytes| bytes[16] = 1,
        "Encrypted ISZ images are not supported",
        true,
    );
    refused(
        "isz-zlib.isz",
        |_, bytes| bytes[39] = 64,
        "invalid ISZ segment table",
        false,
    );
    // Chunks hold whole sectors.
    refused(
        "isz-zlib.isz",
        |_, bytes| bytes[30] ^= 1,
        "invalid ISZ chunk size",
        false,
    );
}
