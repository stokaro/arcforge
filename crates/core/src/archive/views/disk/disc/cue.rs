//! CUE sheets: text that names BINARY or MOTOROLA files and the tracks in
//! them. A MOTOROLA file holds big-endian audio. A sheet of WAVE, AIFF or
//! MP3 files describes an audio rip, not a disc image. Every
//! line is a known command; a track needs index 1, and its sectors run
//! until the next track's pregap or the end of its file. Positions count
//! sectors of the file, so a file with tracks of different sector sizes
//! is walked track by track.
use super::super::super::index::bad;
use super::{Layout, Named, Placed, Track};
use crate::archive::ArchiveError;
use crate::archive::source::SidecarReference;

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
    for line in text[..end].split(|b| *b == b'\n') {
        let Ok(line) = std::str::from_utf8(line) else {
            return false;
        };
        let Ok(words) = words(line) else {
            return false;
        };
        let Some(keyword) = words.first() else {
            continue;
        };
        let keyword = keyword.to_ascii_uppercase();
        if keyword == "FILE" {
            return words.len() == 3
                && matches!(
                    words[2].to_ascii_uppercase().as_str(),
                    "BINARY" | "MOTOROLA" | "AIFF" | "WAVE" | "MP3"
                );
        }
        if !PREAMBLE.contains(&keyword.as_str()) {
            return false;
        }
    }
    false
}

/// The words of one line: bare words and double-quoted strings.
fn words(line: &str) -> Result<Vec<String>, ArchiveError> {
    let mut words = Vec::new();
    let mut rest = line.trim_matches(|c: char| c.is_ascii_whitespace());
    while !rest.is_empty() {
        if let Some(quoted) = rest.strip_prefix('"') {
            let close = quoted
                .find('"')
                .ok_or_else(|| bad("unterminated quotation in a CUE sheet"))?;
            words.push(quoted[..close].to_owned());
            rest = &quoted[close + 1..];
            if !rest.is_empty() && !rest.starts_with(|c: char| c.is_ascii_whitespace()) {
                return Err(bad("text after a quotation in a CUE sheet"));
            }
        } else {
            let end = rest
                .find(|c: char| c.is_ascii_whitespace())
                .unwrap_or(rest.len());
            words.push(rest[..end].to_owned());
            rest = &rest[end..];
        }
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
    }
    Ok(words)
}

struct File {
    name: String,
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

fn time(text: &str) -> Result<u64, ArchiveError> {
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

fn parse(bytes: &[u8]) -> Result<Vec<File>, ArchiveError> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let text = std::str::from_utf8(bytes).map_err(|_| {
        ArchiveError::Unsupported("ArcForge reads CUE sheets written as UTF-8 or ASCII.".into())
    })?;
    let mut files: Vec<File> = Vec::new();
    let mut motorola = false;
    for (n, line) in text.lines().enumerate() {
        let words = words(line)?;
        let Some(keyword) = words.first() else {
            continue;
        };
        let wrong = || bad(&format!("CUE sheet line {}", n + 1));
        let in_track = |files: &[File]| {
            files
                .last()
                .and_then(|f| f.tracks.last())
                .map(drop)
                .ok_or_else(wrong)
        };
        match keyword.to_ascii_uppercase().as_str() {
            "REM" => {}
            "CATALOG" | "CDTEXTFILE" | "TITLE" | "PERFORMER" | "SONGWRITER" if words.len() >= 2 => {
            }
            "ISRC" | "FLAGS" if words.len() >= 2 => in_track(&files)?,
            "PREGAP" | "POSTGAP" if words.len() == 2 => {
                let length = time(&words[1])?;
                let t = files
                    .last_mut()
                    .and_then(|f| f.tracks.last_mut())
                    .ok_or_else(wrong)?;
                if keyword.eq_ignore_ascii_case("PREGAP") {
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
                let kind = words[2].to_ascii_uppercase();
                if !matches!(kind.as_str(), "BINARY" | "MOTOROLA") {
                    return Err(ArchiveError::Unsupported(format!(
                        "This CUE sheet names a {kind} file, so it describes an audio rip, not a disc image. ArcForge opens CUE sheets whose tracks are in BINARY or MOTOROLA files."
                    )));
                }
                if files.iter().any(|f| f.name == words[1]) {
                    return Err(bad(&format!("the CUE sheet names {} twice", words[1])));
                }
                if files.last().is_some_and(|f| f.tracks.is_empty()) {
                    return Err(bad("a CUE FILE without tracks"));
                }
                files.push(File {
                    name: words[1].clone(),
                    tracks: Vec::new(),
                });
                motorola = kind == "MOTOROLA";
            }
            "TRACK" if words.len() == 3 => {
                let number = words[1]
                    .parse::<u32>()
                    .ok()
                    .filter(|n| (1..=99).contains(n))
                    .ok_or_else(wrong)?;
                // The modes libmirage reads; a MOTOROLA file changes only
                // the byte order of audio.
                let audio = if motorola {
                    Layout::AudioBigEndian
                } else {
                    Layout::Audio
                };
                let mode = words[2].to_ascii_uppercase();
                let layout = match mode.as_str() {
                    "AUDIO" | "CDG" => audio,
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
                let index = words[1]
                    .parse::<u32>()
                    .ok()
                    .filter(|n| *n <= 99)
                    .ok_or_else(wrong)?;
                let at = time(&words[2])?;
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

/// The files a sheet names, in order.
pub(super) fn files(bytes: &[u8]) -> Result<Vec<Named>, ArchiveError> {
    Ok(parse(bytes)?
        .into_iter()
        .map(|f| Named {
            reference: SidecarReference::Stored(f.name.clone()),
            display: f.name,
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
    for (file, place) in files.iter().zip(placed) {
        // Each track owns the sectors from its pregap, or from the end of
        // the track before it, up to the next track's pregap or index 1.
        let mut byte = 0u64;
        for (i, t) in file.tracks.iter().enumerate() {
            let start = t.start.expect("parsed with index 1");
            let pitch = super::pitch(t.layout, t.cdg);
            let first = if i == 0 { 0 } else { t.pregap.unwrap_or(start) };
            let lead = start - first;
            let data_at = byte
                .checked_add(
                    lead.checked_mul(pitch)
                        .ok_or_else(|| bad("CUE offset overflow"))?,
                )
                .ok_or_else(|| bad("CUE offset overflow"))?;
            let end = match file.tracks.get(i + 1) {
                Some(next) => {
                    let next_first = next.pregap.or(next.start).expect("index 1");
                    next_first - start
                }
                None => {
                    let left = place.len.checked_sub(data_at).ok_or_else(|| {
                        bad(&format!("{} ends before track {}", place.name, t.number))
                    })?;
                    if !left.is_multiple_of(pitch) {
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
                .checked_add(lead)
                .and_then(|n| n.checked_add(t.gap_before))
                .ok_or_else(overflow)?;
            disc = lba
                .checked_add(end)
                .and_then(|n| n.checked_add(t.gap_after))
                .ok_or_else(overflow)?;
            tracks.push(Track {
                number: t.number,
                layout: t.layout,
                subchannel: t.cdg,
                lba,
                at: place.at + data_at,
                sectors: end,
                pregap: lead,
                file: Some(place.name.clone()),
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
            files(b"FILE \"a.wav\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n"),
            Err(ArchiveError::Unsupported(_))
        ));
        assert!(matches!(
            files(b"FILE \"a.bin\" BINARY\nTRACK 01 UNKNOWN\nINDEX 01 00:00:00\n"),
            Err(ArchiveError::Unsupported(_))
        ));
    }
}
