//! WAVE and AIFF files that a CUE sheet names: the place of the samples
//! after the header. Only the format of an audio CD is read, 16-bit stereo
//! PCM at 44.1 kHz, because the times in a sheet count CD frames.
use super::super::super::index::{Index, Span, bad, le16, le32};
use super::Layout;
use crate::archive::ArchiveError;

/// Chunks before the samples are few: a format, a date, a title.
const MAX_CHUNKS: usize = 4096;
/// One sample for the left and one for the right channel.
const SAMPLE_FRAME: u64 = 4;
/// 44100 as an 80-bit extended float.
const AIFF_RATE: [u8; 10] = [0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0];

/// The samples of one file, as whole sample frames.
pub(super) struct Sound {
    pub layout: Layout,
    pub samples: Span,
}

/// Find the samples of `file`. `name` is for messages.
pub(super) fn locate(ix: &mut Index<'_>, file: Span, name: &str) -> Result<Sound, ArchiveError> {
    let head = ix.read(file.part(0, file.len.min(12))?)?;
    match (head.get(..4), head.get(8..12)) {
        (Some(b"RIFF"), Some(b"WAVE")) => wave(ix, file, name),
        (Some(b"FORM"), Some(b"AIFF" | b"AIFC")) => aiff(ix, file, name),
        _ => Err(other(name, known(&head))),
    }
}

/// What a file that is neither WAVE nor AIFF starts with.
fn known(head: &[u8]) -> Option<&'static str> {
    Some(match head {
        [b'f', b'L', b'a', b'C', ..] => "FLAC",
        [b'M', b'A', b'C', b' ' | b'F', ..] => "Monkey's Audio",
        [b'w', b'v', b'p', b'k', ..] => "WavPack",
        [b'T', b'T', b'A', b'1' | b'2', ..] => "TTA",
        [b'O', b'g', b'g', b'S', ..] => "Ogg",
        [b'I', b'D', b'3', ..] => "MP3",
        [0xff, second, ..] if second & 0xe0 == 0xe0 => "MP3",
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => "MP4",
        _ => return None,
    })
}

fn other(name: &str, format: Option<&str>) -> ArchiveError {
    ArchiveError::Unsupported(match format {
        Some(format) => format!(
            "“{name}” is compressed sound ({format}). ArcForge reads the tracks of a CUE sheet from uncompressed WAVE and AIFF files."
        ),
        None => format!("“{name}” is not a WAVE or AIFF file, as the CUE sheet says."),
    })
}

/// A WAVE or AIFF file with samples that a CD cannot hold.
fn not_cd(name: &str, found: &str) -> ArchiveError {
    ArchiveError::Unsupported(format!(
        "“{name}” has {found}. The times in a CUE sheet are for the sound of an audio CD: 16-bit stereo at 44.1 kHz without compression."
    ))
}

fn format_of(channels: u64, bits: u64, rate: Option<u64>) -> String {
    let rate = rate.map_or_else(|| "another sample rate".into(), |rate| format!("{rate} Hz"));
    let plural = if channels == 1 { "" } else { "s" };
    format!("{channels} channel{plural}, {bits}-bit samples and {rate}")
}

/// Walk the chunks of `file` from byte 12. `size` reads a chunk's length,
/// `visit` takes its name and body and says when it has seen enough.
fn chunks(
    ix: &mut Index<'_>,
    file: Span,
    size: fn(&[u8]) -> u64,
    mut visit: impl FnMut(&mut Index<'_>, &[u8], Span, u64) -> Result<bool, ArchiveError>,
) -> Result<(), ArchiveError> {
    let mut at = 12;
    for _ in 0..MAX_CHUNKS {
        if file.len - at < 8 {
            return Ok(());
        }
        let head = ix.read(file.part(at, 8)?)?;
        let declared = size(&head[4..]);
        at += 8;
        // The length may be wrong: a program that cannot go back writes 0
        // or the largest number, and a copy may be cut short.
        let body = file.part(at, declared.min(file.len - at))?;
        if visit(ix, &head[..4], body, declared)? {
            return Ok(());
        }
        at = at
            .saturating_add(declared)
            .saturating_add(declared % 2)
            .min(file.len);
    }
    Err(bad("a sound file with too many chunks"))
}

/// Whole sample frames, with a warning for a file that ends early.
fn whole(ix: &mut Index<'_>, name: &str, body: Span, declared: u64) -> Result<Span, ArchiveError> {
    if declared > body.len {
        ix.warnings.push(format!(
            "“{name}” ends before its sound does. The last track is shorter."
        ));
    }
    body.part(0, body.len - body.len % SAMPLE_FRAME)
}

fn wave(ix: &mut Index<'_>, file: Span, name: &str) -> Result<Sound, ArchiveError> {
    let mut format = false;
    let mut samples = None;
    let size = |b: &[u8]| le32(b, 0);
    chunks(ix, file, size, |ix, id, body, declared| {
        match id {
            b"fmt " if body.len >= 16 => {
                let f = ix.read(body.part(0, body.len.min(40))?)?;
                let tag = match le16(&f, 0) {
                    // WAVE_FORMAT_EXTENSIBLE names the format in a GUID
                    // that starts with the old number.
                    0xfffe if f.len() >= 40 => le16(&f, 24),
                    tag => tag,
                };
                if tag != 1 {
                    return Err(not_cd(name, "samples that are not 16-bit PCM"));
                }
                let (channels, rate, bits) = (le16(&f, 2), le32(&f, 4), le16(&f, 14));
                if (channels, rate, bits) != (2, 44_100, 16) {
                    return Err(not_cd(name, &format_of(channels, bits, Some(rate))));
                }
                format = true;
            }
            b"data" => {
                // A program that writes to a pipe does not know the length.
                let left = file.end() - body.at;
                let open = matches!(declared, 0 | 0xffff_ffff) && left != 0;
                let (body, declared) = if open {
                    (
                        Span {
                            at: body.at,
                            len: left,
                        },
                        left,
                    )
                } else {
                    (body, declared)
                };
                samples = Some(whole(ix, name, body, declared)?);
            }
            _ => {}
        }
        Ok(samples.is_some())
    })?;
    match samples {
        Some(samples) if format => Ok(Sound {
            layout: Layout::Audio,
            samples,
        }),
        _ => Err(bad(&format!("“{name}” is a WAVE file without samples"))),
    }
}

fn aiff(ix: &mut Index<'_>, file: Span, name: &str) -> Result<Sound, ArchiveError> {
    let compressed = ix.read(file.part(8, 4)?)? == b"AIFC";
    let mut layout = None;
    let mut samples = None;
    let size = |b: &[u8]| u64::from(u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    let be16 = |b: &[u8], at: usize| u64::from(u16::from_be_bytes([b[at], b[at + 1]]));
    chunks(ix, file, size, |ix, id, body, declared| {
        match id {
            b"COMM" if body.len >= if compressed { 22 } else { 18 } => {
                let c = ix.read(body.part(0, body.len.min(22))?)?;
                let order = match c.get(18..22) {
                    Some(b"sowt") if compressed => Layout::Audio,
                    Some(b"NONE" | b"twos") if compressed => Layout::AudioBigEndian,
                    _ if compressed => {
                        return Err(not_cd(name, "compressed samples"));
                    }
                    _ => Layout::AudioBigEndian,
                };
                let (channels, bits) = (be16(&c, 0), be16(&c, 6));
                let cd_rate = c[8..18] == AIFF_RATE;
                if (channels, bits, cd_rate) != (2, 16, true) {
                    let rate = cd_rate.then_some(44_100);
                    return Err(not_cd(name, &format_of(channels, bits, rate)));
                }
                layout = Some(order);
            }
            b"SSND" if body.len >= 8 => {
                let head = ix.read(body.part(0, 8)?)?;
                let skip = 8 + size(&head);
                let body = body.part(skip, body.len.saturating_sub(skip))?;
                samples = Some(whole(ix, name, body, declared.saturating_sub(skip))?);
            }
            _ => {}
        }
        // The two chunks may come in either order.
        Ok(layout.is_some() && samples.is_some())
    })?;
    match (layout, samples) {
        (Some(layout), Some(samples)) => Ok(Sound { layout, samples }),
        _ => Err(bad(&format!("“{name}” is an AIFF file without samples"))),
    }
}
