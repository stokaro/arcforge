//! What HFS+ and APFS share: a fork as runs of image bytes, extended
//! attribute values, Apple file compression (decmpfs), and the AppleDouble
//! member `._name` that carries what macOS keeps outside a file's data.
use super::super::index::{Index, Piece, Span, bad};
use super::packed::{Block, Codec};
use super::{be32, filesystem};
use crate::archive::{ArchiveError, FormatDetail, apple_double};

/// `UF_COMPRESSED`: the file's data is in its decmpfs attribute or in
/// chunks in its resource fork.
pub(super) const COMPRESSED: u32 = 0x20;
pub(super) const DECMPFS: &str = "com.apple.decmpfs";

#[derive(Clone, Copy, Debug)]
pub(super) enum Run {
    Data(Span),
    /// Bytes never written, which read as zeros.
    Hole(u64),
}

impl Run {
    fn len(self) -> u64 {
        match self {
            Self::Data(span) => span.len,
            Self::Hole(len) => len,
        }
    }
}

/// A fork or stream as its runs in order. The last may end past its size.
#[derive(Clone, Debug, Default)]
pub(super) struct Fork {
    pub size: u64,
    runs: Vec<Run>,
}

impl Fork {
    pub fn new(size: u64, runs: Vec<Run>) -> Result<Self, ArchiveError> {
        let total = runs
            .iter()
            .try_fold(0u64, |sum, run| sum.checked_add(run.len()));
        if total.is_none_or(|total| total < size) {
            return Err(bad("fork shorter than its size"));
        }
        Ok(Self { size, runs })
    }

    fn runs(&self, start: u64, len: u64) -> Result<Vec<Run>, ArchiveError> {
        if start.checked_add(len).is_none_or(|end| end > self.size) {
            return Err(bad("range outside its fork"));
        }
        let mut out = Vec::new();
        let (mut skip, mut left) = (start, len);
        for &run in &self.runs {
            if left == 0 {
                break;
            }
            if skip >= run.len() {
                skip -= run.len();
                continue;
            }
            let n = (run.len() - skip).min(left);
            out.push(match run {
                Run::Data(span) => Run::Data(span.part(skip, n)?),
                Run::Hole(_) => Run::Hole(n),
            });
            left -= n;
            skip = 0;
        }
        Ok(out)
    }

    /// The image spans that hold bytes `start..start + len` of the fork.
    pub fn spans(&self, start: u64, len: u64) -> Result<Vec<Span>, ArchiveError> {
        self.runs(start, len)?
            .into_iter()
            .map(|run| match run {
                Run::Data(span) => Ok(span),
                Run::Hole(_) => Err(bad("metadata in a sparse range")),
            })
            .collect()
    }

    pub fn pieces(&self) -> Result<Vec<Piece>, ArchiveError> {
        Ok(self
            .runs(0, self.size)?
            .into_iter()
            .map(|run| match run {
                Run::Data(span) => Piece::Source(span),
                Run::Hole(len) => Piece::Zero(len),
            })
            .collect())
    }

    pub fn read(&self, ix: &mut Index<'_>, start: u64, len: u64) -> Result<Vec<u8>, ArchiveError> {
        let mut data = Vec::new();
        for span in self.spans(start, len)? {
            data.extend_from_slice(&ix.read(span)?);
        }
        Ok(data)
    }
}

/// An extended attribute's value: kept with its record, with the image
/// spans that hold it there, or in a fork of its own.
pub(super) enum Value {
    Inline(Vec<u8>, Vec<Span>),
    Fork(Fork),
}

impl Value {
    pub fn len(&self) -> u64 {
        match self {
            Self::Inline(bytes, _) => bytes.len() as u64,
            Self::Fork(fork) => fork.size,
        }
    }

    /// The value as a fork, wherever it is kept.
    pub fn fork(&self) -> Result<Fork, ArchiveError> {
        match self {
            Self::Inline(bytes, place) => Fork::new(
                bytes.len() as u64,
                place.iter().copied().map(Run::Data).collect(),
            ),
            Self::Fork(fork) => Ok(fork.clone()),
        }
    }
}

/// The offset of the first stored byte of an entry, for its order on disk.
pub(super) fn first_byte(pieces: &[Piece]) -> u64 {
    pieces
        .iter()
        .find_map(|piece| match piece {
            Piece::Source(span) => Some(span.at),
            Piece::Packed(block) => Some(block.source.at),
            _ => None,
        })
        .unwrap_or(0)
}

/// What macOS keeps outside a file's data.
pub(super) struct Extras<'a> {
    pub finder_info: [u8; 32],
    pub resource: Option<&'a Fork>,
    pub attributes: &'a [(String, Value)],
}

/// Add the AppleDouble member `._name` in `parent` when `extras` hold
/// anything: Finder info, a resource fork or extended attributes.
pub(super) fn metadata(
    ix: &mut Index<'_>,
    parent: &str,
    name: &str,
    raw: &[u8],
    extras: Extras<'_>,
) -> Result<(), ArchiveError> {
    let Extras {
        finder_info,
        resource,
        attributes,
    } = extras;
    let fork = resource.filter(|fork| fork.size > 0);
    let kept: Vec<&(String, Value)> = attributes
        .iter()
        .filter(|(name, _)| {
            name != DECMPFS
                && name != apple_double::FINDER_INFO_NAME
                && name != apple_double::RESOURCE_FORK_NAME
                && !name.starts_with("com.apple.system.")
        })
        .collect();
    if finder_info == [0; 32] && fork.is_none() && kept.is_empty() {
        return Ok(());
    }
    let sizes: Vec<(&str, u64)> = kept.iter().map(|(n, v)| (n.as_str(), v.len())).collect();
    let size = fork.map_or(0, |f| f.size);
    let path = filesystem::unix_path(parent, &format!("._{name}"))?;
    let header = match apple_double::layout(finder_info, &sizes, size) {
        Ok(header) => header,
        Err(reason) => {
            // The forks have already been checked. Only the synthesized
            // sidecar is outside the format's limits, not the data fork.
            ix.add(
                path,
                raw,
                0,
                vec![Piece::NotRead {
                    reason: format!("AppleDouble metadata was not read. {reason}"),
                    size: None,
                    damaged: false,
                }],
                Vec::new(),
            )?;
            return Ok(());
        }
    };
    let mut pieces = vec![Piece::Ready(header)];
    for (_, value) in &kept {
        match value {
            Value::Inline(bytes, _) => pieces.push(Piece::Ready(bytes.clone())),
            Value::Fork(fork) => pieces.extend(fork.pieces()?),
        }
    }
    if let Some(fork) = fork {
        pieces.extend(fork.pieces()?);
    }
    let mut holds = Vec::new();
    if finder_info != [0; 32] {
        holds.push("Finder info".to_owned());
    }
    if size > 0 {
        holds.push(format!("a {size}-byte resource fork"));
    }
    if !kept.is_empty() {
        holds.push(format!("{} extended attributes", kept.len()));
    }
    ix.add(
        path,
        raw,
        0,
        pieces,
        vec![FormatDetail::new(
            "Mac metadata",
            format!("The {} of {name}, as AppleDouble.", holds.join(", ")),
        )],
    )?;
    Ok(())
}

/// A file with Apple file compression: its `com.apple.decmpfs`
/// attribute names the method and size and holds small data; larger
/// data is in 64 KiB chunks in the resource fork.
pub(super) fn decompressed(
    ix: &mut Index<'_>,
    path: &str,
    attributes: &[(String, Value)],
    resource: Option<&Fork>,
) -> Result<Vec<Piece>, ArchiveError> {
    const CHUNK: u64 = 1 << 16;
    let (header, place) = match attributes.iter().find(|(name, _)| name == DECMPFS) {
        Some((_, Value::Inline(bytes, place))) => (bytes.clone(), place.clone()),
        Some((_, Value::Fork(fork))) if fork.size <= 1 << 20 => {
            (fork.read(ix, 0, fork.size)?, fork.spans(0, fork.size)?)
        }
        _ => return Err(bad("compressed file without its decmpfs attribute")),
    };
    if header.len() < 16 || &header[..4] != b"fpmc" {
        return Err(bad("invalid decmpfs header"));
    }
    let method = u32::from_le_bytes(header[4..8].try_into().expect("four bytes"));
    let size = u64::from_le_bytes(header[8..16].try_into().expect("eight bytes"));
    let codec = match method {
        3 | 4 => Codec::AppleZlib,
        7 | 8 => Codec::AppleLzvn,
        11 | 12 => Codec::AppleLzfse,
        _ => {
            return Ok(vec![Piece::NotRead {
                reason: format!("ArcForge cannot read Apple file compression type {method}."),
                size: Some(size),
                damaged: false,
            }]);
        }
    };
    if size == 0 {
        return Ok(Vec::new());
    }
    let block = |span: Span, decoded: u64| {
        Block::coded(codec, span, decoded, 0, decoded).map(Piece::Packed)
    };
    if matches!(method, 3 | 7 | 11) {
        // The data follows the header in the attribute.
        let data = &header[16..];
        let spans = cut(&place, 16, data.len() as u64)?;
        let stored = match codec {
            Codec::AppleZlib => data.first().is_some_and(|b| b & 0x0f == 0x0f),
            Codec::AppleLzvn => data.first() == Some(&6),
            _ => false,
        };
        if stored {
            if data.len() as u64 - 1 != size {
                return Err(bad("wrong decmpfs stored length"));
            }
            return Ok(cut(&spans, 1, size)?
                .into_iter()
                .map(Piece::Source)
                .collect());
        }
        return match spans.as_slice() {
            [span] if size <= CHUNK * 16 => Ok(vec![block(*span, size)?]),
            _ => Err(ArchiveError::Unsupported(format!(
                "{path} keeps its compressed data in an unusual place, which ArcForge does not read."
            ))),
        };
    }
    let fork = resource.ok_or_else(|| bad("compressed file without its resource fork"))?;
    let count = size.div_ceil(CHUNK);
    ix.check_count(0)?;
    let chunks: Vec<(u64, u64)> = if method == 4 {
        // A resource map: chunk offsets count from 4 bytes past the
        // start of its data.
        let head = fork.read(ix, 0, 16)?;
        let base = be32(&head, 0) + 4;
        let table = fork.read(ix, base, 4 + 8 * count)?;
        if u64::from(u32::from_le_bytes(
            table[..4].try_into().expect("four bytes"),
        )) != count
        {
            return Err(bad("decmpfs chunk count disagrees with the size"));
        }
        table[4..]
            .as_chunks::<8>()
            .0
            .iter()
            .map(|e| {
                let at = u32::from_le_bytes(e[..4].try_into().expect("four bytes"));
                let len = u32::from_le_bytes(e[4..].try_into().expect("four bytes"));
                (base + u64::from(at), u64::from(len))
            })
            .collect()
    } else {
        let table = fork.read(ix, 0, 4 * (count + 1))?;
        let offsets: Vec<u64> = table
            .as_chunks::<4>()
            .0
            .iter()
            .map(|e| u64::from(u32::from_le_bytes(*e)))
            .collect();
        if offsets[0] != 4 * (count + 1) {
            return Err(bad("invalid decmpfs chunk table"));
        }
        offsets
            .windows(2)
            .map(|pair| (pair[0], pair[1].saturating_sub(pair[0])))
            .collect()
    };
    let mut pieces = Vec::with_capacity(chunks.len());
    for (i, (at, len)) in chunks.into_iter().enumerate() {
        let decoded = (size - i as u64 * CHUNK).min(CHUNK);
        if len == 0 {
            return Err(bad("empty decmpfs chunk"));
        }
        match fork.spans(at, len)?.as_slice() {
            [span] => pieces.push(block(*span, decoded)?),
            _ => {
                return Err(ArchiveError::Unsupported(format!(
                    "{path} has a compressed chunk split across two extents, which ArcForge does not read yet."
                )));
            }
        }
    }
    Ok(pieces)
}

/// The part `start..start + len` of the bytes that `spans` hold in order.
fn cut(spans: &[Span], start: u64, len: u64) -> Result<Vec<Span>, ArchiveError> {
    let mut out = Vec::new();
    let (mut skip, mut left) = (start, len);
    for span in spans {
        if left == 0 {
            break;
        }
        if skip >= span.len {
            skip -= span.len;
            continue;
        }
        let n = (span.len - skip).min(left);
        out.push(span.part(skip, n)?);
        left -= n;
        skip = 0;
    }
    if left != 0 {
        return Err(bad("range outside its HFS+ attribute"));
    }
    Ok(out)
}
