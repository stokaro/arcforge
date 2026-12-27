//! El Torito: the images that a computer starts from an optical disc. A
//! catalog has where each of them starts. For most, it does not have how long
//! they are, so the file or the partition at the same place says it.
use super::super::super::index::{Index, Piece, Span, bad, le16, le32};
use super::super::{fat, gpt, mbr};
use super::{FIRST, SECTOR, Twins, iso};
use crate::archive::{ArchiveError, FormatDetail};

const NAME: &[u8] = b"CD001\x01EL TORITO SPECIFICATION";
/// How many descriptors can be before the one of the catalog.
const DESCRIPTORS: u64 = 16;
/// The most of a catalog that is read.
const CATALOG: u64 = 16 * SECTOR;
const ENTRY: usize = 32;

struct Image {
    platform: u8,
    starts: bool,
    media: u8,
    segment: u64,
    /// Sectors of 512 bytes that the computer loads.
    sectors: u64,
    at: u64,
}

impl Image {
    fn parse(row: &[u8], platform: u8) -> Self {
        Self {
            platform,
            starts: row[0] == 0x88,
            media: row[1] & 0x0f,
            segment: le16(row, 2),
            sectors: le16(row, 6),
            at: le32(row, 8) * SECTOR,
        }
    }

    fn platform(&self) -> &'static str {
        match self.platform {
            0 => "BIOS",
            1 => "PowerPC",
            2 => "Mac",
            0xef => "EFI",
            _ => "Unknown",
        }
    }

    fn emulation(&self) -> (&'static str, Option<u64>) {
        match self.media {
            0 => ("None", None),
            1 => ("Floppy disk, 1.2 MB", Some(1_228_800)),
            2 => ("Floppy disk, 1.44 MB", Some(1_474_560)),
            3 => ("Floppy disk, 2.88 MB", Some(2_949_120)),
            4 => ("Hard disk", None),
            _ => ("Unknown", None),
        }
    }
}

/// Where the catalog is, if the disc has one.
fn catalog(ix: &mut Index<'_>, whole: Span) -> Result<Option<Span>, ArchiveError> {
    for n in FIRST..FIRST + DESCRIPTORS {
        let Ok(place) = whole.part(n * SECTOR, 96) else {
            break;
        };
        let b = ix.read(place)?;
        if &b[1..6] != b"CD001" || b[0] == 255 {
            break;
        }
        if b[0] == 0 && b[1..].starts_with(NAME) {
            let at = le32(&b, 71) * SECTOR;
            let len = whole.len.saturating_sub(at).min(CATALOG);
            return (len >= SECTOR).then(|| whole.part(at, len)).transpose();
        }
    }
    Ok(None)
}

pub(in super::super) fn has_boot(ix: &mut Index<'_>, whole: Span) -> Result<bool, ArchiveError> {
    Ok(match catalog(ix, whole)? {
        Some(area) => valid(&ix.read(area.part(0, ENTRY as u64)?)?),
        None => false,
    })
}

/// The first entry, whose words add up to zero.
fn valid(row: &[u8]) -> bool {
    let sum = row.as_chunks::<2>().0.iter();
    row[0] == 1
        && row[30..32] == [0x55, 0xaa]
        && sum.fold(0_u16, |sum, word| sum.wrapping_add(le16(word, 0) as u16)) == 0
}

fn images(b: &[u8]) -> Vec<Image> {
    let mut rows = b.as_chunks::<ENTRY>().0.iter();
    let mut platform = rows.next().map_or(0, |row| row[1]);
    let mut images: Vec<_> = rows
        .next()
        .map(|row| Image::parse(row, platform))
        .into_iter()
        .collect();
    let mut left = 0;
    for row in rows {
        if left > 0 {
            // Another row of the same image.
            if row[0] != 0x44 {
                left -= 1;
                images.push(Image::parse(row, platform));
            }
        } else if matches!(row[0], 0x90 | 0x91) {
            platform = row[1];
            left = le16(row, 2);
        } else if row[0] != 0x44 {
            break;
        }
    }
    images
}

/// List the images of the catalog.
pub(in super::super) fn read_boot(ix: &mut Index<'_>, whole: Span) -> Result<(), ArchiveError> {
    let area = catalog(ix, whole)?.ok_or_else(|| bad("missing El Torito boot catalog"))?;
    let b = ix.read(area)?;
    if !valid(&b[..ENTRY]) {
        return Err(bad("wrong checksum of the El Torito boot catalog"));
    }
    let images = images(&b);
    let places: Vec<u64> = images.iter().map(|image| image.at).collect();
    let mut known: Vec<Option<(String, u64)>> = vec![None; images.len()];
    for source in 0..3 {
        let listed = match source {
            0 => iso::read(
                ix,
                whole,
                ix.disc_sector().unwrap_or(0),
                &mut Twins::default(),
            ),
            1 => ix
                .read(whole.part(0, 512)?)
                .and_then(|head| gpt::read(ix, whole, &head, true)),
            _ => ix
                .read(whole.part(0, 512)?)
                .and_then(|head| mbr::read_hybrid(ix, whole, &head)),
        };
        match listed {
            // Without a tree or a table, the catalog says what is known.
            Ok(()) | Err(ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_)) => {}
            Err(error) => return Err(error),
        }
        for (known, found) in known.iter_mut().zip(ix.take_files_at(&places)) {
            if known.is_none() {
                *known =
                    found.map(|(name, len)| (if source == 0 { name } else { String::new() }, len));
            }
        }
    }
    ix.fact("Boot images", images.len().to_string());
    let mut cut = 0;
    for (n, (image, known)) in images.iter().zip(known).enumerate() {
        let (emulation, fixed) = image.emulation();
        let left = whole.len.saturating_sub(image.at);
        let mut size = fixed.or(known.as_ref().map(|(_, len)| *len));
        if size.is_none()
            && let Ok(first) = whole.part(image.at, 512)
        {
            size = fat::volume_size(&ix.read(first)?);
        }
        let len = match size {
            Some(size) => size,
            None => (image.sectors.max(1) * 512).min(left),
        };
        let mut details = vec![
            FormatDetail::new("Platform", image.platform().into()),
            FormatDetail::new("Starts", if image.starts { "Yes" } else { "No" }.into()),
            FormatDetail::new("Emulation", emulation.into()),
            FormatDetail::new("Load segment", format!("0x{:04X}", image.segment)),
            FormatDetail::new("Loaded bytes", (image.sectors * 512).to_string()),
            FormatDetail::new("Byte offset", image.at.to_string()),
        ];
        match known {
            Some((name, _)) if !name.is_empty() => details.push(FormatDetail::new("File", name)),
            None if size.is_none() => {
                ix.note(format!(
                    "Nothing on the disc says how long boot image {} is. ArcForge shows the part that a computer loads.",
                    n + 1
                ));
            }
            _ => {}
        }
        let path = format!("Boot image {} - {}.img", n + 1, image.platform());
        let data = match whole.part(image.at, len) {
            Ok(span) if left != 0 => Piece::Source(span),
            _ => {
                cut += 1;
                Piece::NotRead {
                    reason: "The image ends before the end of this boot image.".into(),
                    size: Some(len),
                    damaged: true,
                }
            }
        };
        ix.add(path, b"", image.at, vec![data], details)?;
    }
    if cut != 0 {
        ix.damaged(format!(
            "The image ends before the data of {cut} boot {}.",
            if cut == 1 { "image" } else { "images" }
        ));
    }
    Ok(())
}
