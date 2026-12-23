//! Alcohol 120% descriptors (MDS version 1) and the MDF files they name.
//! An 88-byte header points to one 24-byte block per session; a session
//! points to its 80-byte track blocks, which include the lead-in entries
//! A0 to A2. A track block gives the mode, the stored sector size, the
//! track's offset in the MDF and an extra block with its pregap and length
//! in sectors; the pregap is not stored. Each footer names one MDF, where
//! "*.mdf" means the descriptor's own name with that extension. All
//! numbers are little-endian.
use super::super::super::index::{Index, bad, le16, le32, le64};
use super::{Layout, Named, Placed, SUBCHANNEL, Track};
use crate::archive::ArchiveError;
use crate::archive::source::SidecarReference;
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;

const SIGNATURE: &[u8; 16] = b"MEDIA DESCRIPTOR";

pub(in crate::archive::views) fn recognizes(prefix: &[u8]) -> bool {
    prefix.len() >= 88 && prefix.starts_with(SIGNATURE)
}

fn field(b: &[u8], at: u64, len: u64) -> Result<&[u8], ArchiveError> {
    usize::try_from(at)
        .ok()
        .zip(usize::try_from(len).ok())
        .and_then(|(at, len)| b.get(at..at.checked_add(len)?))
        .ok_or_else(|| bad("MDS table outside the file"))
}

struct Header {
    dvd: bool,
    sessions: Vec<Session>,
}

struct Session {
    blocks: Vec<Block>,
    lead_in: u64,
    first: u64,
    last: u64,
}

struct Block {
    mode: u8,
    subchannel: u8,
    point: u8,
    extra: u64,
    sector_size: u64,
    /// The disc sector of index 1.
    sector: u64,
    start: u64,
    files: u64,
    footer: u64,
}

fn header(b: &[u8]) -> Result<Header, ArchiveError> {
    if !recognizes(b) {
        return Err(bad("missing MDS signature"));
    }
    if b[16] != 1 {
        return Err(ArchiveError::Unsupported(format!(
            "MDS version {}.{} is not supported; ArcForge reads version 1 descriptors.",
            b[16], b[17]
        )));
    }
    let dvd = match le16(b, 18) {
        0..=2 => false,
        0x10 | 0x12 => true,
        other => {
            return Err(ArchiveError::Unsupported(format!(
                "MDS medium type 0x{other:x} is not supported."
            )));
        }
    };
    let count = le16(b, 20);
    if count == 0 || count > 99 {
        return Err(bad("invalid MDS session count"));
    }
    let table = field(b, le32(b, 80), count * 24)?;
    let mut sessions = Vec::new();
    for s in table.as_chunks::<24>().0 {
        let all = u64::from(s[10]);
        let lead_in = u64::from(s[11]);
        if all == 0 || lead_in > all {
            return Err(bad("invalid MDS track block count"));
        }
        let blocks = field(b, le32(s, 20), all * 80)?
            .as_chunks::<80>()
            .0
            .iter()
            .map(|t| Block {
                mode: t[0],
                subchannel: t[1],
                point: t[4],
                extra: le32(t, 12),
                sector_size: le16(t, 16),
                sector: le32(t, 36),
                start: le64(t, 40),
                files: le32(t, 48),
                footer: le32(t, 52),
            })
            .collect();
        sessions.push(Session {
            blocks,
            lead_in,
            first: le16(s, 12),
            last: le16(s, 14),
        });
    }
    Ok(Header { dvd, sessions })
}

/// The name in a footer: NUL-terminated, in UTF-16 when the footer says so.
fn file_name(b: &[u8], footer: u64) -> Result<String, ArchiveError> {
    let f = field(b, footer, 16)?;
    let at = usize::try_from(le32(f, 0)).map_err(|_| bad("MDS file name offset"))?;
    let tail = b
        .get(at..)
        .ok_or_else(|| bad("MDS file name outside the file"))?;
    // The sidecar resolver accepts a single component of at most 255
    // UTF-8 bytes. Bound the scan even when many footers reuse a string.
    let name = if le32(f, 4) != 0 {
        let pairs = tail.as_chunks::<2>().0;
        let end = pairs
            .iter()
            .take(256)
            .position(|c| *c == [0, 0])
            .ok_or_else(|| bad("unterminated or too long UTF-16 MDF name"))?;
        let units: Vec<u16> = pairs[..end]
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16(&units).map_err(|_| bad("invalid UTF-16 MDF name"))?
    } else {
        let end = tail
            .iter()
            .take(256)
            .position(|b| *b == 0)
            .ok_or_else(|| bad("unterminated or too long MDF name"))?;
        String::from_utf8(tail[..end].to_vec()).map_err(|_| {
            ArchiveError::Unsupported("ArcForge reads MDF names written as UTF-8 or UTF-16.".into())
        })?
    };
    if name.is_empty() {
        return Err(bad("empty MDF name"));
    }
    Ok(name)
}

fn tracks_of(h: &Header) -> impl Iterator<Item = &Block> {
    h.sessions
        .iter()
        .flat_map(|s| &s.blocks)
        .filter(|t| (1..=99).contains(&t.point))
}

/// The unique MDFs in first-use order, and the consecutive run belonging
/// to each track. Tracks in a single MDF can reuse its position.
pub(super) struct Plan {
    header: Header,
    ranges: Vec<Range<usize>>,
}

pub(super) fn files(b: &[u8], path: &Path) -> Result<(Vec<Named>, Plan), ArchiveError> {
    let h = header(b)?;
    let mut names = Vec::new();
    let mut positions = HashMap::new();
    let mut ranges = Vec::new();
    let mut last = 0;
    let mut remaining = b.len() as u64 / 16;
    for t in tracks_of(&h) {
        if t.point <= last {
            return Err(bad("MDS track numbers out of order"));
        }
        last = t.point;
        if t.files == 0 || t.files > remaining {
            return Err(bad("invalid MDS file count"));
        }
        remaining -= t.files;
        field(b, t.footer, t.files * 16)?;
        let mut start = None;
        for i in 0..t.files {
            let name = file_name(b, t.footer + i * 16)?;
            let index = match positions.get(&name) {
                Some(&index) => index,
                None => {
                    let index = names.len();
                    names.push(named(name.clone(), path)?);
                    positions.insert(name, index);
                    index
                }
            };
            let first = *start.get_or_insert(index);
            if first + i as usize != index {
                return Err(bad("repeated or inconsistent MDF sequence"));
            }
        }
        let first = start.ok_or_else(|| bad("MDS track without an MDF"))?;
        ranges.push(first..first + t.files as usize);
    }
    if ranges.is_empty() {
        return Err(bad("MDS descriptor without tracks"));
    }
    Ok((names, Plan { header: h, ranges }))
}

fn named(name: String, path: &Path) -> Result<Named, ArchiveError> {
    let named = match name.strip_prefix("*.") {
        Some(extension) => {
            let derived = path
                .file_stem()
                .map(|stem| {
                    let mut stem = stem.to_os_string();
                    stem.push(".");
                    stem.push(extension);
                    stem
                })
                .ok_or_else(|| bad("MDS file without a name"))?;
            Named {
                display: derived.to_string_lossy().into_owned(),
                reference: SidecarReference::Derived(derived),
                readings: Vec::new(),
                sound: false,
            }
        }
        None => Named {
            reference: SidecarReference::Stored(name.clone()),
            display: name,
            readings: Vec::new(),
            sound: false,
        },
    };
    Ok(named)
}

/// The sector layout of a track block, and whether 96 subchannel bytes
/// follow each sector. The sector size counts them.
fn layout(t: &Block, dvd: bool) -> Result<(Layout, bool), ArchiveError> {
    let subchannel = match t.subchannel {
        0 => false,
        // P-W subchannel, interleaved, as libmirage reads it.
        8 if !dvd => true,
        other => {
            return Err(ArchiveError::Unsupported(format!(
                "MDS subchannel type 0x{other:02x} is not supported."
            )));
        }
    };
    let wrong = || {
        bad(&format!(
            "MDS track {} has an unexpected sector size",
            t.point
        ))
    };
    let size = t
        .sector_size
        .checked_sub(if subchannel { SUBCHANNEL } else { 0 })
        .ok_or_else(wrong)?;
    // The low three bits name the mode; bit 3 is set in most descriptors.
    let layout = match (t.mode & 7, size) {
        (1, 2352) if !dvd => Layout::Audio,
        (2 | 4, 2048) => Layout::Cooked,
        (5, 2324) => Layout::Form2Cooked,
        (2, 2352) if !dvd => Layout::Mode1,
        (0 | 3 | 4 | 5 | 7, 2352) if !dvd => Layout::Mode2,
        (0 | 3 | 4 | 5 | 7, 2336) if !dvd => Layout::Mode2Bare,
        (0..=5 | 7, _) => return Err(wrong()),
        _ => {
            return Err(ArchiveError::Unsupported(format!(
                "MDS track mode 0x{:02x} is not supported.",
                t.mode
            )));
        }
    };
    if subchannel && layout.pitch() != 2352 {
        return Err(wrong());
    }
    Ok((layout, subchannel))
}

/// Match each track to its own files in the joined source. Only its first
/// file uses the track block's start offset.
pub(super) fn tracks(
    ix: &mut Index<'_>,
    b: &[u8],
    placed: &[Placed],
    plan: Plan,
) -> Result<Vec<Track>, ArchiveError> {
    let h = plan.header;
    for s in &h.sessions {
        let lead_in = s
            .blocks
            .iter()
            .filter(|t| !(1..=99).contains(&t.point))
            .count();
        let listed = s.blocks.iter().filter(|t| (1..=99).contains(&t.point));
        if lead_in as u64 != s.lead_in
            || listed.clone().map(|t| u64::from(t.point)).min() != Some(s.first)
            || listed.map(|t| u64::from(t.point)).max() != Some(s.last)
        {
            return Err(bad("MDS session disagrees with its track blocks"));
        }
    }
    let mut tracks = Vec::new();
    for (t, range) in tracks_of(&h).zip(plan.ranges) {
        ix.check()?;
        let files = placed
            .get(range)
            .ok_or_else(|| bad("missing MDS file sequence"))?;
        let mdf = files.first().ok_or_else(|| bad("MDS without its MDF"))?;
        let (layout, subchannel) = layout(t, h.dvd)?;
        let pitch = super::pitch(layout, subchannel);
        let mut available = 0u64;
        for (i, part) in files.iter().enumerate() {
            let offset = if i == 0 { t.start } else { 0 };
            let len = part
                .len
                .checked_sub(offset)
                .ok_or_else(|| bad("MDS track starts past the end of its MDF"))?;
            // A CD can store the next track, with a different sector
            // size, in the unused tail of this track's final file.
            let consumes_rest = h.dvd || i + 1 < files.len();
            if files.len() > 1 && (len == 0 || (consumes_rest && !len.is_multiple_of(pitch))) {
                return Err(bad("empty or incomplete sectors in split MDF"));
            }
            available = available
                .checked_add(len)
                .ok_or_else(|| bad("MDF length overflow"))?;
        }
        let (pregap, sectors) = if h.dvd {
            // On a DVD the extra field holds the sector count itself.
            // A split image needs it to prove that the final file is complete.
            if files.len() > 1 && t.extra != available / pitch {
                return Err(bad("split MDF length disagrees with DVD sector count"));
            }
            (0, available / pitch)
        } else {
            let extra = field(b, t.extra, 8)?;
            (le32(extra, 0), le32(extra, 4))
        };
        if let [_, .., last] = files
            && sectors <= (available - last.len) / pitch
        {
            return Err(bad("MDS track does not reach its last MDF"));
        }
        if sectors > available / pitch {
            return Err(bad(&format!(
                "MDS track {} goes past the end of its MDF",
                t.point
            )));
        }
        tracks.push(Track {
            number: u32::from(t.point),
            layout,
            subchannel,
            lba: t.sector,
            at: mdf.at + t.start,
            sectors,
            tail: 0,
            pregap,
            // Only its length is recorded.
            gap: Vec::new(),
            after: Vec::new(),
            file: Some(if files.len() == 1 {
                mdf.name.clone()
            } else {
                format!("{} ({} parts)", mdf.name, files.len())
            }),
        });
    }
    ix.fact(
        "Disc format",
        format!("Alcohol 120% image (MDS {}.{})", b[16], b[17]),
    );
    ix.fact("Sessions", h.sessions.len().to_string());
    if h.dvd {
        ix.fact("Medium", "DVD");
    }
    Ok(tracks)
}
