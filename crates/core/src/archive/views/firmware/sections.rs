//! A section stream starts at its own alignment origin. Every descent
//! shares the enclosing job's deadline, entry count, memory and output cap.
use super::{ArchiveError, FormatDetail, Index, Region, dword, guid, invalid, size, wide, word};
use crate::archive::{
    DecoderMemory,
    backends::require_stream,
    stream::{DecodeBudget, StreamFormat, decode},
};
use std::sync::Arc;

const LZMA_GUID: &str = "EE4E5898-3914-4259-9D6E-DC7BD79403CF";

pub(super) struct Sections {
    left: u64,
}

impl Sections {
    pub(super) fn new(index: &Index<'_>) -> Self {
        Self {
            left: index.remaining_metadata().min(super::MAX_VOLUME),
        }
    }

    pub(super) fn list(
        &mut self,
        index: &mut Index<'_>,
        area: Region<'_>,
        root: &str,
        depth: usize,
        large: bool,
    ) -> Result<(), ArchiveError> {
        if depth >= 16 {
            return Err(ArchiveError::LimitExceeded("UEFI section depth".into()));
        }
        if area.len == 0 {
            return Err(invalid("empty section stream"));
        }
        let mut at = 0;
        let mut number = 0;
        while at < area.len {
            index.check()?;
            let bytes = &area.bytes()[at..];
            if bytes.len() < 4 {
                return Err(invalid("truncated section header"));
            }
            let n = size(bytes);
            let (h, len) = if n == 0xffffff {
                if !large || bytes.len() < 8 {
                    return Err(invalid("unexpected extended section length"));
                }
                let len = dword(&bytes[4..]) as usize;
                if len < 0xffffff {
                    return Err(invalid("extended section length"));
                }
                (8, len)
            } else {
                (4, n)
            };
            if len < h || len > bytes.len() {
                return Err(invalid("section length"));
            }
            number += 1;
            let name = format!("{root}/{number:03}");
            let record = area.part(at, len)?;
            let ty = bytes[3];
            let mut details = vec![FormatDetail::new("Section type", format!("0x{ty:02X}"))];
            let body = &bytes[h..len];
            if ty == 2 {
                if body.len() < 20 {
                    return Err(invalid("truncated GUID-defined section"));
                }
                details.push(FormatDetail::new("Section GUID", guid(body)));
            }
            record.publish(index, format!("{name}/Section.bin"), details)?;
            let decoded = format!("{name}/Decoded");
            match ty {
                1=>{
                    if body.len()<5{return Err(invalid("truncated compression header"));}
                    if body[4]==0 {
                        if dword(body) as usize!=body.len()-5{return Err(invalid("uncompressed section size"));}
                        self.list(index,record.part(h+5,body.len()-5)?,&decoded,depth+1,large)?;
                    }else{
                        index.warnings.push(format!("{name} uses unsupported UEFI compression type {}. Only the original section is available.",body[4]));
                    }
                }
                2=>{
                    let offset=word(&body[16..]);
                    if !(h+20..=len).contains(&offset){return Err(invalid("GUID-defined data offset"));}
                    let id=guid(body);
                    if id==LZMA_GUID && word(&body[18..])==1{
                        let payload=&record.bytes()[offset..];
                        let result=self.lzma(index,payload)?;
                        let child=Region::whole(&result,Some(record.origin()));
                        self.list(index,child,&decoded,depth+1,large)?;
                    }else{
                        index.warnings.push(format!("{name} uses an unsupported GUID-defined format ({id}). Only the original section is available."));
                    }
                }
                0x10..=0x1c=>record.part(h,len-h)?.publish(index,format!("{name}/Data.bin"),vec![])?,
                _=>index.warnings.push(format!("{name} has unsupported UEFI section type 0x{ty:02X}. Only the original section is available.")),
            }
            let end = at + len;
            at = end.next_multiple_of(4).min(area.len);
            if area.bytes()[end..at].iter().any(|&b| b != 0) {
                return Err(invalid("section alignment padding"));
            }
        }
        Ok(())
    }

    fn lzma(
        &mut self,
        index: &mut Index<'_>,
        mut input: &[u8],
    ) -> Result<Arc<Vec<u8>>, ArchiveError> {
        if input.len() < 13 {
            return Err(invalid("LZMA section header"));
        }
        let size = wide(&input[5..]);
        let limit = || ArchiveError::LimitExceeded("UEFI decoded section bytes".into());
        self.left = self.left.checked_sub(size).ok_or_else(limit)?;
        require_stream(StreamFormat::LzmaAlone)?;
        index.check()?;
        index.retain(size)?;
        let mut output = Vec::new();
        output
            .try_reserve_exact(size as usize)
            .map_err(|_| limit())?;
        output.resize(size as usize, 0);
        let budget = DecodeBudget {
            max_input: input.len() as u64,
            max_output: size,
            recorded_size: Some(size),
            input_limit: "UEFI compressed section length",
            output_limit: "UEFI decoded section length",
            cancel: index.cancellation(),
            deadline: index.deadline(),
            time_limit: "UEFI listing time",
            memory: DecoderMemory::Allowed(index.remaining_memory()),
        };
        let report = decode(
            StreamFormat::LzmaAlone,
            &mut input,
            &mut output.as_mut_slice(),
            &budget,
            &mut |_| {},
        )
        .map_err(|error| index.decoder_error(error.into()))?;
        if report.input_bytes != budget.max_input || report.bytes != size || report.members != 1 {
            return Err(invalid("LZMA section length"));
        }
        Ok(Arc::new(output))
    }
}
