//! Alcohol 120% descriptors (MDS version 1) and the MDF file they name.
//! An 88-byte header points to one 24-byte block per session; a session
//! points to its 80-byte track blocks, which include the lead-in entries
//! A0 to A2. A track block gives the mode, the stored sector size, the
//! track's offset in the MDF and an extra block with its pregap and length
//! in sectors; the pregap is not stored. A footer names the MDF, where
//! "*.mdf" means the descriptor's own name with that extension. All
//! numbers are little-endian.
use super::super::super::index::{Index, bad, le16, le32, le64};
use super::{Layout, Named, Placed, SUBCHANNEL, Track};
use crate::archive::ArchiveError;
use crate::archive::source::SidecarReference;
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
    let name = if le32(f, 4) != 0 {
        let units: Vec<u16> = tail
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .take_while(|u| *u != 0)
            .collect();
        String::from_utf16(&units).map_err(|_| bad("invalid UTF-16 MDF name"))?
    } else {
        let end = tail
            .iter()
            .position(|b| *b == 0)
            .ok_or_else(|| bad("unterminated MDF name"))?;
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

/// The one MDF a descriptor names.
pub(super) fn files(b: &[u8], path: &Path) -> Result<Vec<Named>, ArchiveError> {
    let h = header(b)?;
    let mut name = None;
    for t in tracks_of(&h) {
        if t.files != 1 {
            return Err(ArchiveError::Unsupported(
                "An MDF split into several files is not supported.".into(),
            ));
        }
        let this = file_name(b, t.footer)?;
        if name.as_ref().is_some_and(|n| *n != this) {
            return Err(ArchiveError::Unsupported(
                "Tracks in more than one MDF file are not supported.".into(),
            ));
        }
        name = Some(this);
    }
    let name = name.ok_or_else(|| bad("MDS descriptor without tracks"))?;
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
            }
        }
        None => Named {
            reference: SidecarReference::Stored(name.clone()),
            display: name,
        },
    };
    Ok(vec![named])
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

/// The tracks of a descriptor whose MDF is placed in the joined source.
pub(super) fn tracks(
    ix: &mut Index<'_>,
    b: &[u8],
    placed: &[Placed],
) -> Result<Vec<Track>, ArchiveError> {
    let h = header(b)?;
    let mdf = placed.first().ok_or_else(|| bad("MDS without its MDF"))?;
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
    for t in tracks_of(&h) {
        let (layout, subchannel) = layout(t, h.dvd)?;
        let pitch = super::pitch(layout, subchannel);
        let (pregap, sectors) = if h.dvd {
            // A DVD descriptor has no extra block; its track fills the MDF.
            let left = mdf
                .len
                .checked_sub(t.start)
                .ok_or_else(|| bad("MDS track starts past the end of its MDF"))?;
            (0, left / pitch)
        } else {
            let extra = field(b, t.extra, 8)?;
            (le32(extra, 0), le32(extra, 4))
        };
        if t.start
            .checked_add(sectors.saturating_mul(pitch))
            .is_none_or(|end| end > mdf.len)
        {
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
            pregap,
            file: Some(mdf.name.clone()),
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
