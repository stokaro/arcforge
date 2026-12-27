//! Disc images that keep tracks: a CUE sheet with its files, Nero NRG,
//! Alcohol MDS with its MDF, and UltraISO ISZ. Each track is one file: a
//! data track as the 2048-byte sectors its file system reads, a Mode 2
//! Form 2 track (Video CD, CD-i) as its 2324-byte sectors, an audio track
//! as WAV, or as AIFF when its samples are big-endian. Raw sectors are
//! checked as they are read: sync, header address and mode, the Mode 2
//! subheaders and the EDC. Subchannel bytes after a sector are skipped.
//!
//! A CUE sheet and an MDS descriptor name the files that hold the sectors.
//! They are resolved beside the selected file under the open's sidecar
//! policy and read as one source with it, so a change to any of them ends
//! the document.
pub(super) mod cue;
pub(super) mod isz;
pub(super) mod mds;
pub(super) mod nrg;
pub(super) mod raw;
mod sector;
mod sound;

use super::super::super::registry::{OpenedArchive, ProviderSource};
use super::super::super::source::{
    ImageOrigin, JoinedSource, PartFile, Parts, ReadSource, SidecarAccess, SidecarKind,
    SidecarReference,
};
use super::super::index::{Index, Piece, Ranges, Span, bad};
use super::filesystem::apart;
use super::image::{Mapping, Stride};
use crate::archive::{
    ArchiveError, ArchiveLimits, CancellationToken, FormatDetail, OpenProgressSink,
};
use std::sync::Arc;

pub(in crate::archive::views) const CUE: &str = "cue";
pub(in crate::archive::views) const NRG: &str = "nrg";
pub(in crate::archive::views) const MDS: &str = "mds";
pub(in crate::archive::views) const ISZ: &str = "isz";
/// Sectors without a file that describes them.
pub(in crate::archive::views) const SECTORS: &str = "cd-sectors";

/// A disc holds tracks 1 to 99.
pub(super) const MAX_TRACK: u32 = 99;
/// The user bytes of a data sector, as a file system reads them.
pub(super) const USER: u64 = 2048;
/// A CUE sheet or MDS descriptor is text or a few tables.
const MAX_DESCRIPTOR: u64 = 1 << 20;

/// Whether `format` is read from files beside the selected one.
pub(in crate::archive::views) fn is_set(format: &str) -> bool {
    matches!(format, CUE | MDS)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Layout {
    /// 2048 user bytes a sector: Mode 1 or Mode 2 Form 1 without headers.
    Cooked,
    /// 2324 user bytes a sector: Mode 2 Form 2 without headers.
    Form2Cooked,
    /// 2352-byte Mode 1 sectors.
    Mode1,
    /// 2352-byte Mode 2 sectors. The track's first sector sets the form
    /// its file reads.
    Mode2,
    /// 2336-byte Mode 2 sectors without sync and header.
    Mode2Bare,
    /// 2352-byte frames of 16-bit stereo PCM at 44.1 kHz, little-endian.
    Audio,
    /// The same frames with big-endian samples, as a CUE sheet's MOTOROLA
    /// file holds them.
    AudioBigEndian,
}

/// The P-W subchannel bytes that may follow each 2352-byte sector.
pub(super) const SUBCHANNEL: u64 = 96;
/// One audio sample for the left and one for the right channel.
const SAMPLE: u64 = 4;
/// The bytes of one CD frame, raw sector or audio.
const FRAME: u64 = 2352;
/// The user bytes of a Mode 2 Form 2 sector.
pub(super) const FORM2_USER: u64 = 2324;

impl Layout {
    pub fn pitch(self) -> u64 {
        match self {
            Self::Cooked => USER,
            Self::Form2Cooked => FORM2_USER,
            Self::Mode2Bare => 2336,
            Self::Mode1 | Self::Mode2 | Self::Audio | Self::AudioBigEndian => FRAME,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Cooked => "Data, 2048-byte sectors",
            Self::Form2Cooked => "Mode 2 Form 2, 2324-byte sectors",
            Self::Mode1 => "Mode 1, 2352-byte sectors",
            Self::Mode2 => "Mode 2, 2352-byte sectors",
            Self::Mode2Bare => "Mode 2, 2336-byte sectors",
            Self::Audio => "Audio, 2352-byte frames",
            Self::AudioBigEndian => "Audio, 2352-byte big-endian frames",
        }
    }
    pub fn is_audio(self) -> bool {
        matches!(self, Self::Audio | Self::AudioBigEndian)
    }
    /// Whether a sector of this layout is a whole 2352-byte frame, which
    /// subchannel bytes may follow.
    fn framed(self) -> bool {
        self.pitch() == FRAME
    }
}

/// One track as an image records it: where its sectors start in the
/// opened source and how many it has after its pregap.
pub(super) struct Track {
    pub number: u32,
    pub layout: Layout,
    /// Whether 96 subchannel bytes follow each stored sector.
    pub subchannel: bool,
    /// The disc sector of index 1, which a file system on the track
    /// counts from.
    pub lba: u64,
    pub at: u64,
    pub sectors: u64,
    /// The bytes of an audio track after its last whole sector.
    pub tail: u64,
    /// Sectors between the pregap start and index 1. They are not in the
    /// file of this track.
    pub pregap: u64,
    /// Where those sectors are, if the image stores them.
    pub gap: Vec<Part>,
    /// The file that holds the track, when it is not the selected one.
    pub file: Option<String>,
    /// Sound after the track's own that belongs to it, from [`join_gaps`].
    pub after: Vec<Part>,
}

/// Stored bytes of one track, and the file they are in.
#[derive(Clone)]
pub(super) struct Part {
    pub span: Span,
    /// The byte order of the sound.
    pub layout: Layout,
    pub file: Option<String>,
}

impl Track {
    /// The stored bytes of one sector.
    pub fn pitch(&self) -> u64 {
        pitch(self.layout, self.subchannel)
    }

    /// All stored bytes of the track.
    fn span(&self, whole: Span) -> Result<Span, ArchiveError> {
        let sectors = whole.table(self.at, self.sectors, self.pitch())?;
        whole.part(self.at, sectors.len.saturating_add(self.tail))
    }
}

/// The stored bytes of one sector of `layout`, with `subchannel` bytes.
pub(super) fn pitch(layout: Layout, subchannel: bool) -> u64 {
    layout.pitch() + if subchannel { SUBCHANNEL } else { 0 }
}

/// The two seconds of silence that every CD has before its first track.
/// Some images store them.
const LEAD_IN: u64 = 150;

/// Give the sound of a stored pregap to the audio track before it, as a CD
/// player does: it changes tracks at index 1. On a recording of a concert
/// the applause goes on through the pregap. Sound before the first track,
/// where some discs hide a song, becomes track 0. A pregap after a data
/// track stays out: a player does not play it.
fn join_gaps(ix: &mut Index<'_>, tracks: &mut Vec<Track>) -> Result<(), ArchiveError> {
    for i in 1..tracks.len() {
        let (before, after) = tracks.split_at_mut(i);
        let (last, next) = (&mut before[i - 1], &mut after[0]);
        if !next.layout.is_audio() || !last.layout.is_audio() {
            continue;
        }
        let pitch = next.pitch();
        for part in std::mem::take(&mut next.gap) {
            let alike = (last.layout, last.subchannel) == (part.layout, next.subchannel);
            let end = last
                .sectors
                .checked_mul(last.pitch())
                .and_then(|len| len.checked_add(last.at));
            let follows = end == Some(part.span.at) && last.tail == 0 && last.after.is_empty();
            if alike && follows && part.span.len.is_multiple_of(pitch) {
                last.sectors += part.span.len / pitch;
            } else if alike && !last.subchannel {
                last.after.push(part);
            } else {
                ix.warnings.push(format!(
                    "Track {} stores its pregap in another form than track {}, so the pregap is in neither file.",
                    next.number, last.number
                ));
            }
        }
    }
    let Some(first) = tracks.first_mut().filter(|t| t.layout.is_audio()) else {
        return Ok(());
    };
    let gap = std::mem::take(&mut first.gap);
    let (subchannel, pitch, count) = (first.subchannel, first.pitch(), gap.len());
    let sectors = gap.iter().map(|part| part.span.len / pitch).sum::<u64>();
    let mut parts = gap.into_iter();
    let Some(start) = parts.next() else {
        return Ok(());
    };
    let mut after: Vec<Part> = parts.collect();
    after.retain(|part| part.layout == start.layout);
    if after.len() + 1 != count {
        ix.warnings.push(
            "The sound before track 1 is in files of different byte orders, so only the first is in Track 00."
                .into(),
        );
    }
    if subchannel && !(after.is_empty() && start.span.len.is_multiple_of(pitch)) {
        return Ok(());
    }
    if sectors <= LEAD_IN {
        let mut sound = false;
        for part in std::iter::once(&start).chain(&after) {
            let bytes = ix.read(part.span)?;
            sound |= bytes
                .chunks(pitch as usize)
                .any(|frame| frame.iter().take(FRAME as usize).any(|b| *b != 0));
        }
        if !sound {
            return Ok(());
        }
    }
    let lba = tracks[0].lba;
    tracks.insert(
        0,
        Track {
            number: 0,
            layout: start.layout,
            subchannel,
            lba,
            at: start.span.at,
            sectors: start.span.len / pitch,
            tail: start.span.len % pitch,
            pregap: 0,
            gap: Vec::new(),
            file: start.file,
            after,
        },
    );
    Ok(())
}

/// List `tracks`, which must be in order and must not overlap.
pub(super) fn publish(
    ix: &mut Index<'_>,
    whole: Span,
    mut tracks: Vec<Track>,
    format: &str,
) -> Result<(), ArchiveError> {
    if tracks.is_empty() {
        return Err(bad("disc image without tracks"));
    }
    let mut last = 0;
    for t in &tracks {
        if t.number <= last || t.number > MAX_TRACK {
            return Err(bad("track numbers out of order"));
        }
        last = t.number;
        if t.sectors == 0 && t.tail == 0 {
            return Err(bad(&format!("track {} has no sectors", t.number)));
        }
        if t.subchannel && !t.layout.framed() {
            return Err(bad(&format!(
                "track {} has subchannel data without frames",
                t.number
            )));
        }
    }
    ix.fact("Tracks", tracks.len().to_string());
    correct_places(ix, whole, &mut tracks)?;
    join_gaps(ix, &mut tracks)?;
    let mut claimed = Ranges::default();
    for t in &tracks {
        claimed.add(t.span(whole)?)?;
        for part in &t.after {
            claimed.add(whole.part(part.span.at, part.span.len)?)?;
        }
    }
    for t in tracks {
        let cdg = format == CUE && t.subchannel;
        add(ix, whole, t, cdg)?;
    }
    Ok(())
}

/// The gap between two sessions is often not in an image, and a CUE sheet does
/// not say it. A raw sector has its place on the disc, so a track can be later
/// than the lengths of the ones before it say.
fn correct_places(
    ix: &mut Index<'_>,
    whole: Span,
    tracks: &mut [Track],
) -> Result<(), ArchiveError> {
    let mut missing = 0;
    for track in tracks {
        track.lba += missing;
        if !matches!(track.layout, Layout::Mode1 | Layout::Mode2) || track.sectors == 0 {
            continue;
        }
        // Two sectors have to agree, as the first one can be damaged.
        let mut places = [None; 2];
        for (index, place) in (0..track.sectors.min(2)).zip(&mut places) {
            let at = track.at + index * track.pitch();
            let head = apart(whole.part(at, 16).and_then(|place| ix.read(place)))?;
            let address = head.ok().filter(|head| sector::is_synced(head));
            let address = address.and_then(|head| sector::address(&head));
            *place = address.and_then(|address| u64::from(address).checked_sub(LEAD_IN + index));
        }
        let place = places[0].filter(|_| track.sectors == 1 || places[0] == places[1]);
        if let Some(later) = place.and_then(|place| place.checked_sub(track.lba)) {
            missing += later;
            track.lba += later;
        }
    }
    Ok(())
}

fn add(ix: &mut Index<'_>, whole: Span, t: Track, cdg: bool) -> Result<(), ArchiveError> {
    ix.check()?;
    let pitch = t.pitch();
    let span = t.span(whole)?;
    let mode = if cdg {
        format!("CD+G, {}", t.layout.label())
    } else if t.subchannel {
        format!("{}, with 96 subchannel bytes", t.layout.label())
    } else {
        t.layout.label().into()
    };
    let later: u64 = t.after.iter().map(|part| part.span.len).sum();
    let sectors = t.sectors + later / pitch;
    let mut details = vec![
        FormatDetail::new("Track", t.number.to_string()),
        FormatDetail::new("Track mode", mode),
        FormatDetail::new("Sectors", sectors.to_string()),
        FormatDetail::new(
            "Start sector",
            if t.number == 0 {
                // Track 0 ends where track 1 starts, often at sector 0.
                (i128::from(t.lba) - i128::from(sectors)).to_string()
            } else {
                t.lba.to_string()
            },
        ),
        FormatDetail::new("Stored bytes", (span.len + later).to_string()),
    ];
    if t.pregap != 0 {
        details.push(FormatDetail::new("Pregap sectors", t.pregap.to_string()));
    }
    let mut files: Vec<&str> = Vec::new();
    for file in std::iter::once(&t.file).chain(t.after.iter().map(|part| &part.file)) {
        files.extend(file.as_deref().filter(|file| !files.contains(file)));
    }
    if !files.is_empty() {
        details.push(FormatDetail::new("Image file", files.join(", ")));
    }
    let name = |extension| format!("Track {:02}.{extension}", t.number);
    let parts = match t.layout {
        Layout::Audio | Layout::AudioBigEndian => {
            let len = t
                .sectors
                .checked_mul(FRAME)
                .and_then(|len| len.checked_add(t.tail)?.checked_add(later))
                .ok_or_else(|| bad("audio track size overflow"))?;
            let body = if t.subchannel {
                // Each frame is followed by subchannel bytes that are not
                // part of the sound.
                let mut map = Mapping::strided(Stride {
                    pitch,
                    offset: 0,
                    unit: FRAME,
                    seed: 0,
                    check: sector::none,
                })?;
                map.sectors(ix, span.at, t.sectors)?;
                Piece::Disk(Arc::new(map))
            } else {
                Piece::Source(span)
            };
            let (header, extension) = if t.layout == Layout::Audio {
                (wav(len)?, "wav")
            } else {
                (aiff(len)?, "aiff")
            };
            let mut pieces = vec![Piece::Ready(header), body];
            pieces.extend(t.after.iter().map(|part| Piece::Source(part.span)));
            ix.add(name(extension), b"", span.at, pieces, details)?;
            if cdg {
                // Preserve the interleaved P-W symbols exactly as stored.
                // Subchannel bytes in other image formats may have a different layout.
                let mut map = Mapping::strided(Stride {
                    pitch,
                    offset: FRAME,
                    unit: SUBCHANNEL,
                    seed: 0,
                    check: sector::none,
                })?;
                map.sectors(ix, span.at, t.sectors)?;
                ix.add(
                    name("sub"),
                    b"",
                    span.part(FRAME, SUBCHANNEL)?.at,
                    vec![Piece::Disk(Arc::new(map))],
                    vec![
                        FormatDetail::new("Track", t.number.to_string()),
                        FormatDetail::new("Track mode", "CD+G, raw P-W subchannels".into()),
                        FormatDetail::new("Sectors", t.sectors.to_string()),
                    ],
                )?;
            }
            return Ok(());
        }
        Layout::Cooked | Layout::Form2Cooked => {
            let mut map = Mapping::with_sector(t.layout.pitch());
            map.data(ix, span)?;
            (
                map,
                if t.layout == Layout::Cooked {
                    "iso"
                } else {
                    "dat"
                },
            )
        }
        raw => {
            // A raw track has sectors of its mode at both ends. One of them
            // can be damaged, and reading it says so. The first sound
            // address is what the headers continue, and its form is the
            // form of the file.
            let tried = t.sectors.min(TRIED);
            let (seed, form2) = sound(ix, span, &t, None, 0..tried)?;
            let last = (t.sectors - tried..t.sectors).rev();
            sound(ix, span, &t, Some(seed), last)?;
            let (stride, _) = stride(raw, form2, pitch, seed);
            if form2 {
                details.push(FormatDetail::new(
                    "Sector form",
                    "Mode 2 Form 2, 2324 user bytes".into(),
                ));
            }
            let mut map = Mapping::strided(stride)?;
            map.sectors(ix, span.at, t.sectors)?;
            (map, if form2 { "dat" } else { "iso" })
        }
    };
    let (mut map, extension) = parts;
    let path = name(extension);
    map.on_disc(t.lba, &path);
    ix.add(
        path,
        b"",
        span.at,
        vec![Piece::Disk(Arc::new(map))],
        details,
    )?;
    Ok(())
}

/// How many sectors at an end of a raw track are looked at for a sound one.
const TRIED: u64 = 16;

/// The first sound sector among those with these numbers: the address that the
/// track starts with, when it is not given, and whether its form is Form 2.
fn sound(
    ix: &mut Index<'_>,
    span: Span,
    t: &Track,
    start: Option<u32>,
    numbers: impl Iterator<Item = u64>,
) -> Result<(u32, bool), ArchiveError> {
    let mut problem = None;
    for index in numbers {
        let sector = ix.read(span.part(index * t.pitch(), t.pitch())?)?;
        let seed = match t.layout {
            Layout::Mode2Bare => Some(0),
            _ if start.is_some() => start,
            _ => sector::address(&sector).and_then(|at| at.checked_sub(index as u32)),
        };
        let form2 = match t.layout {
            Layout::Mode2 => sector::is_form2(&sector[16..]),
            Layout::Mode2Bare => sector::is_form2(&sector),
            _ => false,
        };
        let result = seed
            .ok_or_else(|| bad(&format!("sector {index} has no address")))
            .and_then(|seed| {
                let (_, check) = stride(t.layout, form2, t.pitch(), seed);
                check(&sector, index, seed).map(|()| (seed, form2))
            });
        match result {
            Ok(found) => return Ok(found),
            Err(ArchiveError::InvalidArchive(reason)) => {
                problem.get_or_insert(format!(
                    "{reason} (track {}, {})",
                    t.number,
                    t.layout.label()
                ));
            }
            Err(error) => return Err(error),
        }
    }
    Err(ArchiveError::InvalidArchive(problem.unwrap_or_default()))
}

/// How reading takes the user bytes out of a stored raw sector of `pitch`
/// bytes, and what opening checks of a track's first and last sector.
fn stride(layout: Layout, form2: bool, pitch: u64, seed: u32) -> (Stride, sector::Check) {
    let (offset, unit, check, open): (u64, u64, sector::Check, sector::Check) =
        match (layout, form2) {
            (Layout::Mode2, false) => (24, USER, sector::mode2, sector::mode2_layout),
            (Layout::Mode2, true) => (24, FORM2_USER, sector::mode2_form2, sector::mode2_layout),
            (Layout::Mode2Bare, false) => (8, USER, sector::mode2_bare, sector::mode2_bare_layout),
            (Layout::Mode2Bare, true) => (
                8,
                FORM2_USER,
                sector::mode2_bare_form2,
                sector::mode2_bare_layout,
            ),
            _ => (16, USER, sector::mode1, sector::mode1),
        };
    let stride = Stride {
        pitch,
        offset,
        unit,
        seed,
        check,
    };
    (stride, open)
}

/// A WAV header for `len` bytes of CD audio.
fn wav(len: u64) -> Result<Vec<u8>, ArchiveError> {
    let data = u32::try_from(len)
        .ok()
        .filter(|n| *n <= u32::MAX - 36)
        .ok_or_else(|| ArchiveError::Unsupported("An audio track over 4 GiB.".into()))?;
    let mut header = Vec::with_capacity(44);
    header.extend_from_slice(b"RIFF");
    header.extend_from_slice(&(36 + data).to_le_bytes());
    header.extend_from_slice(b"WAVEfmt ");
    header.extend_from_slice(&16u32.to_le_bytes());
    header.extend_from_slice(&1u16.to_le_bytes()); // PCM
    header.extend_from_slice(&2u16.to_le_bytes()); // stereo
    header.extend_from_slice(&44_100u32.to_le_bytes());
    header.extend_from_slice(&176_400u32.to_le_bytes());
    header.extend_from_slice(&4u16.to_le_bytes());
    header.extend_from_slice(&16u16.to_le_bytes());
    header.extend_from_slice(b"data");
    header.extend_from_slice(&data.to_le_bytes());
    Ok(header)
}

/// An AIFF header for `len` bytes of big-endian CD audio.
fn aiff(len: u64) -> Result<Vec<u8>, ArchiveError> {
    let data = u32::try_from(len)
        .ok()
        .filter(|n| *n <= u32::MAX - 46)
        .ok_or_else(|| ArchiveError::Unsupported("An audio track over 4 GiB.".into()))?;
    let mut header = Vec::with_capacity(54);
    header.extend_from_slice(b"FORM");
    header.extend_from_slice(&(46 + data).to_be_bytes());
    header.extend_from_slice(b"AIFFCOMM");
    header.extend_from_slice(&18u32.to_be_bytes());
    header.extend_from_slice(&2u16.to_be_bytes()); // stereo
    header.extend_from_slice(&(data / 4).to_be_bytes()); // sample frames
    header.extend_from_slice(&16u16.to_be_bytes());
    // 44100 as an 80-bit extended float: exponent 16383 + 15.
    header.extend_from_slice(&[0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0]);
    header.extend_from_slice(b"SSND");
    header.extend_from_slice(&(8 + data).to_be_bytes());
    header.extend_from_slice(&[0; 8]); // offset and block size
    Ok(header)
}

/// What a CUE sheet or an MDS descriptor names: the files that hold its
/// tracks, each resolved beside it.
pub(super) struct Named {
    pub reference: SidecarReference,
    pub display: String,
    /// What the name may be when the descriptor's text is not UTF-8.
    pub readings: Vec<String>,
    /// Whether the file is sound with a header, not sectors.
    pub sound: bool,
}

/// Resolve the file that `name` stands for. A name in an unknown encoding is
/// the reading that a file has, if only one file fits.
fn resolve(
    parts: &Arc<Parts>,
    access: &SidecarAccess,
    name: &Named,
) -> Result<Arc<PartFile>, ArchiveError> {
    let find = |reference: SidecarReference| {
        access.budget.check()?;
        parts.resolve(
            SidecarKind::Extent,
            reference,
            &[access.selected],
            &access.budget,
        )
    };
    let mut found: Option<Arc<PartFile>> = None;
    let mut denied = None;
    if access
        .resolver
        .policy()
        .chosen_path(&name.reference)
        .is_none()
    {
        for reading in &name.readings {
            let file = match find(SidecarReference::Stored(reading.clone())) {
                Ok(file) => file,
                Err(ArchiveError::MissingSidecar { .. }) => continue,
                Err(error @ ArchiveError::SidecarDenied { .. }) => {
                    denied.get_or_insert(error);
                    continue;
                }
                Err(error) => return Err(error),
            };
            match &found {
                None => found = Some(file),
                Some(first) if first.key() == file.key() => parts.forget(&file),
                Some(_) => {
                    return Err(ArchiveError::Unsupported(format!(
                        "The CUE sheet is not UTF-8, and more than one file fits the name “{}”. Save the sheet as UTF-8.",
                        name.display
                    )));
                }
            }
        }
    }
    match (found, denied) {
        (Some(file), _) => Ok(file),
        (None, Some(error)) => Err(error),
        (None, None) => find(name.reference.clone()),
    }
}

/// Open a disc descriptor or the first segment with its neighboring files.
pub(in crate::archive::views) fn open_set(
    source: ProviderSource,
    format: &'static str,
    head: Vec<u8>,
    sidecars: Option<&SidecarAccess>,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<OpenedArchive, ArchiveError> {
    let kind = match format {
        CUE => "A CUE sheet",
        ISZ => "A split ISZ image",
        _ => "An MDS file",
    };
    let Some(access) = sidecars else {
        return Err(ArchiveError::Unsupported(format!(
            "{kind} names the files that hold its tracks. Open it from its own folder, not from inside another file."
        )));
    };
    if format == ISZ {
        return isz::open_set(source, &head[..48], access, limits, cancel, progress);
    }
    let ProviderSource { path, file, meter } = source;
    let marked = file.try_clone()?;
    // The index meters every read, so the parts count into a private counter.
    let parts = Parts::new(Arc::clone(&access.resolver), Arc::default(), &access.budget);
    let selected = parts.push_selected(&path, file)?;
    let length = selected.len();
    if length > MAX_DESCRIPTOR.min(limits.max_metadata_bytes) {
        return Err(bad(&format!("{kind} longer than 1 MiB")));
    }
    let mut text = head;
    let at = text.len() as u64;
    let rest = length.checked_sub(at).ok_or(ArchiveError::SourceChanged)?;
    if rest > limits.max_read_bytes.saturating_sub(meter.total()) {
        return Err(ArchiveError::LimitExceeded("disc descriptor".into()));
    }
    if rest != 0 {
        text.extend(part_bytes(&selected, at, rest, cancel)?);
        meter.add(rest);
    }
    let (named, mds) = if format == CUE {
        (cue::files(&text)?, None)
    } else {
        let (files, plan) = mds::files(&text, &path)?;
        (files, Some(plan))
    };
    let mut resolved = std::collections::HashSet::new();
    let mut files = Vec::with_capacity(named.len());
    for name in &named {
        cancel.check()?;
        access.budget.check()?;
        let file = resolve(&parts, access, name)?;
        if !resolved.insert(file.key()) {
            return Err(bad(if mds.is_some() {
                "MDS names the same MDF more than once"
            } else {
                "two names in the CUE sheet lead to the same file"
            }));
        }
        files.push(file);
    }
    let joined = Arc::new(JoinedSource::new(Arc::clone(&parts))?);
    let whole = Span::whole(joined.len());
    let mut ix = Index::from_source(joined, path.clone(), meter, limits, cancel, progress);
    // Read the descriptor again through the index, so the listing's
    // revision covers it.
    if ix.read(Span::whole(length))? != text {
        return Err(ArchiveError::SourceChanged);
    }
    let mut start = length;
    let mut placed = Vec::with_capacity(files.len());
    for (file, name) in files.iter().zip(&named) {
        let whole = Span {
            at: start,
            len: file.len(),
        };
        start += file.len();
        // The name as it is on the disk, when the sheet's is not readable.
        let label = if name.readings.is_empty() {
            name.display.clone()
        } else {
            file.path().file_name().map_or_else(
                || name.display.clone(),
                |n| n.to_string_lossy().into_owned(),
            )
        };
        let sound = name
            .sound
            .then(|| sound::locate(&mut ix, whole, &label))
            .transpose()?;
        let samples = sound.as_ref().map_or(whole, |sound| sound.samples);
        placed.push(Placed {
            at: samples.at,
            len: samples.len,
            sound: sound.map(|sound| sound.layout),
            name: label,
        });
    }
    let tracks = match mds {
        None => {
            ix.fact("Disc format", "CUE sheet");
            cue::tracks(&text, &placed, &mut ix.warnings)?
        }
        Some(plan) => mds::tracks(&mut ix, &text, &placed, plan)?,
    };
    publish(&mut ix, whole, tracks, format)?;
    let origin = Arc::new(ImageOrigin { path, file: marked });
    ix.finish_from(origin, format)
}

/// Where the sectors of one named file start in the joined source.
pub(super) struct Placed {
    pub at: u64,
    pub len: u64,
    /// The byte order of a file of sound, which its header decides.
    pub sound: Option<Layout>,
    pub name: String,
}

fn part_bytes(
    file: &Arc<PartFile>,
    start: u64,
    length: u64,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, ArchiveError> {
    let mut bytes = vec![0; length as usize];
    let mut at = 0;
    while at < bytes.len() {
        cancel.check()?;
        let n = file.read_at(start + at as u64, &mut bytes[at..])?;
        if n == 0 {
            return Err(ArchiveError::SourceChanged);
        }
        at += n;
    }
    Ok(bytes)
}
