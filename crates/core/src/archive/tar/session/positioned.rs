//! Direct reads of contiguous members of a raw TAR. Compressed streams
//! and sparse maps require their own decoders.

use std::sync::Arc;
use std::time::Instant;

use super::{
    AheadHeaders, ArchiveError, ArchiveLimits, CancellationToken, EntryId, FileInput, ReadBudget,
    TarSession,
};
use crate::archive::{EntryPreviewRange, preview_range::RangeReader, source::SourceWindow};

#[derive(Debug)]
struct RawTarRange {
    session: Arc<TarSession>,
    payload: SourceWindow,
}

fn budget(limits: &ArchiveLimits, cancel: &CancellationToken) -> ReadBudget {
    ReadBudget {
        max_read: limits.max_read_bytes,
        read_limit: "positioned TAR input bytes".into(),
        deadline: limits.deadline(Instant::now()),
        time_limit: "positioned TAR read time".into(),
        cancel: cancel.clone(),
        memory: limits.decoder_memory,
        recorded_size: None,
    }
}

pub(super) fn open(
    session: Arc<TarSession>,
    entry: EntryId,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<Option<EntryPreviewRange>, ArchiveError> {
    if session.outer.is_some() {
        return Ok(None);
    }
    let Some(member) = session.content_member(entry)? else {
        return Ok(None);
    };
    if member.sparse.is_some() || member.size != member.stored_size {
        return Ok(None);
    }
    let payload = SourceWindow::new(member.content_offset(), member.size)?;
    if payload.end() > session.stamp.length {
        return Err(ArchiveError::SourceChanged);
    }
    // Stop read-ahead at the first content byte, even on huge members.
    let mut reader = session.reader(budget(limits, cancel))?;
    reader.seek_member(
        &session,
        &member,
        payload.start(),
        &mut AheadHeaders::default(),
        &mut |_| {},
    )?;
    session.reopen()?;
    drop(member);
    Ok(Some(EntryPreviewRange::new(
        entry,
        payload.len(),
        RawTarRange { session, payload },
    )))
}

impl RangeReader for RawTarRange {
    fn read_at(
        &self,
        offset: u64,
        bytes: &mut [u8],
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        let file = self.session.reopen()?;
        if !bytes.is_empty() {
            let window = self.payload.narrow(offset, bytes.len() as u64)?;
            let mut input =
                FileInput::new(file, self.session.stamp.length, budget(limits, cancel))?;
            input.read_exact_at(window.start(), bytes)?;
            self.session.reopen()?;
        }
        Ok(())
    }
}
