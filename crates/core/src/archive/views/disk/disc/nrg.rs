//! Nero images. The last 12 bytes are "NER5" and the 64-bit offset of a
//! chunk list (version 2); the last 8 bytes of an older image are "NERO"
//! and a 32-bit offset. Each chunk has a four-letter name and a length.
//! A disc-at-once session lists its tracks in DAOX (DAOI), with the file
//! offsets of each pregap, start and end; a track-at-once session lists
//! offsets and lengths in ETN2 (ETNF). SINF closes a session with its
//! track count, and END! closes the list. All numbers are big-endian.
use super::super::super::index::{Index, Span, bad};
use super::super::{be16, be32, be64};
use super::{Layout, Part, Track, pitch};
use crate::archive::ArchiveError;

/// What the chunk list may hold before it is refused as damaged.
const MAX_LIST: u64 = 1 << 20;

/// Recognize the footer in the last 512 bytes of a file.
pub(in crate::archive::views) fn trailer(b: &[u8]) -> bool {
    b.len() == 512 && (&b[500..504] == b"NER5" || &b[504..508] == b"NERO")
}

/// A Nero track mode: the sector layout and whether 96 subchannel bytes
/// follow each sector. libmirage documents the codes.
fn bcd(b: u8) -> Option<u32> {
    let (high, low) = (b >> 4, b & 15);
    (high < 10 && low < 10).then_some(u32::from(high * 10 + low))
}

fn mode(code: u8) -> Result<(Layout, bool), ArchiveError> {
    match code {
        0x00 | 0x02 => Ok((Layout::Cooked, false)),
        0x03 => Ok((Layout::Mode2Bare, false)),
        0x05 => Ok((Layout::Mode1, false)),
        0x06 => Ok((Layout::Mode2, false)),
        0x07 => Ok((Layout::Audio, false)),
        0x0f => Ok((Layout::Mode1, true)),
        0x10 => Ok((Layout::Audio, true)),
        0x11 => Ok((Layout::Mode2, true)),
        other => Err(bad(&format!("unknown Nero track mode 0x{other:02x}"))),
    }
}

pub(in crate::archive::views) fn read(ix: &mut Index<'_>, whole: Span) -> Result<(), ArchiveError> {
    if whole.len < 12 {
        return Err(bad("short Nero image"));
    }
    let tail = ix.read(whole.part(whole.len - 12, 12)?)?;
    let (new, list, footer) = if &tail[..4] == b"NER5" {
        (true, be64(&tail, 4), whole.len - 12)
    } else if &tail[4..8] == b"NERO" {
        (false, be32(&tail, 8), whole.len - 8)
    } else {
        return Err(bad("missing Nero footer"));
    };
    if list >= footer || footer - list > MAX_LIST {
        return Err(bad("invalid Nero chunk list offset"));
    }
    let chunks = ix.read(whole.part(list, footer - list)?)?;
    let offset = |b: &[u8], at: usize| if new { be64(b, at) } else { be32(b, at) };
    let width = if new { 8 } else { 4 };
    let mut tracks: Vec<Track> = Vec::new();
    // Disc sectors of each track's index 1, from the cue chunks.
    let mut starts = std::collections::HashMap::new();
    let mut session_start = 0;
    let mut sessions = 0;
    let mut at = 0usize;
    let mut ended = false;
    while at < chunks.len() {
        ix.check()?;
        if ended || chunks.len() - at < 8 {
            return Err(bad("data after the Nero chunk list"));
        }
        let id: [u8; 4] = chunks[at..at + 4].try_into().expect("four bytes");
        let len = be32(&chunks, at + 4) as usize;
        let body = chunks
            .get(at + 8..at + 8 + len)
            .ok_or_else(|| bad("Nero chunk past the end of its list"))?;
        at += 8 + len;
        match &id {
            b"CUEX" | b"CUES" if (&id == b"CUEX") == new => {
                if !len.is_multiple_of(8) {
                    return Err(bad("invalid Nero cue chunk"));
                }
                for b in body.as_chunks::<8>().0 {
                    let (Some(track), Some(index)) = (bcd(b[1]), bcd(b[2])) else {
                        continue;
                    };
                    if !(1..=99).contains(&track) || index != 1 {
                        continue;
                    }
                    // Version 2 records the sector; version 1 its minute,
                    // second and frame, 150 frames after sector 0.
                    let sector = if new {
                        i64::from(i32::from_be_bytes([b[4], b[5], b[6], b[7]]))
                    } else {
                        (i64::from(b[5]) * 60 + i64::from(b[6])) * 75 + i64::from(b[7]) - 150
                    };
                    let sector = u64::try_from(sector)
                        .map_err(|_| bad("Nero track starts before the disc"))?;
                    if starts.insert(track, sector).is_some() {
                        return Err(bad("Nero cue chunk names a track twice"));
                    }
                }
            }
            b"DAOX" | b"DAOI" if (&id == b"DAOX") == new => {
                let block = if new { 42 } else { 30 };
                if len < 22 || !(len - 22).is_multiple_of(block) {
                    return Err(bad("invalid Nero disc-at-once chunk"));
                }
                let (first, last) = (u32::from(body[20]), u32::from(body[21]));
                let count = (len - 22) / block;
                if count == 0 || last < first || (last - first + 1) as usize != count {
                    return Err(bad("Nero track numbers disagree with the chunk length"));
                }
                for (k, b) in body[22..].chunks_exact(block).enumerate() {
                    let (layout, subchannel) = mode(b[14])?;
                    let pitch = pitch(layout, subchannel);
                    if be16(b, 12) != pitch {
                        return Err(bad("Nero sector size disagrees with the track mode"));
                    }
                    let (pregap, start, end) = (
                        offset(b, 18),
                        offset(b, 18 + width),
                        offset(b, 18 + 2 * width),
                    );
                    if pregap > start
                        || start > end
                        || end > list
                        || !(start - pregap).is_multiple_of(pitch)
                        || !(end - start).is_multiple_of(pitch)
                    {
                        return Err(bad("invalid Nero track offsets"));
                    }
                    let number = first + k as u32;
                    // The pregap of a later session is its lead-in.
                    let stored = pregap < start && (k > 0 || sessions == 0);
                    tracks.push(Track {
                        number,
                        layout,
                        subchannel,
                        lba: *starts.get(&number).ok_or_else(|| {
                            bad(&format!("Nero cue chunk without track {number}"))
                        })?,
                        at: start,
                        sectors: (end - start) / pitch,
                        tail: 0,
                        pregap: (start - pregap) / pitch,
                        gap: Vec::from_iter(stored.then_some(Part {
                            span: Span {
                                at: pregap,
                                len: start - pregap,
                            },
                            layout,
                            file: None,
                        })),
                        file: None,
                        after: Vec::new(),
                    });
                }
            }
            b"ETN2" | b"ETNF" if (&id == b"ETN2") == new => {
                let block = if new { 32 } else { 20 };
                if len == 0 || !len.is_multiple_of(block) {
                    return Err(bad("invalid Nero track-at-once chunk"));
                }
                for b in body.chunks_exact(block) {
                    let (start, size) = (offset(b, 0), offset(b, width));
                    let lba = be32(b, 2 * width + 4);
                    let (layout, subchannel) = mode(b[2 * width + 3])?;
                    let pitch = pitch(layout, subchannel);
                    if start.checked_add(size).is_none_or(|end| end > list)
                        || !size.is_multiple_of(pitch)
                    {
                        return Err(bad("invalid Nero track offsets"));
                    }
                    tracks.push(Track {
                        number: tracks.last().map_or(1, |t| t.number + 1),
                        layout,
                        subchannel,
                        lba,
                        at: start,
                        sectors: size / pitch,
                        tail: 0,
                        pregap: 0,
                        gap: Vec::new(),
                        file: None,
                        after: Vec::new(),
                    });
                }
            }
            b"SINF" if len == 4 => {
                if be32(body, 0) != (tracks.len() - session_start) as u64 {
                    return Err(bad("Nero session track count disagrees with its tracks"));
                }
                session_start = tracks.len();
                sessions += 1;
            }
            b"END!" if len == 0 => ended = true,
            b"MTYP" | b"CDTX" | b"DINF" | b"TOCT" | b"RELO" | b"AFNM" => {}
            _ => {
                return Err(bad(&format!(
                    "unexpected Nero chunk {}",
                    String::from_utf8_lossy(&id)
                )));
            }
        }
    }
    if !ended || session_start != tracks.len() || sessions == 0 {
        return Err(bad("incomplete Nero chunk list"));
    }
    ix.fact(
        "Disc format",
        if new {
            "Nero image, version 2"
        } else {
            "Nero image, version 1"
        },
    );
    ix.fact("Sessions", sessions.to_string());
    super::publish(ix, whole, tracks, super::NRG)
}
