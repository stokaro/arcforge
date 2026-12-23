//! CUE sheets of audio discs saved as WAVE and AIFF files (#977). The
//! independent check is research/optical-fixtures/check_sound.py.
use super::*;

const FRAME: usize = 2352;

/// `frames` CD frames of sound, different for each `label`.
fn pcm(label: &str, frames: usize) -> Vec<u8> {
    shake(label.as_bytes(), FRAME * 7, FRAME * frames)
}

fn chunk(id: &[u8; 4], size: u32, body: &[u8]) -> Vec<u8> {
    let mut chunk = id.to_vec();
    chunk.extend(size.to_le_bytes());
    chunk.extend(body);
    if !body.len().is_multiple_of(2) {
        chunk.push(0);
    }
    chunk
}

fn format(tag: u16, channels: u16, rate: u32, bits: u16) -> Vec<u8> {
    let block = channels * bits / 8;
    let mut f = tag.to_le_bytes().to_vec();
    f.extend(channels.to_le_bytes());
    f.extend(rate.to_le_bytes());
    f.extend((rate * u32::from(block)).to_le_bytes());
    f.extend(block.to_le_bytes());
    f.extend(bits.to_le_bytes());
    f
}

fn riff(chunks: &[Vec<u8>]) -> Vec<u8> {
    let body = chunks.concat();
    let mut file = b"RIFF".to_vec();
    file.extend((body.len() as u32 + 4).to_le_bytes());
    file.extend(b"WAVE");
    file.extend(body);
    file
}

/// A file as an audio editor writes it, with other chunks around the sound.
fn edited(samples: &[u8]) -> Vec<u8> {
    let mut extended = format(0xfffe, 2, 44_100, 16);
    extended.extend([22, 0, 16, 0, 3, 0, 0, 0, 1, 0]);
    extended.extend(*b"\0\0\0\0\x10\0\x80\0\0\xaa\0\x38\x9b\x71");
    riff(&[
        chunk(b"JUNK", 3, b"odd"),
        chunk(b"fmt ", extended.len() as u32, &extended),
        chunk(b"data", samples.len() as u32, samples),
        chunk(b"LIST", 4, b"INFO"),
    ])
}

fn plain(tag: u16, channels: u16, rate: u32, bits: u16) -> Vec<u8> {
    let f = format(tag, channels, rate, bits);
    riff(&[
        chunk(b"fmt ", 16, &f),
        chunk(b"data", FRAME as u32, &pcm("plain", 1)),
    ])
}

fn sound_of(doc: &ArchiveSnapshot, track: &str) -> Vec<u8> {
    let bytes = read_entry(doc, entry(doc, track)).unwrap();
    let samples = bytes[44..].to_vec();
    assert!(bytes == wav(&samples), "{track}: header");
    samples
}

fn error(sheet: &[u8], files: &[(&str, &[u8])]) -> ArchiveError {
    let f = Folder::new();
    for (name, bytes) in files {
        f.write(name, bytes);
    }
    match open(&f.write("Disc.cue", sheet), &budget(), None) {
        Err(error) => error,
        Ok(doc) => panic!("opened {:?}", names(&doc)),
    }
}

#[test]
fn one_wave_file_for_the_disc_gives_every_sample_to_a_track() {
    let f = Folder::new();
    // As Exact Audio Copy writes it on a Central European Windows: "Živě".
    let cue = f.write(
        "Koncert.cue",
        b"REM COMMENT \"ExactAudioCopy v1.6\"\r\nPERFORMER \"\x8eiv\xec\"\r\nTITLE \"The \"Best\" of\"\r\nFILE \"Koncert.wav\" WAVE\r\n  TRACK 01 AUDIO\r\n    TITLE \"\x8eiv\xec\"\r\n    INDEX 01 00:00:00\r\n  TRACK 02 AUDIO\r\n    INDEX 00 00:00:20\r\n    INDEX 01 00:00:30\r\n  TRACK 03 AUDIO\r\n    INDEX 01 00:00:40\r\n    INDEX 02 00:00:45\r\n",
    );
    // The recording ends between two CD frames.
    let mut samples = pcm("concert", 50);
    samples.extend([1; 400]);
    f.write("Koncert.wav", &edited(&samples));
    let doc = open(&cue, &budget(), None).unwrap();
    assert_eq!(
        names(&doc),
        ["Track 01.wav", "Track 02.wav", "Track 03.wav"]
    );
    let tracks: Vec<Vec<u8>> = names(&doc).iter().map(|t| sound_of(&doc, t)).collect();
    // Track 1 goes on to index 1 of track 2.
    assert_eq!(tracks[0].len(), 30 * FRAME);
    assert_eq!(tracks[1].len(), 10 * FRAME);
    assert!(tracks.concat() == samples);
    let second = entry(&doc, "Track 02.wav");
    let detail = |label| detail(&doc, Some(second), label);
    assert_eq!(detail("Start sector").as_deref(), Some("30"));
    assert_eq!(detail("Pregap sectors").as_deref(), Some("10"));
    assert_eq!(detail("Image file").as_deref(), Some("Koncert.wav"));
}

#[test]
fn one_file_per_track_with_the_pregaps_at_the_end_of_the_file_before() {
    let f = Folder::new();
    let cue = f.write(
        "Album.cue",
        b"FILE \"01.wav\" WAVE\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n TRACK 02 AUDIO\n INDEX 00 00:00:08\nFILE \"02.wav\" WAVE\n INDEX 01 00:00:00\n TRACK 03 AUDIO\n INDEX 00 00:00:05\nFILE \"03.wav\" WAVE\n INDEX 01 00:00:00\n",
    );
    let sounds = [pcm("1", 10), pcm("2", 6), pcm("3", 4)];
    for (i, sound) in sounds.iter().enumerate() {
        f.write(&format!("0{}.wav", i + 1), &edited(sound));
    }
    let doc = open(&cue, &budget(), None).unwrap();
    assert_eq!(
        names(&doc),
        ["Track 01.wav", "Track 02.wav", "Track 03.wav"]
    );
    for (track, sound) in names(&doc).iter().zip(&sounds) {
        assert!(sound_of(&doc, track) == *sound, "{track}");
    }
    let third = entry(&doc, "Track 03.wav");
    assert_eq!(
        detail(&doc, Some(third), "Start sector").as_deref(),
        Some("16")
    );
}

#[test]
fn sound_before_the_first_track_becomes_track_0() {
    let samples = pcm("hidden", 200);
    let mut silent = vec![0; 150 * FRAME];
    silent.extend(pcm("song", 50));
    let open_at = |start: &str, kind: &str, file: &[u8]| {
        let f = Folder::new();
        let sheet =
            format!("FILE \"a\" {kind}\nTRACK 01 AUDIO\nINDEX 00 00:00:00\nINDEX 01 00:{start}\n");
        f.write("a", file);
        let doc = open(&f.write("a.cue", sheet.as_bytes()), &budget(), None).unwrap();
        (f, doc)
    };
    let image = |kind: &str, samples: &[u8]| match kind {
        "WAVE" => edited(samples),
        _ => samples.to_vec(),
    };
    for kind in ["WAVE", "BINARY"] {
        for (start, frames) in [("02:01", 151), ("00:33", 33)] {
            let (_f, doc) = open_at(start, kind, &image(kind, &samples));
            assert_eq!(names(&doc), ["Track 00.wav", "Track 01.wav"], "{kind}");
            let hidden = sound_of(&doc, "Track 00.wav");
            assert_eq!(hidden.len(), frames * FRAME);
            assert!([hidden, sound_of(&doc, "Track 01.wav")].concat() == samples);
            assert_eq!(
                detail(&doc, Some(entry(&doc, "Track 00.wav")), "Start sector"),
                Some(format!("-{frames}"))
            );
            assert_eq!(detail(&doc, None, "Tracks").as_deref(), Some("1"));
        }
        // Every CD has two seconds of silence there.
        let (_f, doc) = open_at("02:00", kind, &image(kind, &silent));
        assert_eq!(names(&doc), ["Track 01.wav"], "{kind}");
        let first = entry(&doc, "Track 01.wav");
        assert_eq!(
            detail(&doc, Some(first), "Pregap sectors").as_deref(),
            Some("150")
        );
    }
}

/// The other two ways to cut a disc into files: each pregap at the start of
/// its track's file, and a hidden song in a file of its own.
#[test]
fn pregaps_at_the_start_of_a_file_or_in_their_own_file_are_kept() {
    let f = Folder::new();
    let cue = f.write(
        "Album.cue",
        b"FILE \"00.wav\" WAVE\n TRACK 01 AUDIO\n INDEX 00 00:00:00\nFILE \"01.wav\" WAVE\n INDEX 01 00:00:00\nFILE \"02.wav\" WAVE\n TRACK 02 AUDIO\n INDEX 00 00:00:00\n INDEX 01 00:00:04\n",
    );
    let mut first = pcm("1", 10);
    // The file ends between two CD frames.
    first.extend([7; 40]);
    let second = pcm("2", 9);
    f.write("00.wav", &edited(&pcm("0", 5)));
    f.write("01.wav", &edited(&first));
    f.write("02.wav", &edited(&second));
    let doc = open(&cue, &budget(), None).unwrap();
    assert_eq!(
        names(&doc),
        ["Track 00.wav", "Track 01.wav", "Track 02.wav"]
    );
    assert!(sound_of(&doc, "Track 00.wav") == pcm("0", 5));
    let joined = [&first, &second[..4 * FRAME]].concat();
    assert!(sound_of(&doc, "Track 01.wav") == joined);
    assert!(sound_of(&doc, "Track 02.wav") == second[4 * FRAME..]);
    let of = |track, label| detail(&doc, Some(entry(&doc, track)), label);
    assert_eq!(
        of("Track 01.wav", "Image file").as_deref(),
        Some("01.wav, 02.wav")
    );
    assert_eq!(of("Track 01.wav", "Sectors").as_deref(), Some("14"));
    assert_eq!(of("Track 02.wav", "Start sector").as_deref(), Some("14"));
    // The same with images that have no header between the tracks.
    let f = Folder::new();
    let cue = f.write(
        "Album.cue",
        b"FILE 1 BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nFILE 2 BINARY\nTRACK 02 AUDIO\nINDEX 00 00:00:00\nINDEX 01 00:00:04\n",
    );
    f.write("1", &pcm("1", 10));
    f.write("2", &second);
    let doc = open(&cue, &budget(), None).unwrap();
    let joined = [&pcm("1", 10), &second[..4 * FRAME]].concat();
    assert!(sound_of(&doc, "Track 01.wav") == joined);
}

#[test]
fn a_long_header_does_not_hide_a_sheet() {
    let title = "A very long title ".repeat(40);
    let sheet = format!(
        "REM COMMENT \"ExactAudioCopy v1.6\"\nPERFORMER \"Somebody\"\nTITLE \"{title}\"\nFILE a.wav WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n"
    );
    let f = Folder::new();
    f.write("a.wav", &edited(&pcm("long", 2)));
    let doc = open(&f.write("a.cue", sheet.as_bytes()), &budget(), None).unwrap();
    assert_eq!(names(&doc), ["Track 01.wav"]);
    for text in [
        format!("REM {title}\r\nTITLE Build\r\nECHO done\r\n"),
        // One paragraph that the probe cuts, after a title.
        format!("Title \"Meeting notes\"\nPresent: {title}\n"),
    ] {
        assert!(matches!(
            open(&f.write("a.txt", text.as_bytes()), &budget(), None),
            Err(ArchiveError::Unsupported(message)) if message.contains("no registered provider")
        ));
    }
}

/// A Nero image, version 2, with the sound of each session's tracks: its
/// stored pregap and its frames.
fn nero(samples: &[u8], sessions: &[&[(usize, usize)]]) -> Vec<u8> {
    let (mut image, mut list, mut number) = (samples.to_vec(), Vec::new(), 1);
    let (mut at, mut disc) = (0, 0i32);
    let mut chunk = |id: &[u8; 4], body: &[u8]| {
        list.extend(id);
        list.extend((body.len() as u32).to_be_bytes());
        list.extend(body);
    };
    for tracks in sessions {
        let mut cues = Vec::new();
        let mut blocks = vec![0; 20];
        blocks.extend([number, number + tracks.len() as u8 - 1]);
        for (k, &(pregap, frames)) in tracks.iter().enumerate() {
            // The first two seconds before track 1 are before sector 0.
            disc += pregap as i32 - if at == 0 && k == 0 { 150 } else { 0 };
            cues.extend([1, number, 1, 0]);
            cues.extend(disc.to_be_bytes());
            let mut block = [0; 42];
            block[12..14].copy_from_slice(&(FRAME as u16).to_be_bytes());
            block[14] = 7;
            for (i, offset) in [at, at + pregap, at + pregap + frames].iter().enumerate() {
                let offset = (*offset * FRAME) as u64;
                block[18 + 8 * i..26 + 8 * i].copy_from_slice(&offset.to_be_bytes());
            }
            blocks.extend(block);
            at += pregap + frames;
            disc += frames as i32;
            number += 1;
        }
        chunk(b"CUEX", &cues);
        chunk(b"DAOX", &blocks);
        chunk(b"SINF", &(tracks.len() as u32).to_be_bytes());
    }
    chunk(b"END!", &[]);
    let start = image.len() as u64;
    image.extend(list);
    image.extend(b"NER5");
    image.extend(start.to_be_bytes());
    image
}

#[test]
fn a_nero_image_keeps_its_pregaps_and_leaves_out_the_lead_in_of_a_session() {
    // Three hundred frames before track 1, of which 150 follow sector 0.
    let samples = pcm("nero", 600);
    let f = Folder::new();
    let image = nero(&samples, &[&[(300, 100), (20, 30)], &[(100, 50)]]);
    let doc = open(&f.write("a.nrg", &image), &budget(), None).unwrap();
    assert_eq!(
        names(&doc),
        [
            "Track 00.wav",
            "Track 01.wav",
            "Track 02.wav",
            "Track 03.wav"
        ]
    );
    let frames = |from: usize, to: usize| &samples[from * FRAME..to * FRAME];
    assert!(sound_of(&doc, "Track 00.wav") == frames(0, 300));
    assert!(sound_of(&doc, "Track 01.wav") == frames(300, 420));
    assert!(sound_of(&doc, "Track 02.wav") == frames(420, 450));
    assert!(sound_of(&doc, "Track 03.wav") == frames(550, 600));
    let start = |track| detail(&doc, Some(entry(&doc, track)), "Start sector").unwrap();
    assert_eq!(start("Track 00.wav"), "-150");
    assert_eq!(start("Track 01.wav"), "150");
    assert_eq!(start("Track 02.wav"), "270");
}

#[test]
fn a_pregap_in_the_other_byte_order_is_named_and_not_turned_into_noise() {
    let hidden = pcm("hidden", 4);
    let (first, second) = (pcm("1", 6), pcm("2", 9));
    let f = Folder::new();
    f.write("00.aiff", &aiff(&hidden));
    f.write("01.wav", &edited(&first));
    f.write("02.aiff", &aiff(&second));
    let sheet = b"FILE 00.aiff AIFF\nTRACK 01 AUDIO\nINDEX 00 00:00:00\nFILE 01.wav WAVE\nINDEX 01 00:00:00\nFILE 02.aiff AIFF\nTRACK 02 AUDIO\nINDEX 00 00:00:00\nINDEX 01 00:00:03\n";
    let doc = open(&f.write("a.cue", sheet), &budget(), None).unwrap();
    assert_eq!(
        names(&doc),
        ["Track 00.aiff", "Track 01.wav", "Track 02.aiff"]
    );
    let data = read_entry(&doc, entry(&doc, "Track 00.aiff")).unwrap();
    assert!(data.ends_with(&hidden));
    assert!(sound_of(&doc, "Track 01.wav") == first);
    assert!(
        doc.warnings
            .iter()
            .any(|w| w.contains("Track 2 stores its pregap in another form than track 1")),
        "{:?}",
        doc.warnings
    );
}

#[test]
fn the_pregap_between_two_audio_tracks_of_an_image_is_kept() {
    let samples = pcm("image", 30);
    for (kind, extension) in [("BINARY", "wav"), ("MOTOROLA", "aiff")] {
        let f = Folder::new();
        let sheet = format!(
            "FILE \"a.bin\" {kind}\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nINDEX 00 00:00:10\nINDEX 01 00:00:12\n"
        );
        f.write("a.bin", &samples);
        let doc = open(&f.write("a.cue", sheet.as_bytes()), &budget(), None).unwrap();
        let first = entry(&doc, &format!("Track 01.{extension}"));
        let bytes = read_entry(&doc, first).unwrap();
        assert!(bytes.ends_with(&samples[..12 * FRAME]), "{kind}");
        assert_eq!(detail(&doc, Some(first), "Sectors").as_deref(), Some("12"));
    }
}

#[test]
fn aiff_files_keep_their_byte_order() {
    let samples = pcm("aiff", 3);
    let big = |id: &[u8; 4], body: &[u8]| {
        let mut chunk = id.to_vec();
        chunk.extend((body.len() as u32).to_be_bytes());
        chunk.extend(body);
        chunk
    };
    let common = |kind: &[u8]| {
        let mut c = vec![0, 2];
        c.extend((samples.len() as u32 / 4).to_be_bytes());
        c.extend([0, 16, 0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0]);
        c.extend(kind);
        big(b"COMM", &c)
    };
    // Six bytes of alignment before the first sample.
    let sound = |samples: &[u8]| {
        big(
            b"SSND",
            &[&[0, 0, 0, 6, 0, 0, 0, 0][..], &[9; 6], samples].concat(),
        )
    };
    let form =
        |kind: &[u8; 4], chunks: &[Vec<u8>]| big(b"FORM", &[&kind[..], &chunks.concat()].concat());
    let swapped = swapped(&samples);
    let files = [
        // The samples may come before their format.
        (form(b"AIFF", &[sound(&samples), common(b"")]), "aiff"),
        (
            form(b"AIFC", &[common(b"NONE\0\0"), sound(&samples)]),
            "aiff",
        ),
        (
            form(b"AIFC", &[common(b"sowt\0\0"), sound(&swapped)]),
            "wav",
        ),
    ];
    for (file, extension) in &files {
        let f = Folder::new();
        f.write("a.aiff", file);
        // Programs write WAVE for an AIFF file too.
        let cue = b"FILE a.aiff WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n";
        let doc = open(&f.write("a.cue", cue), &budget(), None).unwrap();
        let track = format!("Track 01.{extension}");
        let bytes = read_entry(&doc, entry(&doc, &track)).unwrap();
        let want = if *extension == "wav" {
            wav(&swapped)
        } else {
            aiff(&samples)
        };
        assert!(bytes == want, "{track}");
    }
    let odd = form(b"AIFC", &[common(b"ima4\0\0"), sound(&samples)]);
    let sheet = b"FILE a AIFF\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n";
    assert!(matches!(
        error(sheet, &[("a", &odd)]),
        ArchiveError::Unsupported(e) if e.contains("“a” has compressed samples")
    ));
}

#[test]
fn a_file_of_unknown_length_and_one_cut_short_open() {
    let samples = pcm("cut", 5);
    let fmt = chunk(b"fmt ", 16, &format(1, 2, 44_100, 16));
    let sheet = b"FILE a.wav WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n";
    for (declared, warned) in [
        (0, false),
        (u32::MAX, false),
        (samples.len() as u32 + 2, true),
    ] {
        let f = Folder::new();
        let file = riff(&[fmt.clone(), chunk(b"data", declared, &samples)]);
        f.write("a.wav", &file);
        let doc = open(&f.write("a.cue", sheet), &budget(), None).unwrap();
        assert!(sound_of(&doc, "Track 01.wav") == samples, "{declared}");
        assert_eq!(
            doc.warnings.iter().any(|w| w.contains("ends before")),
            warned,
            "{declared}"
        );
    }
}

#[test]
fn a_file_name_in_another_encoding_finds_its_file() {
    // "Концерт.wav" in Windows-1251.
    let raw = b"\xca\xee\xed\xf6\xe5\xf0\xf2.wav";
    let sheet = [
        b"FILE \"",
        &raw[..],
        b"\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    ]
    .concat();
    let samples = pcm("name", 2);
    let f = Folder::new();
    f.write("Концерт.wav", &edited(&samples));
    let cue = f.write("Концерт.cue", &sheet);
    let doc = open(&cue, &budget(), None).unwrap();
    assert!(sound_of(&doc, "Track 01.wav") == samples);
    assert_eq!(
        detail(&doc, Some(entry(&doc, "Track 01.wav")), "Image file").as_deref(),
        Some("Концерт.wav")
    );
    // The same bytes in Windows-1252: two files fit now.
    f.write("Êîíöåðò.wav", &edited(&samples));
    assert!(matches!(
        open(&cue, &budget(), None),
        Err(ArchiveError::Unsupported(e)) if e.contains("more than one file")
    ));
    // Two missing names stay different in the question for the file.
    match error(&sheet, &[]) {
        ArchiveError::MissingSidecar { reference, .. } => {
            assert_eq!(reference, "Êîíöåðò.wav");
        }
        other => panic!("{other:?}"),
    }
    // In Shift-JIS a letter may hold a byte that is a control character or a
    // backslash in other encodings. The name is still one to choose a file
    // for, and the right reading is found.
    for (raw, name) in [
        (&b"\x83R\x83\x93\x83T\x81[\x83g.wav"[..], "コンサート.wav"),
        (b"\x83\\\x83\x8d.wav", "ソロ.wav"),
    ] {
        let sheet = [
            &b"FILE \""[..],
            raw,
            b"\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
        ]
        .concat();
        match error(&sheet, &[]) {
            ArchiveError::MissingSidecar { reference, .. } => {
                assert!(reference.contains('%'), "{reference}");
            }
            other => panic!("{name}: {other:?}"),
        }
        let f = Folder::new();
        f.write(name, &edited(&samples));
        let doc = open(&f.write("a.cue", &sheet), &budget(), None).unwrap();
        assert!(sound_of(&doc, "Track 01.wav") == samples, "{name}");
    }
    // A link that leads elsewhere is refused, not reported as missing.
    #[cfg(unix)]
    {
        let f = Folder::new();
        let target = f.write("elsewhere", &edited(&samples));
        std::os::unix::fs::symlink(target, f.0.join("Концерт.wav")).unwrap();
        assert!(matches!(
            open(&f.write("a.cue", &sheet), &budget(), None),
            Err(ArchiveError::SidecarDenied { reference, .. }) if reference == "Концерт.wav"
        ));
    }
}

#[test]
fn compressed_sound_and_other_sample_formats_are_refused_by_name() {
    let sheet = b"FILE \"My disc.wav\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n";
    for (file, message) in [
        (b"fLaC\0\0\0\x22rest of it".to_vec(), "(FLAC)"),
        (b"MAC \x96\x0f\0\0rest of it".to_vec(), "(Monkey's Audio)"),
        (b"wvpkrest of the file".to_vec(), "(WavPack)"),
        (b"ID3\x04rest of the file".to_vec(), "(MP3)"),
        (b"plain text".to_vec(), "is not a WAVE or AIFF file"),
        (Vec::new(), "is not a WAVE or AIFF file"),
        (
            plain(1, 1, 44_100, 16),
            "1 channel, 16-bit samples and 44100 Hz",
        ),
        (
            plain(1, 2, 96_000, 24),
            "2 channels, 24-bit samples and 96000 Hz",
        ),
        (plain(3, 2, 44_100, 32), "not 16-bit PCM"),
    ] {
        match error(sheet, &[("My disc.wav", &file)]) {
            ArchiveError::Unsupported(e) => {
                assert!(e.contains("“My disc.wav”") && e.contains(message), "{e}");
            }
            other => panic!("{message}: {other:?}"),
        }
    }
    let empty = riff(&[chunk(b"fmt ", 16, &format(1, 2, 44_100, 16))]);
    assert!(matches!(
        error(sheet, &[("My disc.wav", &empty)]),
        ArchiveError::InvalidArchive(e) if e.contains("without samples")
    ));
    for (sheet, message) in [
        (
            &b"FILE a.mp3 MP3\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n"[..],
            "“a.mp3”, a file of the type MP3",
        ),
        (
            b"FILE a.wav WAVE\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n",
            "CUE track mode MODE1/2352 in a WAVE",
        ),
    ] {
        assert!(matches!(
            error(sheet, &[]),
            ArchiveError::Unsupported(e) if e.contains(message)
        ));
    }
    // A track that starts after the end of the sound.
    let late = b"FILE \"My disc.wav\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nINDEX 01 00:09:00\n";
    assert!(matches!(
        error(late, &[("My disc.wav", &edited(&pcm("late", 5)))]),
        ArchiveError::InvalidArchive(e) if e.contains("track 1 goes past the end of My disc.wav")
    ));
}
