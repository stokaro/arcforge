//! Same one-second PCM and interleaved P-W bytes as the libMirage check.
use super::*;

fn frames() -> (Vec<u8>, Vec<u8>) {
    let sub = shake(b"ArcForge subchannel", 96 * 7, 96 * 75);
    let mut frames = Vec::with_capacity(75 * 2448);
    for (a, s) in audio()
        .as_chunks::<2352>()
        .0
        .iter()
        .zip(sub.as_chunks::<96>().0)
    {
        frames.extend(a);
        frames.extend(s);
    }
    (frames, sub)
}

#[test]
fn cdg_preserves_each_pcm_frame_and_its_raw_subchannel() {
    let f = Folder::new();
    let cue = f.write(
        "Disc.cue",
        b"FILE \"Concert.bin\" BINARY\n TRACK 01 CDG\n INDEX 01 00:00:00\n",
    );
    let (mut frames, sub) = frames();
    let source = f.write("Concert.bin", &frames);
    let doc = open(&cue, &budget(), None).unwrap();
    assert_eq!(names(&doc), ["Track 01.wav", "Track 01.sub"]);
    assert_eq!(doc.source_files().len(), 2);
    let sound = entry(&doc, "Track 01.wav");
    let graphics = entry(&doc, "Track 01.sub");
    assert_ne!(sound, graphics);
    assert!(read_entry(&doc, sound).unwrap() == wav(&audio()));
    assert!(read_entry(&doc, graphics).unwrap() == sub);
    assert_eq!(detail(&doc, Some(sound), "Sectors").as_deref(), Some("75"));
    assert_eq!(
        detail(&doc, Some(sound), "Stored bytes").as_deref(),
        Some("183600")
    );
    let stopped = budget();
    stopped.cancellation().cancel();
    assert!(matches!(
        open(&cue, &stopped, None),
        Err(ArchiveError::Cancelled)
    ));
    frames.pop();
    replace(&source, &frames);
    assert_eq!(read_entry(&doc, graphics), Err(ArchiveError::SourceChanged));
    assert!(matches!(
        open(&cue, &budget(), None),
        Err(ArchiveError::InvalidArchive(_))
    ));
}

#[test]
fn a_stored_cdg_pregap_and_following_audio_use_their_own_pitches() {
    let f = Folder::new();
    let cue = f.write("Mixed.cue", b"FILE \"Live.bin\" MOTOROLA\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n TRACK 02 CDG\n INDEX 00 00:00:02\n INDEX 01 00:00:03\n TRACK 03 AUDIO\n INDEX 01 00:01:03\n");
    let (cdg, sub) = frames();
    let mut data = vec![1; 2352 * 2];
    data.extend([2; 2448]);
    data.extend(cdg);
    data.extend([3; 2352]);
    f.write("Live.bin", &data);
    let doc = open(&cue, &budget(), None).unwrap();
    assert_eq!(
        names(&doc),
        [
            "Track 01.aiff",
            "Track 02.aiff",
            "Track 02.sub",
            "Track 03.aiff"
        ]
    );
    let id = entry(&doc, "Track 02.aiff");
    assert_eq!(
        detail(&doc, Some(id), "Pregap sectors").as_deref(),
        Some("1")
    );
    assert!(read_entry(&doc, id).unwrap() == aiff(&audio()));
    assert!(read_entry(&doc, entry(&doc, "Track 02.sub")).unwrap() == sub);
    assert!(read_entry(&doc, entry(&doc, "Track 03.aiff")).unwrap() == aiff(&[3; 2352]));
}
