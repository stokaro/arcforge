//! The sections of a file. Some of them hold other sections, in the clear or
//! compressed, and some hold a volume.
use super::{
    ArchiveError, DEPTH, FormatDetail, From, Header, Problem, Reader, Region, apart, dword, guid,
    invalid, qword, size24, tiano, word,
};
use crate::archive::{
    DecoderMemory,
    backends::require_stream,
    stream::{DecodeBudget, StreamFormat, decode_with},
};
use std::io::Read as _;
use std::sync::Arc;

const LZMA: &str = "EE4E5898-3914-4259-9D6E-DC7BD79403CF";
const LZMA_X86: &str = "D42AE6BD-1352-4BFB-909A-CA72A6EAE889";
const BROTLI: &str = "3D532050-5CDA-4FD0-879E-0F7F630D5AFB";
const TIANO: &str = "A31280AD-481E-41B6-95E8-127F4C984779";
const CRC32: &str = "FC1BCDB0-7D31-49AA-936A-A4600D9DD083";

/// No firmware comes near this. It keeps a wrong length from asking for all of
/// the memory.
const MOST_DECODED: u64 = 1 << 30;

/// The length of the section at the start of `b` and of its header.
fn size(b: &[u8]) -> Option<(usize, usize)> {
    let (head, len) = match (size24(b, 0)?, dword(b, 4)) {
        (0xff_ffff, Some(len)) => (8, len as usize),
        (len, _) => (4, len),
    };
    (head..=b.len()).contains(&len).then_some((len, head))
}

fn is_empty(b: &[u8]) -> bool {
    b.iter().all(|byte| *byte == 0) || b.iter().all(|byte| *byte == 0xff)
}

/// What a section is.
fn purpose(kind: u8) -> &'static str {
    match kind {
        0x01 => "compressed",
        0x02 => "defined by its GUID",
        0x03 => "disposable",
        0x10 => "PE32 image",
        0x11 => "position-independent code",
        0x12 => "terse image",
        0x13 => "DXE dependencies",
        0x14 => "version",
        0x15 => "name",
        0x16 => "16-bit code",
        0x17 => "volume image",
        0x18 => "data with its own GUID",
        0x19 => "raw data",
        0x1b => "PEI dependencies",
        0x1c => "MM dependencies",
        _ => "not known",
    }
}

/// The name of a file, which is in a section of its own.
pub(super) fn title(mut data: &[u8]) -> Option<String> {
    while let Some((len, head)) = size(data) {
        if data.get(3) == Some(&0x15) {
            let units = data.get(head..len)?.as_chunks::<2>().0.iter();
            let units = units.map(|unit| u16::from_le_bytes(*unit));
            let name: String = char::decode_utf16(units.take_while(|unit| *unit != 0))
                .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
                .filter(|c| !c.is_control())
                .take(80)
                .collect();
            let name = super::super::disk::text_component(name.trim());
            return (!name.is_empty()).then_some(name);
        }
        data = data.get(len.next_multiple_of(4)..)?;
    }
    None
}

impl Reader<'_, '_> {
    /// List the sections in `area`. Only a file says that its data are
    /// sections, and there can be other data all the same: `may_be_raw`.
    pub(super) fn sections(
        &mut self,
        area: Region<'_>,
        root: &str,
        depth: u32,
        may_be_raw: bool,
    ) -> Result<(), ArchiveError> {
        let mut at = 0;
        let mut number = 0;
        while at < area.len {
            self.ix.check()?;
            let rest = area.rest(at);
            let bytes = rest.bytes();
            if bytes.len() < 4 && is_empty(bytes) {
                break;
            }
            let Some((len, head)) = size(bytes) else {
                if number != 0 && is_empty(bytes) {
                    break;
                }
                let path = format!("{root}/Rest.bin");
                let id = self.publish(rest, path.clone(), Vec::new())?;
                if number == 0 && may_be_raw {
                    let row = self.ix.row_mut(id);
                    row.warnings
                        .push("The file has data that are not sections.".into());
                } else {
                    self.damage(Some(id), &path, "the length of a section is wrong");
                }
                break;
            };
            number += 1;
            let name = format!("{root}/{number:03}");
            self.section(rest.part(0, len)?, head, &name, depth)?;
            at += len.next_multiple_of(4);
        }
        Ok(())
    }

    fn section(
        &mut self,
        record: Region<'_>,
        head: usize,
        name: &str,
        depth: u32,
    ) -> Result<(), ArchiveError> {
        let Some(&kind) = record.bytes().get(3) else {
            return Err(invalid("the section ends in its header"));
        };
        let body = record.rest(head);
        let mut details = vec![FormatDetail::new(
            "Section type",
            format!("0x{kind:02X} ({})", purpose(kind)),
        )];
        if matches!(kind, 2 | 0x18)
            && let Some(id) = guid(body.bytes())
        {
            details.push(FormatDetail::new("Section GUID", id));
        }
        let path = format!("{name}/Section.bin");
        let id = self.publish(record, path.clone(), details)?;
        if matches!(kind, 0x10..=0x19 | 0x1b | 0x1c) {
            self.publish(body, format!("{name}/Data.bin"), Vec::new())?;
        }
        let deep = depth + 1 >= DEPTH;
        if deep && matches!(kind, 1..=3 | 0x17 | 0x19) {
            let row = self.ix.row_mut(id);
            row.warnings.push(format!(
                "ArcForge reads {DEPTH} levels of sections. This one is deeper, and only its original bytes are listed."
            ));
            return Ok(());
        }
        let inside = match kind {
            // The parts are in the clear.
            3 => Ok(Some((body, None))),
            1 => apart(self.compressed(body))?,
            2 => apart(self.guided(record, head))?,
            // A maker can put a volume into raw data, too.
            0x17 | 0x19 => {
                if let Ok(header) = Header::parse(body.bytes())
                    && header.is_likely()
                {
                    self.volume(body, &header, &format!("{name}/Volume/"), depth + 1)?;
                } else if kind == 0x17 {
                    self.damage(Some(id), &path, "it has no volume");
                }
                return Ok(());
            }
            0x10..=0x1c => return Ok(()),
            _ => {
                self.count_unknown(format!("section of type 0x{kind:02X}"));
                return Ok(());
            }
        };
        let inner = format!("{name}/Decoded");
        match inside {
            Ok(None) => {
                let what = match kind {
                    1 => format!(
                        "section with compression {}",
                        body.bytes().get(4).copied().unwrap_or_default()
                    ),
                    _ => format!(
                        "section of the kind {}",
                        guid(body.bytes()).unwrap_or_default()
                    ),
                };
                self.count_unknown(what);
            }
            Ok(Some((area, None))) => self.sections(area, &inner, depth + 1, false)?,
            Ok(Some((_, Some((how, bytes))))) => {
                let area = Region::whole(&bytes, From::Decoded(how, record.origin()));
                self.sections(area, &inner, depth + 1, false)?;
            }
            Err(Problem { reason, damaged }) if damaged => {
                let reason = reason
                    .trim_start_matches("Damaged: ")
                    .trim_start_matches("Invalid UEFI file: ")
                    .trim_end_matches('.');
                self.damage(Some(id), &path, reason);
            }
            Err(problem) => self.ix.row_mut(id).warnings.push(problem.reason),
        }
        Ok(())
    }

    /// The contents of a compressed section. `None` when the kind of the
    /// compression is not known.
    fn compressed<'b>(&mut self, body: Region<'b>) -> Result<Option<Inside<'b>>, ArchiveError> {
        let bytes = body.bytes();
        let (Some(length), Some([how, packed @ ..])) = (dword(bytes, 0), bytes.get(4..)) else {
            return Err(invalid("the compressed section is too short"));
        };
        let length = u64::from(length);
        match how {
            0 => {
                if length != packed.len() as u64 {
                    return Err(invalid("the uncompressed section has another length"));
                }
                Ok(Some((body.rest(5), None)))
            }
            1 => {
                let out = self.tiano(packed, &[4, 5])?;
                if out.len() as u64 != length {
                    return Err(invalid("the decoded section has another length"));
                }
                Ok(Some((body, Some(("Tiano", out)))))
            }
            // The specification leaves the meaning to the maker. All known
            // ones use LZMA.
            2 => Ok(Some((body, Some(("LZMA", self.lzma(packed)?))))),
            _ => Ok(None),
        }
    }

    /// The contents of a section that a GUID describes. `None` when the GUID
    /// is not known and the contents need it.
    fn guided<'b>(
        &mut self,
        record: Region<'b>,
        head: usize,
    ) -> Result<Option<Inside<'b>>, ArchiveError> {
        let bytes = record.bytes();
        let fields = || {
            let id = guid(bytes.get(head..)?)?;
            Some((id, word(bytes, head + 16)?, word(bytes, head + 18)?))
        };
        let Some((id, start, attributes)) = fields() else {
            return Err(invalid("the section is too short for its GUID"));
        };
        let Some(data) = bytes.get(start..).filter(|_| start >= head + 20) else {
            return Err(invalid("the data of the section have a wrong place"));
        };
        let (how, out) = match id.as_str() {
            LZMA => ("LZMA", self.lzma(data)?),
            LZMA_X86 => ("LZMA (x86)", self.lzma_x86(data)?),
            BROTLI => ("Brotli", self.brotli(data)?),
            TIANO => ("Tiano", self.tiano(data, &[5, 4])?),
            CRC32 => {
                let stored = bytes
                    .get(head + 20..head + 24)
                    .filter(|_| start >= head + 24);
                if stored.is_none_or(|sum| crc32fast::hash(data).to_le_bytes() != sum) {
                    return Err(invalid("the CRC-32 of the section does not match"));
                }
                return Ok(Some((record.rest(start), None)));
            }
            // A signature, for example. The contents need no work.
            _ if attributes & 1 == 0 => return Ok(Some((record.rest(start), None))),
            _ => return Ok(None),
        };
        Ok(Some((record, Some((how, out)))))
    }

    /// Book a buffer for `size` decoded bytes, which the list keeps.
    fn room(&mut self, size: u64) -> Result<Vec<u8>, ArchiveError> {
        if size > MOST_DECODED {
            return Err(ArchiveError::Unsupported(
                "ArcForge decodes UEFI sections of up to 1 GiB.".into(),
            ));
        }
        if size > self.ix.remaining_metadata() {
            return Err(ArchiveError::LimitExceeded(
                "UEFI decoded section bytes".into(),
            ));
        }
        self.ix.check()?;
        self.ix.retain(size)?;
        self.ix.decoded_metadata(size)?;
        let mut output = Vec::new();
        output
            .try_reserve_exact(size as usize)
            .map_err(|_| ArchiveError::LimitExceeded("UEFI decoded section bytes".into()))?;
        output.resize(size as usize, 0);
        Ok(output)
    }

    fn stream(
        &mut self,
        format: StreamFormat,
        mut input: &[u8],
        size: u64,
    ) -> Result<Vec<u8>, ArchiveError> {
        require_stream(format)?;
        let mut output = self.room(size)?;
        let budget = DecodeBudget {
            max_input: input.len() as u64,
            max_output: size,
            recorded_size: Some(size),
            input_limit: "UEFI compressed section length",
            output_limit: "UEFI decoded section length",
            cancel: self.ix.cancellation(),
            deadline: self.ix.deadline(),
            time_limit: "UEFI listing time",
            memory: DecoderMemory::Allowed(self.ix.remaining_memory()),
        };
        let report = decode_with(
            format,
            &mut input,
            &mut output.as_mut_slice(),
            &budget,
            None,
            None,
            &mut |_| {},
        )
        .map_err(|error| self.ix.decoder_error(error.into()))?;
        if report.bytes != size {
            return Err(invalid("the decoded section has another length"));
        }
        self.trailing += u64::from(report.trailing.is_some());
        Ok(output)
    }

    fn lzma(&mut self, input: &[u8]) -> Result<Arc<Vec<u8>>, ArchiveError> {
        let Some(size) = qword(input, 5) else {
            return Err(invalid("the LZMA data are too short"));
        };
        self.stream(StreamFormat::LzmaAlone, input, size)
            .map(Arc::new)
    }

    /// LZMA after a filter that makes the jumps of x86 code easier to pack.
    fn lzma_x86(&mut self, input: &[u8]) -> Result<Arc<Vec<u8>>, ArchiveError> {
        let packed = self.lzma(input)?;
        let mut output = self.room(packed.len() as u64)?;
        lzma_rust2::filter::bcj::BcjReader::new_x86(packed.as_slice(), 0)
            .read_exact(&mut output)
            .map_err(|_| invalid("the filtered LZMA data are damaged"))?;
        self.ix.release(packed.len() as u64);
        Ok(Arc::new(output))
    }

    /// The Brotli data come after their decoded size and the memory for them.
    fn brotli(&mut self, input: &[u8]) -> Result<Arc<Vec<u8>>, ArchiveError> {
        let (Some(size), Some(packed)) = (qword(input, 0), input.get(16..)) else {
            return Err(invalid("the Brotli data are too short"));
        };
        self.stream(StreamFormat::Brotli, packed, size)
            .map(Arc::new)
    }

    /// Try the variants of the compression, which differ in one number and do
    /// not say which one they are.
    fn tiano(&mut self, input: &[u8], bits: &[u32]) -> Result<Arc<Vec<u8>>, ArchiveError> {
        let (packed, size) = tiano::sizes(input)?;
        let mut output = self.room(size as u64)?;
        for bits in bits {
            let ix = &*self.ix;
            let done = apart(tiano::decode(packed, &mut output, *bits, || ix.check()))?;
            // A wrong variant can end without an error.
            if done.is_ok() && size_is_plausible(&output) {
                return Ok(Arc::new(output));
            }
        }
        Err(invalid("the compressed data are damaged"))
    }
}

/// The contents of a section: other sections, in place or decoded.
type Inside<'a> = (Region<'a>, Option<(&'static str, Arc<Vec<u8>>)>);

fn size_is_plausible(sections: &[u8]) -> bool {
    size(sections).is_some()
}
