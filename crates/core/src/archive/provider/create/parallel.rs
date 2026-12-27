//! Verify source paths in plan order, compress independent members in a
//! bounded window, and retire headers and payloads strictly in plan order.

use std::collections::VecDeque;
use std::io::Write;

use super::compress::method_id;
use super::pool::{BUFFER_LIMIT, Pool, Ticket, charge};
use super::records::{EntryWriter, Record, Sink};
use super::{
    ArchiveError, CancellationToken, CreateCompression, CreateOptions, CreateProgress,
    EntryVerification, Instant, NewArchiveEncryption, StagedInput, StreamLimits, added,
    entry_record, io, remaining_time,
};

struct Row<'a> {
    record: Record<'a>,
    payload: Payload<'a>,
    reservation: usize,
}

enum Payload<'a> {
    Directory,
    Link(&'a str),
    Compressed(Ticket),
}

pub(super) struct Ordered<'a, S: Sink> {
    pub writer: &'a mut EntryWriter<S>,
    pub started: Instant,
    pub limits: &'a StreamLimits,
    pub cancel: &'a CancellationToken,
    pub sample: CreateProgress,
    pub progress: &'a mut dyn FnMut(CreateProgress),
}

impl<S: Sink> Ordered<'_, S> {
    pub(super) fn write(
        &mut self,
        entries: &[(&str, &StagedInput)],
        options: &CreateOptions,
        encryption: Option<&NewArchiveEncryption>,
    ) -> Result<Vec<EntryVerification>, ArchiveError> {
        let pool = match options.compression {
            CreateCompression::Deflate { level } if encryption.is_none() => {
                Pool::start(entries, level, self.limits, self.cancel)
            }
            _ => None,
        };
        let slots = pool.as_ref().map_or(0, Pool::slots);
        let mut pending = VecDeque::<Row<'_>>::with_capacity(slots);
        let mut reserved = 0;
        let mut checksums = Vec::with_capacity(entries.len());
        let mut folders = added::InputFolders::default();
        for &(name, input) in entries {
            self.check()?;
            let time = input.zip_time();
            let password = encryption.filter(|_| !input.directory).map(|p| &p.password);
            let record = entry_record(name, input, options, password, time);
            let buffering = pool
                .as_ref()
                .and_then(|workers| charge(input).map(|cost| (workers, cost)));
            let direct = !input.directory && input.link.is_none() && buffering.is_none();
            let reservation = buffering.map_or(0, |(_, cost)| cost);
            // Reserve before allocating the input. A streaming member must
            // also wait for all earlier descriptors to reach the archive.
            while !pending.is_empty()
                && (direct || pending.len() >= slots || reserved + reservation > BUFFER_LIMIT)
            {
                if let Some(row) = pending.pop_front() {
                    reserved -= row.reservation;
                    self.retire(row)?;
                }
            }

            // Draining can call progress, including the callback that
            // cancels before a streaming file is opened.
            self.check()?;
            let verification = |crc32| EntryVerification {
                crc32,
                method: if input.directory {
                    added::STORED
                } else {
                    method_id(record.compression)
                },
                encrypted: password.is_some(),
                time,
            };
            let (crc32, payload) = if input.directory {
                folders.enter_directory(input)?;
                (0, Payload::Directory)
            } else if input.link.is_some() {
                let target = folders.verify_link(input)?;
                (crc32fast::hash(target.as_bytes()), Payload::Link(target))
            } else if let Some((workers, _)) = buffering {
                let mut data = Vec::new();
                data.try_reserve_exact(input.size as usize)
                    .map_err(io::Error::other)?;
                let crc = self.read(&mut folders, input, &mut data)?;
                (crc, Payload::Compressed(workers.submit(data)?))
            } else {
                let crc = self.stream(&mut folders, input, &record)?;
                self.completed();
                checksums.push(verification(crc));
                continue;
            };
            checksums.push(verification(crc32));
            let row = Row {
                record,
                payload,
                reservation,
            };
            if reservation == 0 && pending.is_empty() {
                self.retire(row)?;
            } else {
                reserved += reservation;
                pending.push_back(row);
                #[cfg(test)]
                {
                    super::tests::PENDING.set(super::tests::PENDING.get().max(pending.len()));
                    super::tests::BUFFERED.set(super::tests::BUFFERED.get().max(reserved));
                }
            }
        }
        for row in pending {
            self.retire(row)?;
        }
        folders.finish()?;
        Ok(checksums)
    }

    fn check(&self) -> Result<(), ArchiveError> {
        self.cancel.check()?;
        remaining_time(self.started, self.limits)?;
        Ok(())
    }

    /// Read `input` into `buffer`.
    fn read(
        &mut self,
        folders: &mut added::InputFolders,
        input: &StagedInput,
        buffer: &mut Vec<u8>,
    ) -> Result<u32, ArchiveError> {
        folders.copy_verified(input, self.cancel, |chunk| {
            remaining_time(self.started, self.limits).map_err(io::Error::other)?;
            buffer.extend_from_slice(chunk);
            self.sample.bytes_done += chunk.len() as u64;
            (self.progress)(self.sample);
            Ok(())
        })
    }

    /// Write `input` as it is read.
    fn stream(
        &mut self,
        folders: &mut added::InputFolders,
        input: &StagedInput,
        record: &Record<'_>,
    ) -> Result<u32, ArchiveError> {
        let mut data = self.writer.start(record)?;
        let crc = folders.copy_verified(input, self.cancel, |chunk| {
            remaining_time(self.started, self.limits).map_err(io::Error::other)?;
            data.write_all(chunk)?;
            self.sample.bytes_done += chunk.len() as u64;
            (self.progress)(self.sample);
            Ok(())
        })?;
        data.finish()?;
        Ok(crc)
    }

    fn retire(&mut self, row: Row<'_>) -> Result<(), ArchiveError> {
        self.check()?;
        match row.payload {
            Payload::Directory => self.writer.write_folder(&row.record)?,
            Payload::Link(target) => {
                let mut data = self.writer.start(&row.record)?;
                data.write_all(target.as_bytes())?;
                data.finish()?;
            }
            Payload::Compressed(ticket) => {
                let output = ticket.wait(self.cancel, self.started, self.limits)?;
                self.writer.write_deflated(&row.record, &output)?;
            }
        }
        self.completed();
        Ok(())
    }

    fn completed(&mut self) {
        self.sample.entries_done += 1;
        (self.progress)(self.sample);
    }
}
