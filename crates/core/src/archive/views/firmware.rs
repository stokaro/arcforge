//! UEFI PI volume and firmware file system data, inspected as inert bytes.
//! The header determines the file system, erase polarity, and file bounds.
mod sections;

use super::super::{ArchiveError, FormatDetail};
use super::index::{Index, Piece, Span};
use std::sync::Arc;

const FFS2: [u8; 16] = [
    0x78, 0xe5, 0x8c, 0x8c, 0x3d, 0x8a, 0x1c, 0x4f, 0x99, 0x35, 0x89, 0x61, 0x85, 0xc3, 0x2d, 0xd3,
];
const FFS3: [u8; 16] = [
    0x7a, 0xc0, 0x73, 0x54, 0xcb, 0x3d, 0xca, 0x4d, 0xbd, 0x6f, 0x1e, 0x96, 0x89, 0xe7, 0x34, 0x9a,
];
const MAX_VOLUME: u64 = 64 << 20;

fn invalid(why: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("Invalid UEFI file: {why}"))
}

fn word(b: &[u8]) -> usize {
    u16::from_le_bytes([b[0], b[1]]) as usize
}
fn size(b: &[u8]) -> usize {
    u32::from_le_bytes([b[0], b[1], b[2], 0]) as usize
}
fn dword(b: &[u8]) -> u32 {
    u32::from_le_bytes(b[..4].try_into().unwrap())
}
fn wide(b: &[u8]) -> u64 {
    u64::from_le_bytes(b[..8].try_into().unwrap())
}
fn sum(b: &[u8]) -> u8 {
    b.iter().copied().fold(0, u8::wrapping_add)
}
fn volume(b: &[u8]) -> bool {
    b.get(40..44) == Some(b"_FVH") && (b[16..32] == FFS2 || b[16..32] == FFS3)
}

fn header_ok(b: &[u8]) -> bool {
    sum(b).wrapping_sub(b[17]).wrapping_sub(b[23]) == 0
}

pub(super) fn recognizes(prefix: &[u8]) -> bool {
    if volume(prefix) {
        return true;
    }
    // A standalone small FFS has no magic. Require a complete, plausible
    // PI file header, including the checksum, before claiming the input.
    prefix.len() >= 24
        && matches!(prefix[23], 7 | 0xf8)
        && prefix[19] & 0x81 == 0
        && matches!(prefix[18], 1..=0xf)
        && size(&prefix[20..]) >= 24
        && header_ok(&prefix[..24])
        && (prefix[19] & 0x40 != 0 || prefix[17] == 0xaa)
}

fn guid(b: &[u8]) -> String {
    format!(
        "{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        dword(b),
        word(&b[4..]),
        word(&b[6..]),
        b[8],
        b[9],
        b[10],
        b[11],
        b[12],
        b[13],
        b[14],
        b[15]
    )
}

struct Layout {
    start: usize,
    erased: u8,
    large: bool,
    single: bool,
}

fn layout(b: &[u8]) -> Result<Layout, ArchiveError> {
    if !volume(b) {
        return Ok(Layout {
            start: 0,
            erased: if b[23] == 7 { 0 } else { 0xff },
            large: false,
            single: true,
        });
    }
    if b.len() < 72 || wide(&b[32..]) != b.len() as u64 {
        return Err(invalid("volume length"));
    }
    if b[55] != 2 {
        return Err(ArchiveError::Unsupported(format!(
            "UEFI volume revision {}",
            b[55]
        )));
    }
    let h = word(&b[48..]);
    if h < 72 || h > b.len() || !h.is_multiple_of(2) {
        return Err(invalid("volume header length"));
    }
    if b[..h]
        .as_chunks::<2>()
        .0
        .iter()
        .fold(0u16, |n, w| n.wrapping_add(word(w) as u16))
        != 0
    {
        return Err(invalid("volume checksum"));
    }
    if word(&b[52..]) != 0 {
        return Err(ArchiveError::Unsupported(
            "Extended UEFI volume headers are not supported".into(),
        ));
    }
    let mut total = 0u64;
    let mut end = false;
    for pair in b[56..h].as_chunks::<8>().0 {
        let n = u64::from(dword(pair));
        let len = u64::from(dword(&pair[4..]));
        if n == 0 && len == 0 {
            end = true;
            break;
        }
        if n == 0 || len == 0 {
            return Err(invalid("empty block run"));
        }
        total = total
            .checked_add(n * len)
            .ok_or_else(|| invalid("block map overflow"))?;
    }
    if !end || total != b.len() as u64 {
        return Err(invalid("volume block map"));
    }
    let erased = if dword(&b[44..]) & 0x800 != 0 {
        0xff
    } else {
        0
    };
    Ok(Layout {
        start: h.next_multiple_of(8),
        erased,
        large: b[16..32] == FFS3,
        single: false,
    })
}

/// The original file and decoded buffers have disjoint address spaces.
/// For a decoded section, keep the physical parent offset for Info.
#[derive(Clone, Copy)]
struct Region<'a> {
    buf: &'a Arc<Vec<u8>>,
    at: usize,
    len: usize,
    parent: Option<usize>,
}
impl<'a> Region<'a> {
    fn whole(buf: &'a Arc<Vec<u8>>, parent: Option<usize>) -> Self {
        Self {
            buf,
            at: 0,
            len: buf.len(),
            parent,
        }
    }
    fn part(self, at: usize, len: usize) -> Result<Self, ArchiveError> {
        if at > self.len || len > self.len - at {
            return Err(invalid("range outside parent"));
        }
        Ok(Self {
            at: self.at + at,
            len,
            ..self
        })
    }
    fn bytes(self) -> &'a [u8] {
        &self.buf[self.at..self.at + self.len]
    }
    fn origin(self) -> usize {
        self.parent.unwrap_or(self.at)
    }
    fn publish(
        self,
        index: &mut Index<'_>,
        path: String,
        mut details: Vec<FormatDetail>,
    ) -> Result<(), ArchiveError> {
        details.push(FormatDetail::new(
            "Source offset",
            self.origin().to_string(),
        ));
        let action = if self.parent.is_some() {
            details.push(FormatDetail::new(
                "Offset after decoding",
                self.at.to_string(),
            ));
            "LZMA decoded section"
        } else {
            "Original bytes"
        };
        details.push(FormatDetail::new("Transformation", action.into()));
        let piece = if self.parent.is_none() {
            Piece::Source(Span {
                at: self.at as u64,
                len: self.len as u64,
            })
        } else {
            Piece::Shared(Arc::clone(self.buf), self.at..self.at + self.len)
        };
        index.add(
            path.clone(),
            path.as_bytes(),
            self.origin() as u64,
            vec![piece],
            details,
        )?;
        Ok(())
    }
}

fn file(
    index: &Index<'_>,
    tail: Region<'_>,
    layout: &Layout,
) -> Result<(usize, usize), ArchiveError> {
    let b = tail.bytes();
    if b.len() < 24 {
        return Err(invalid("truncated file header"));
    }
    let large = b[19] & 1 != 0;
    let h = if large { 32 } else { 24 };
    let size24 = size(&b[20..]);
    let len = if large {
        if !layout.large || b.len() < h || size24 != 0 {
            return Err(invalid("unexpected large file header"));
        }
        let n = wide(&b[24..]);
        if n <= 0xffffff || n > b.len() as u64 {
            return Err(invalid("extended file length"));
        }
        n as usize
    } else {
        size24
    };
    if len < h || len > b.len() {
        return Err(invalid("file length"));
    }
    if (b[23] ^ layout.erased) != 7 {
        return Err(invalid("file state is not data-valid"));
    }
    if !header_ok(&b[..h]) {
        return Err(invalid("file header checksum"));
    }
    if b[19] & 0x80 != 0 {
        return Err(invalid("reserved file attribute"));
    }
    let value = (b[19] >> 3) & 7;
    let align = if b[19] & 2 == 0 {
        [1, 16, 128, 512, 1024, 4096, 32768, 65536][value as usize]
    } else {
        1 << (17 + value)
    };
    if !layout.single && !(tail.at + h).is_multiple_of(align) {
        return Err(invalid("file data alignment"));
    }
    if b[19] & 0x40 != 0 {
        let mut check = b[17];
        for chunk in b[h..len].chunks(32768) {
            index.check()?;
            check = check.wrapping_add(sum(chunk));
        }
        if check != 0 {
            return Err(invalid("file data checksum"));
        }
    } else if b[17] != 0xaa {
        return Err(invalid("fixed file checksum"));
    }
    Ok((len, h))
}

pub(super) fn read(index: &mut Index<'_>, span: Span, head: &[u8]) -> Result<(), ArchiveError> {
    if span.len > MAX_VOLUME {
        return Err(ArchiveError::Unsupported(
            "UEFI inspection supports volumes and files through 64 MiB".into(),
        ));
    }
    let bytes = Arc::new(index.read(span)?);
    if !bytes.starts_with(head) {
        return Err(ArchiveError::SourceChanged);
    }
    index.retain(span.len)?;
    let layout = layout(&bytes)?;
    let whole = Region::whole(&bytes, None);
    if !layout.single {
        index.fact("File system", if layout.large { "FFS3" } else { "FFS2" });
        whole
            .part(0, layout.start)?
            .publish(index, "Volume header.bin".into(), vec![])?;
    } else {
        index.fact("File system", "Standalone FFS");
    }
    let mut ids = std::collections::BTreeSet::new();
    let mut at = layout.start;
    let mut number = 0;
    let mut children = sections::Sections::new(index);
    while at < bytes.len() {
        index.check()?;
        let remaining = &bytes[at..];
        if !layout.single
            && remaining[..remaining.len().min(24)]
                .iter()
                .all(|&b| b == layout.erased)
        {
            for block in remaining.chunks(32768) {
                index.check()?;
                if !block.iter().all(|&b| b == layout.erased) {
                    return Err(invalid("data after free space"));
                }
            }
            break;
        }
        let tail = whole.part(at, remaining.len())?;
        let (len, h) = file(index, tail, &layout)?;
        if layout.single && len != remaining.len() {
            return Err(invalid("standalone file length"));
        }
        let ty = remaining[18];
        // PI permits repeated file names only for alignment padding.
        if ty != 0xf0 {
            index.retain(64)?;
            if !ids.insert(&remaining[..16]) {
                return Err(invalid("duplicate file GUID"));
            }
        }
        number += 1;
        let root = format!("Files/{number:03}");
        let record = whole.part(at, len)?;
        record.publish(
            index,
            format!("{root}/File.ffs"),
            vec![
                FormatDetail::new("File GUID", guid(remaining)),
                FormatDetail::new("File type", format!("0x{ty:02X}")),
                FormatDetail::new(
                    "File checksum",
                    if remaining[19] & 0x40 == 0 {
                        "Omitted"
                    } else {
                        "Matches"
                    }
                    .into(),
                ),
            ],
        )?;
        let data = record.part(h, len - h)?;
        match ty {
            1 => data.publish(index, format!("{root}/Data.bin"), vec![])?,
            2..=0xf => children.list(index, data, &format!("{root}/Sections"), 0, layout.large)?,
            0xf0 => {}
            _ => index.warnings.push(format!(
                "UEFI file type 0x{ty:02X} is available only as an original file."
            )),
        }
        let next = at + len;
        at = next.next_multiple_of(8).min(bytes.len());
        if bytes[next..at].iter().any(|&b| b != layout.erased) {
            return Err(invalid("file alignment padding"));
        }
    }
    index.fact("Files", number.to_string());
    Ok(())
}
