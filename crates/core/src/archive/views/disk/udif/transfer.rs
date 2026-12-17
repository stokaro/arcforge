//! Stream one checked chunk at a time. Nested reads retain the allocated
//! sectors in a compact private copy. The same run map recreates gaps on
//! demand without seeking to, allocating or writing their logical length.
use super::{ArchiveError, Codec, Image, Run, Span, bad};
use crate::archive::source::{ImageOrigin, OpenRequest, ReadSource, SourceIdentity, SpoolWriter};
use crate::archive::{
    CancellationToken, DecoderMemory, StreamLimits, backends,
    derived::Output,
    stream::{DecodeBudget, decode},
};
use crc32fast::Hasher;
use std::io::Write;
use std::sync::Arc;
use std::time::Instant;

const BUFFER: usize = 32768;

struct Transfer<'a> {
    source: &'a dyn ReadSource,
    cancel: &'a CancellationToken,
    deadline: Option<Instant>,
    read: &'a mut u64,
    /// Output held in the chunk buffer, not yet charged by the spool.
    pending: u64,
    physical: Hasher,
    logical: Hasher,
}

/// The CRC-32 state of `len` zero bytes, a multiple of 512, without
/// hashing them one by one.
fn zeros(len: u64) -> Hasher {
    let mut out = Hasher::new();
    let mut unit = Hasher::new();
    unit.update(&[0; 512]);
    let mut sectors = len / 512;
    while sectors > 0 {
        if sectors & 1 == 1 {
            out.combine(&unit);
        }
        let twice = unit.clone();
        unit.combine(&twice);
        sectors >>= 1;
    }
    out
}

impl Transfer<'_> {
    fn send_zeros(
        &mut self,
        mut left: u64,
        buf: &mut [u8; BUFFER],
        send: &mut impl FnMut(&[u8]) -> Result<(), ArchiveError>,
    ) -> Result<(), ArchiveError> {
        buf.fill(0);
        while left != 0 {
            self.check()?;
            let n = left.min(BUFFER as u64);
            send(&buf[..n as usize])?;
            left -= n;
        }
        Ok(())
    }

    fn check(&self) -> Result<(), ArchiveError> {
        self.cancel.check()?;
        if self.deadline.is_some_and(|d| Instant::now() >= d) {
            return Err(ArchiveError::LimitExceeded("DMG decode time".into()));
        }
        Ok(())
    }
    fn fill(&mut self, mut at: u64, mut bytes: &mut [u8]) -> Result<(), ArchiveError> {
        while !bytes.is_empty() {
            self.check()?;
            let count = bytes.len().min(BUFFER);
            let n = self.source.read_at(at, &mut bytes[..count])?;
            if n == 0 || n > count {
                return Err(bad("short DMG chunk"));
            }
            *self.read += self.source.stored_bytes(at, n as u64);
            self.physical.update(&bytes[..n]);
            bytes = &mut bytes[n..];
            at += n as u64;
        }
        Ok(())
    }
    fn inflate(&mut self, codec: Codec, area: Span, length: u64) -> Result<Vec<u8>, ArchiveError> {
        let mut input = vec![0; area.len as usize];
        self.fill(area.at, &mut input)?;
        let mut out = Vec::with_capacity(length as usize);
        self.check()?;
        if let Some(format) = codec.stream() {
            backends::require_stream(format)?;
            let limits = DecodeBudget {
                max_input: area.len,
                input_limit: "DMG compressed length",
                max_output: length,
                output_limit: "DMG chunk size",
                time_limit: "DMG decode time",
                cancel: self.cancel,
                deadline: self.deadline,
                memory: DecoderMemory::Allowed(codec.workspace(length)),
                recorded_size: Some(length),
            };
            let result = decode(
                format,
                &mut input.as_slice(),
                &mut out,
                &limits,
                &mut |_| {},
            );
            // A checksum can fail after the decoder filled the buffer.
            self.pending = out.len() as u64;
            let result = result?;
            if result.input_bytes != area.len || result.members != 1 {
                return Err(bad("invalid DMG compressed length"));
            }
        } else {
            if let Some(reason) = backends::codec_failure_here("lzfse") {
                return Err(ArchiveError::ProviderUnavailable {
                    provider: super::super::PROVIDER.into(),
                    reason,
                });
            }
            // The one-shot decoder does not report partial output on error.
            // Charge the whole reserved chunk if it fails.
            self.pending = length;
            out.resize(length as usize, 0);
            crate::archive::package::lzfse_block(&input, &mut out)?;
        }
        self.check()?;
        if out.len() as u64 != length {
            return Err(bad("invalid DMG chunk size"));
        }
        Ok(out)
    }

    fn transfer(
        &mut self,
        image: &Image,
        compact: bool,
        mut send: impl FnMut(&[u8]) -> Result<(), ArchiveError>,
    ) -> Result<(), ArchiveError> {
        let mut buf = [0; BUFFER];
        for run in &image.runs {
            self.check()?;
            match *run {
                Run::Data {
                    area,
                    codec: Codec::Stored,
                    ..
                } => {
                    let mut at = area.at;
                    while at < area.end() {
                        let n = (area.end() - at).min(BUFFER as u64) as usize;
                        self.fill(at, &mut buf[..n])?;
                        self.logical.update(&buf[..n]);
                        send(&buf[..n])?;
                        at += n as u64;
                    }
                }
                Run::Data {
                    area,
                    length,
                    codec,
                } => {
                    let bytes = self.inflate(codec, area, length)?;
                    for chunk in bytes.chunks(BUFFER) {
                        self.check()?;
                        self.logical.update(chunk);
                        send(chunk)?;
                        self.pending -= chunk.len() as u64;
                    }
                }
                Run::Skip(left, true) => {
                    self.logical.combine(&zeros(left));
                    if !compact {
                        self.send_zeros(left, &mut buf, &mut send)?;
                    }
                }
                Run::Skip(left, false) if !compact => {
                    self.send_zeros(left, &mut buf, &mut send)?;
                }
                Run::Skip(..) => {}
                Run::End(crc) => {
                    if std::mem::take(&mut self.logical).finalize() != crc {
                        return Err(bad("DMG block checksum mismatch"));
                    }
                }
            }
        }
        let physical = std::mem::take(&mut self.physical).finalize();
        if image.checksum.is_some_and(|crc| crc != physical) {
            return Err(bad("DMG data fork checksum mismatch"));
        }
        self.check()?;
        self.source.check_unchanged()
    }
}

impl Codec {
    fn workspace(self, length: u64) -> u64 {
        match self {
            Self::Stored => 0,
            Self::Zlib | Self::Lzfse => 1 << 20,
            Self::Bzip => 6 << 20,
            Self::Xz => length.max(4096) * 2 + (1 << 20),
        }
    }
}

impl Image {
    pub fn working_memory(&self) -> u64 {
        BUFFER as u64
            + self
                .runs
                .iter()
                .filter_map(|r| match *r {
                    Run::Data {
                        codec: Codec::Stored,
                        ..
                    } => None,
                    Run::Data {
                        area,
                        length,
                        codec,
                    } => Some(length + area.len + codec.workspace(length)),
                    _ => None,
                })
                .max()
                .unwrap_or(0)
    }
    pub fn copy(
        &self,
        source: &dyn ReadSource,
        limits: &StreamLimits,
        read: &mut u64,
        out: &mut Output<'_>,
    ) -> Result<(), ArchiveError> {
        limits.decoder_memory.check(self.working_memory())?;
        let mut transfer = Transfer {
            source,
            cancel: out.cancel,
            deadline: out.deadline,
            read,
            pending: 0,
            physical: Hasher::new(),
            logical: Hasher::new(),
        };
        transfer.transfer(self, false, |bytes| out.send(bytes, 0))
    }

    pub fn child(
        &self,
        parent: &Arc<dyn ReadSource>,
        identity: &SourceIdentity,
        origin: Arc<ImageOrigin>,
        request: &OpenRequest<'_>,
    ) -> Result<Arc<dyn ReadSource>, ArchiveError> {
        let budget = request.budget;
        budget.check()?;
        let needed = parent.stored_bytes(0, self.stored);
        if needed > budget.remaining_read() || self.compact.stored > budget.remaining_decoded() {
            return Err(ArchiveError::LimitExceeded("DMG traversal bytes".into()));
        }
        let memory = self.working_memory();
        request
            .copy_memory
            .unwrap_or(request.limits.decoder_memory)
            .check(memory)?;
        let _held = budget.reserve_memory(memory)?;
        let mut spool = SpoolWriter::create(
            budget,
            "Allocated sectors",
            Some(self.compact.stored),
            request.spool_limit(),
        )?
        .with_progress(&request.progress);
        let mut read = 0;
        let mut transfer = Transfer {
            source: parent.as_ref(),
            cancel: budget.cancellation(),
            deadline: Instant::now().checked_add(budget.remaining_time()),
            read: &mut read,
            pending: 0,
            physical: Hasher::new(),
            logical: Hasher::new(),
        };
        let result = transfer.transfer(self, true, |bytes| Ok(spool.write_all(bytes)?));
        let discarded = transfer.pending;
        budget.charge_read(read)?;
        if discarded != 0 {
            budget.charge_decoded(discarded)?;
        }
        result?;
        budget.check()?;
        let data = spool.finish(identity.clone(), Some(Arc::clone(parent)))?;
        Ok(self.compact.source(Arc::new(data), identity, origin))
    }
}
