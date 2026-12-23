//! CUE sheets: text that names files and the tracks in them. A BINARY file
//! holds sectors, and a MOTOROLA file the same with big-endian audio. A WAVE
//! or AIFF file holds the sound of an audio CD after a header ([`sound`]).
//! Every line is a known command; a track needs index 1, and its sectors run
//! until the next track's pregap or the end of its file. Positions count
//! sectors of the file, so a file with tracks of different sector sizes
//! is walked track by track.
//!
//! Many sheets are not UTF-8, because older programs write the encoding of
//! the Windows they ran on. Only the names of the files have to be read, so
//! the lines stay bytes.
//!
//! [`sound`]: super::sound
use super::super::super::index::{Span, bad};
use super::{Layout, Named, Part, Placed, Track};
use crate::archive::ArchiveError;
use crate::archive::source::{PROBE_BYTES, SidecarReference, validate_sidecar_name};
use encoding_rs::Encoding;
use std::fmt::Write as _;

/// Frames (sectors) a second.
const FRAMES: u64 = 75;
/// Commands that may come before the first FILE line.
const PREAMBLE: [&str; 6] = [
    "REM",
    "CATALOG",
    "CDTEXTFILE",
    "TITLE",
    "PERFORMER",
    "SONGWRITER",
];
/// Commands whose text says nothing about the tracks. Programs do not agree
/// how to write a quotation mark inside it.
const TEXT: [&str; 4] = ["REM", "TITLE", "PERFORMER", "SONGWRITER"];
/// The encodings a sheet that is not UTF-8 may have.
const ENCODINGS: [&Encoding; 16] = [
    encoding_rs::WINDOWS_1252,
    encoding_rs::WINDOWS_1250,
    encoding_rs::WINDOWS_1251,
    encoding_rs::WINDOWS_1253,
    encoding_rs::WINDOWS_1254,
    encoding_rs::WINDOWS_1255,
    encoding_rs::WINDOWS_1256,
    encoding_rs::WINDOWS_1257,
    encoding_rs::WINDOWS_1258,
    encoding_rs::WINDOWS_874,
    encoding_rs::SHIFT_JIS,
    encoding_rs::GBK,
    encoding_rs::BIG5,
    encoding_rs::EUC_KR,
    encoding_rs::IBM866,
    encoding_rs::KOI8_R,
];

/// Whether `prefix` opens a CUE sheet: text whose first commands are ones
/// a sheet starts with, up to a FILE line with a name and a file type.
pub(in crate::archive::views) fn recognizes(prefix: &[u8]) -> bool {
    let text = prefix.strip_prefix(b"\xef\xbb\xbf").unwrap_or(prefix);
    if text.contains(&0) {
        return false;
    }
    // Only whole lines count: the probe may cut the last one.
    let Some(end) = text.iter().rposition(|b| *b == b'\n') else {
        return false;
    };
    let mut titled = false;
    for line in text[..end].split(|b| *b == b'\n') {
        let Some((keyword, text)) = command(line) else {
            continue;
        };
        if keyword == "FILE" {
            return words(line).is_ok_and(|words| {
                words.len() == 3
                    && matches!(
                        words[2].to_ascii_uppercase().as_slice(),
                        b"BINARY" | b"MOTOROLA" | b"AIFF" | b"WAVE" | b"MP3"
                    )
            });
        }
        if !PREAMBLE.contains(&keyword.as_str()) {
            return false;
        }
        // REM alone may be a batch file, and TITLE without quotation too.
        titled |= keyword != "REM" && text.starts_with(b"\"")
            || keyword == "CATALOG" && text.len() == 13 && text.iter().all(u8::is_ascii_digit);
    }
    // Remarks and long titles can push the first file out of the probe. The
    // line it cuts must be one of these commands too, if its word is whole.
    let cut = command(&text[end..]).is_none_or(|(keyword, text)| {
        text.is_empty() || keyword == "FILE" || PREAMBLE.contains(&keyword.as_str())
    });
    titled && cut && prefix.len() >= PROBE_BYTES
}

/// The first word of a line in capitals, and the text after it.
fn command(line: &[u8]) -> Option<(String, &[u8])> {
    let line = line.trim_ascii();
    let end = line
        .iter()
        .position(u8::is_ascii_whitespace)
        .unwrap_or(line.len());
    let (keyword, text) = line.split_at(end);
    (!keyword.is_empty()).then(|| {
        (
            String::from_utf8_lossy(keyword).to_ascii_uppercase(),
            text.trim_ascii(),
        )
    })
}

/// The words of one line: bare words and double-quoted strings.
fn words(line: &[u8]) -> Result<Vec<&[u8]>, ArchiveError> {
    let mut words = Vec::new();
    let mut rest = line.trim_ascii();
    while !rest.is_empty() {
        if let Some(quoted) = rest.strip_prefix(b"\"") {
            let close = quoted
                .iter()
                .position(|b| *b == b'"')
                .ok_or_else(|| bad("unterminated quotation in a CUE sheet"))?;
            words.push(&quoted[..close]);
            rest = &quoted[close + 1..];
            if rest.first().is_some_and(|b| !b.is_ascii_whitespace()) {
                return Err(bad("text after a quotation in a CUE sheet"));
            }
        } else {
            let end = rest
                .iter()
                .position(u8::is_ascii_whitespace)
                .unwrap_or(rest.len());
            words.push(&rest[..end]);
            rest = &rest[end..];
        }
        rest = rest.trim_ascii_start();
    }
    Ok(words)
}

/// What the FILE command says a file holds.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Kind {
    Binary,
    Motorola,
    /// WAVE or AIFF. Programs write either word, so the file decides.
    Sound,
}

struct File<'a> {
    name: &'a [u8],
    kind: Kind,
    tracks: Vec<Entry>,
}

struct Entry {
    number: u32,
    layout: Layout,
    cdg: bool,
    /// Sectors of PREGAP and POSTGAP, which no file stores.
    gap_before: u64,
    gap_after: u64,
    pregap: Option<u64>,
    start: Option<u64>,
    last_index: Option<u32>,
}

fn number(word: &[u8]) -> Option<u32> {
    std::str::from_utf8(word).ok()?.parse().ok()
}

fn time(text: &[u8]) -> Result<u64, ArchiveError> {
    let text = std::str::from_utf8(text).unwrap_or_default();
    let fields: Vec<_> = text.split(':').collect();
    let number = |s: &str, max: u64| {
        s.parse::<u64>()
            .ok()
            .filter(|n| *n < max && !s.is_empty() && s.len() <= 3)
            .ok_or_else(|| bad("invalid time in a CUE sheet"))
    };
    let [m, s, f] = fields.as_slice() else {
        return Err(bad("invalid time in a CUE sheet"));
    };
    Ok((number(m, 1000)? * 60 + number(s, 60)?) * FRAMES + number(f, FRAMES)?)
}

fn parse(bytes: &[u8]) -> Result<Vec<File<'_>>, ArchiveError> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut files: Vec<File<'_>> = Vec::new();
    for (n, line) in bytes.split(|b| *b == b'\n').enumerate() {
        let Some((keyword, text)) = command(line) else {
            continue;
        };
        if TEXT.contains(&keyword.as_str()) {
            continue;
        }
        let words = words(line)?;
        let wrong = || bad(&format!("CUE sheet line {}", n + 1));
        let in_track = |files: &[File<'_>]| {
            files
                .last()
                .and_then(|f| f.tracks.last())
                .map(drop)
                .ok_or_else(wrong)
        };
        match keyword.as_str() {
            "CATALOG" | "CDTEXTFILE" if !text.is_empty() => {}
            "ISRC" | "FLAGS" if words.len() >= 2 => in_track(&files)?,
            "PREGAP" | "POSTGAP" if words.len() == 2 => {
                let length = time(words[1])?;
                let t = files
                    .last_mut()
                    .and_then(|f| f.tracks.last_mut())
                    .ok_or_else(wrong)?;
                if keyword == "PREGAP" {
                    // Before the track's indexes.
                    if t.last_index.is_some() || t.gap_before != 0 {
                        return Err(wrong());
                    }
                    t.gap_before = length;
                } else {
                    // After them.
                    if t.start.is_none() || t.gap_after != 0 {
                        return Err(wrong());
                    }
                    t.gap_after = length;
                }
            }
            "FILE" if words.len() == 3 => {
                let kind = match words[2].to_ascii_uppercase().as_slice() {
                    b"BINARY" => Kind::Binary,
                    b"MOTOROLA" => Kind::Motorola,
                    b"WAVE" | b"AIFF" => Kind::Sound,
                    other => {
                        return Err(ArchiveError::Unsupported(format!(
                            "This CUE sheet names “{}”, a file of the type {}. ArcForge reads tracks from BINARY, MOTOROLA, WAVE and AIFF files.",
                            String::from_utf8_lossy(words[1]),
                            String::from_utf8_lossy(other)
                        )));
                    }
                };
                if files.iter().any(|f| f.name == words[1]) {
                    return Err(bad(&format!(
                        "the CUE sheet names {} twice",
                        String::from_utf8_lossy(words[1])
                    )));
                }
                // A disc saved as one file per track can have the pregap at
                // the end of the file before, or in a file of its own: the
                // track starts there with index 0, and its index 1 follows
                // in this file.
                let mut tracks = Vec::new();
                if let Some(last) = files.last_mut() {
                    if last.kind == kind {
                        tracks.extend(
                            last.tracks
                                .pop_if(|t| {
                                    t.start.is_none() && t.pregap.is_some() && t.layout.is_audio()
                                })
                                .map(|t| Entry { pregap: None, ..t }),
                        );
                    }
                    if last.tracks.is_empty() && tracks.is_empty() {
                        return Err(bad("a CUE FILE without tracks"));
                    }
                }
                files.push(File {
                    name: words[1],
                    kind,
                    tracks,
                });
            }
            "TRACK" if words.len() == 3 => {
                let number = number(words[1])
                    .filter(|n| (1..=99).contains(n))
                    .ok_or_else(wrong)?;
                let kind = files.last().ok_or_else(wrong)?.kind;
                // The modes libmirage reads; a MOTOROLA file changes only
                // the byte order of audio.
                let audio = if kind == Kind::Motorola {
                    Layout::AudioBigEndian
                } else {
                    Layout::Audio
                };
                let mode = String::from_utf8_lossy(words[2]).to_ascii_uppercase();
                let layout = match mode.as_str() {
                    "AUDIO" => audio,
                    other if kind == Kind::Sound => {
                        return Err(ArchiveError::Unsupported(format!(
                            "CUE track mode {other} in a WAVE or AIFF file is not supported."
                        )));
                    }
                    "CDG" => audio,
                    "MODE1/2048" => Layout::Cooked,
                    "MODE1/2352" => Layout::Mode1,
                    "MODE2/2352" | "CDI/2352" => Layout::Mode2,
                    "MODE2/2336" | "CDI/2336" => Layout::Mode2Bare,
                    other => {
                        return Err(ArchiveError::Unsupported(format!(
                            "CUE track mode {other} is not supported."
                        )));
                    }
                };
                let previous = files.iter().flat_map(|f| &f.tracks).last();
                if previous.is_some_and(|t| t.number >= number || t.start.is_none()) {
                    return Err(wrong());
                }
                files.last_mut().ok_or_else(wrong)?.tracks.push(Entry {
                    number,
                    layout,
                    cdg: mode == "CDG",
                    gap_before: 0,
                    gap_after: 0,
                    pregap: None,
                    start: None,
                    last_index: None,
                });
            }
            "INDEX" if words.len() == 3 => {
                let index = number(words[1]).filter(|n| *n <= 99).ok_or_else(wrong)?;
                let at = time(words[2])?;
                let file = files.last_mut().ok_or_else(wrong)?;
                let floor = file
                    .tracks
                    .iter()
                    .rev()
                    .skip(1)
                    .find_map(|t| t.start)
                    .unwrap_or(0);
                let t = file.tracks.last_mut().ok_or_else(wrong)?;
                if t.last_index.is_some_and(|last| index <= last)
                    || (index == 0 && t.last_index.is_some())
                    || (index > 1 && t.start.is_none())
                    || (index == 1 && t.last_index.is_some_and(|last| last != 0))
                    || at < floor
                    || t.pregap.or(t.start).is_some_and(|before| at < before)
                {
                    return Err(wrong());
                }
                match index {
                    0 => t.pregap = Some(at),
                    1 => t.start = Some(at),
                    _ => {}
                }
                t.last_index = Some(index);
            }
            _ => return Err(wrong()),
        }
    }
    if files.is_empty() {
        return Err(bad("a CUE sheet without files"));
    }
    for t in files.iter().flat_map(|f| &f.tracks) {
        if t.start.is_none() {
            return Err(bad(&format!("CUE track {} has no index 1", t.number)));
        }
    }
    if files.last().is_some_and(|f| f.tracks.is_empty()) {
        return Err(bad("a CUE FILE without tracks"));
    }
    Ok(files)
}

/// What a name that is not UTF-8 may be, and a text to show for it. The text
/// differs for other bytes, because the user may choose a file for it.
fn readings(raw: &[u8]) -> (String, Vec<String>) {
    let mut all = Vec::new();
    for encoding in ENCODINGS {
        let name = encoding.decode_without_bom_handling_and_without_replacement(raw);
        let name = name.map(|name| name.into_owned());
        all.extend(name.filter(|name| !all.contains(name)));
    }
    // In a wrong encoding a letter can become a control character or a
    // backslash. Such a reading says nothing about the file.
    let valid = |name: &String| validate_sidecar_name(name).is_ok();
    let some_valid = all.iter().any(valid);
    if some_valid {
        all.retain(valid);
    }
    let mut display = String::new();
    for &byte in raw {
        let byte_text = [byte];
        let (text, ..) = encoding_rs::WINDOWS_1252.decode_without_bom_handling(&byte_text);
        if text.chars().any(char::is_control) || some_valid && b"\\/:<>\"|?*".contains(&byte) {
            let _ = write!(display, "%{byte:02X}");
        } else {
            display.push_str(&text);
        }
    }
    (display, all)
}

/// The files a sheet names, in order.
pub(super) fn files(bytes: &[u8]) -> Result<Vec<Named>, ArchiveError> {
    Ok(parse(bytes)?
        .into_iter()
        .map(|f| {
            let (display, readings) = match std::str::from_utf8(f.name) {
                Ok(name) => (name.to_owned(), Vec::new()),
                Err(_) => readings(f.name),
            };
            Named {
                reference: SidecarReference::Stored(display.clone()),
                display,
                readings,
                sound: f.kind == Kind::Sound,
            }
        })
        .collect())
}

/// The tracks of a sheet whose files are placed in the joined source.
pub(super) fn tracks(
    bytes: &[u8],
    placed: &[Placed],
    warnings: &mut Vec<String>,
) -> Result<Vec<Track>, ArchiveError> {
    let files = parse(bytes)?;
    let mut tracks = Vec::new();
    // The disc sector of the next stored sector, counted from the first
    // file's start; track 1's index 1 becomes sector 0 at the end.
    let mut disc = 0u64;
    let overflow = || bad("CUE offset overflow");
    // Files that hold only the pregap of the next track.
    let mut waiting: Vec<Part> = Vec::new();
    for (file, place) in files.iter().zip(placed) {
        let part = |layout, at, len| Part {
            span: Span {
                at: place.at + at,
                len,
            },
            layout: place.sound.unwrap_or(layout),
            file: Some(place.name.clone()),
        };
        if file.tracks.is_empty() {
            let layout = match file.kind {
                Kind::Motorola => Layout::AudioBigEndian,
                Kind::Binary | Kind::Sound => Layout::Audio,
            };
            waiting.push(part(layout, 0, place.len - place.len % super::SAMPLE));
            continue;
        }
        // Each track owns the sectors from its pregap, or from the end of
        // the track before it, up to the next track's pregap or index 1.
        let mut byte = 0u64;
        for (i, t) in file.tracks.iter().enumerate() {
            let start = t.start.expect("parsed with index 1");
            let layout = place.sound.unwrap_or(t.layout);
            let pitch = super::pitch(layout, t.cdg);
            let first = if i == 0 { 0 } else { t.pregap.unwrap_or(start) };
            let lead = start - first;
            let lead_bytes = lead.checked_mul(pitch).ok_or_else(overflow)?;
            let data_at = byte.checked_add(lead_bytes).ok_or_else(overflow)?;
            let mut gap = std::mem::take(&mut waiting);
            let pregap = lead + gap.iter().map(|part| part.span.len / pitch).sum::<u64>();
            if lead != 0 && data_at <= place.len {
                gap.push(part(layout, byte, lead_bytes));
            }
            let mut tail = 0;
            let end = match file.tracks.get(i + 1) {
                Some(next) => {
                    let next_first = next.pregap.or(next.start).expect("index 1");
                    next_first - start
                }
                None => {
                    let left = place.len.checked_sub(data_at).ok_or_else(|| {
                        bad(&format!("{} ends before track {}", place.name, t.number))
                    })?;
                    if place.sound.is_some() {
                        // A file of sound may end between two CD frames.
                        tail = left % pitch;
                    } else if !left.is_multiple_of(pitch) {
                        if t.cdg {
                            return Err(bad("incomplete CD+G frame"));
                        }
                        warnings.push(format!(
                            "{} ends with {} bytes that are not a whole sector of track {}.",
                            place.name,
                            left % pitch,
                            t.number
                        ));
                    }
                    left / pitch
                }
            };
            let lba = disc
                .checked_add(pregap)
                .and_then(|n| n.checked_add(t.gap_before))
                .ok_or_else(overflow)?;
            disc = lba
                .checked_add(end)
                .and_then(|n| n.checked_add(t.gap_after))
                .ok_or_else(overflow)?;
            tracks.push(Track {
                number: t.number,
                layout,
                subchannel: t.cdg,
                lba,
                at: place.at + data_at,
                sectors: end,
                tail,
                pregap,
                gap,
                file: Some(place.name.clone()),
                after: Vec::new(),
            });
            let stored = end
                .checked_mul(pitch)
                .ok_or_else(|| bad("CUE offset overflow"))?;
            byte = data_at
                .checked_add(stored)
                .ok_or_else(|| bad("CUE offset overflow"))?;
            if byte > place.len {
                return Err(bad(&format!(
                    "track {} goes past the end of {}",
                    t.number, place.name
                )));
            }
        }
    }
    if let Some(origin) = tracks.first().map(|t| t.lba) {
        for t in &mut tracks {
            t.lba -= origin;
        }
    }
    Ok(tracks)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHEET: &[u8] = b"REM made by hand\r\nFILE \"Disc image.bin\" BINARY\r\n  TRACK 01 MODE1/2352\r\n    INDEX 01 00:00:00\r\n  TRACK 02 AUDIO\r\n    INDEX 00 00:01:00\r\n    INDEX 01 00:03:00\r\n";

    #[test]
    fn a_sheet_is_recognized_by_its_commands_not_its_name() {
        assert!(recognizes(SHEET));
        assert!(!recognizes(b"FILE \"a.bin\" BINARY"));
        assert!(!recognizes(b"Some notes\nFILE \"a.bin\" BINARY\n"));
        assert!(!recognizes(b"TRACK 01 AUDIO\nFILE \"a.bin\" BINARY\n"));
    }

    #[test]
    fn tracks_run_to_the_next_pregap_and_the_end_of_the_file() {
        let placed = [Placed {
            sound: None,
            at: 1000,
            len: 2352 * (75 + 150 + 30),
            name: "Disc image.bin".into(),
        }];
        let mut warnings = Vec::new();
        let tracks = tracks(SHEET, &placed, &mut warnings).unwrap();
        assert!(warnings.is_empty());
        assert_eq!(tracks.len(), 2);
        assert_eq!(
            (tracks[0].at, tracks[0].sectors, tracks[0].pregap),
            (1000, 75, 0)
        );
        assert_eq!(
            (tracks[1].at, tracks[1].sectors, tracks[1].pregap),
            (1000 + 2352 * 225, 30, 150)
        );
    }

    #[test]
    fn malformed_sheets_are_refused() {
        for sheet in [
            &b"FILE \"a.bin\" BINARY\nTRACK 01 MODE1/2352\n"[..],
            b"FILE \"a.bin\" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\nTRACK 01 AUDIO\nINDEX 01 00:02:00\n",
            b"FILE \"a.bin\" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:02:00\nTRACK 02 AUDIO\nINDEX 01 00:01:00\n",
            b"FILE \"a.bin\" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:75\n",
            b"FILE \"a.bin BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n",
            b"FILE \"a.bin\" BINARY\nINDEX 01 00:00:00\n",
            b"FILE \"a.bin\" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\nSURPRISE\n",
        ] {
            assert!(files(sheet).is_err(), "{}", String::from_utf8_lossy(sheet));
        }
        assert!(matches!(
            files(b"FILE \"a.mp3\" MP3\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n"),
            Err(ArchiveError::Unsupported(_))
        ));
        assert!(matches!(
            files(b"FILE \"a.bin\" BINARY\nTRACK 01 UNKNOWN\nINDEX 01 00:00:00\n"),
            Err(ArchiveError::Unsupported(_))
        ));
    }
}
