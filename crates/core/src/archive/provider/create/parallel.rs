//! Verify source paths in plan order, compress independent members in a
//! bounded window, and retire headers and payloads strictly in plan order.

use std::collections::VecDeque;

use super::pool::{BUFFER_LIMIT, Pool, Ticket, charge};
use super::{
    ArchiveError, CancellationToken, CreateCompression, CreateOptions, CreateProgress,
    EntryVerification, FullFileOptions, Instant, NewArchiveEncryption, Seek, StagedInput,
    StreamLimits, Write, ZipError, ZipWriter, added, entry_options, io, remaining_time,
    zip_deflate_level, zip_error,
};

struct Row<'a> {
    name: &'a str,
    options: FullFileOptions<'a, 'static>,
    payload: Payload<'a>,
    reservation: usize,
}

enum Payload<'a> {
    Directory,
    Link(&'a str),
    Compressed(Ticket),
}

pub(super) struct Ordered<'a, W: Write + Seek> {
    pub writer: &'a mut ZipWriter<W>,
    /// Complete each entry as soon as its data is there, and flush the
    /// writer then, for a sink that has to know where an entry ends.
    pub flush_entries: bool,
    pub started: Instant,
    pub limits: &'a StreamLimits,
    pub cancel: &'a CancellationToken,
    pub sample: CreateProgress,
    pub progress: &'a mut dyn FnMut(CreateProgress),
}

impl<W: Write + Seek> Ordered<'_, W> {
    pub(super) fn write(
        &mut self,
        entries: &[(&str, &StagedInput)],
        options: &CreateOptions,
        encryption: Option<&NewArchiveEncryption>,
    ) -> Result<Vec<EntryVerification>, ArchiveError> {
        let pool = match options.compression {
            CreateCompression::Deflate { level } if encryption.is_none() => {
                Pool::start(entries, zip_deflate_level(level), self.limits, self.cancel)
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
            let file_options = entry_options(input, options, password, time)?;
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
                method: match options.compression {
                    CreateCompression::Deflate { .. }
                        if !input.directory && input.link.is_none() =>
                    {
                        added::DEFLATED
                    }
                    _ => added::STORED,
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
                let crc = self.copy(&mut folders, input, Some(&mut data))?;
                (crc, Payload::Compressed(workers.submit(data)?))
            } else {
                self.writer
                    .start_file(name, file_options)
                    .map_err(zip_error)?;
                let crc = self.copy(&mut folders, input, None)?;
                self.completed()?;
                checksums.push(verification(crc));
                continue;
            };
            checksums.push(verification(crc32));
            let row = Row {
                name,
                options: file_options,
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

    fn copy(
        &mut self,
        folders: &mut added::InputFolders,
        input: &StagedInput,
        mut buffer: Option<&mut Vec<u8>>,
    ) -> Result<u32, ArchiveError> {
        folders.copy_verified(input, self.cancel, |chunk| {
            remaining_time(self.started, self.limits).map_err(io::Error::other)?;
            if let Some(data) = buffer.as_mut() {
                data.extend_from_slice(chunk);
            } else {
                self.writer.write_all(chunk)?;
            }
            self.sample.bytes_done += chunk.len() as u64;
            (self.progress)(self.sample);
            Ok(())
        })
    }

    fn retire(&mut self, row: Row<'_>) -> Result<(), ArchiveError> {
        self.check()?;
        match row.payload {
            Payload::Directory => self
                .writer
                .add_directory(row.name, row.options)
                .map_err(zip_error)?,
            Payload::Link(target) => {
                self.writer
                    .start_file(row.name, row.options)
                    .map_err(zip_error)?;
                self.writer.write_all(target.as_bytes())?;
            }
            Payload::Compressed(ticket) => {
                let output = ticket.wait(self.cancel, self.started, self.limits)?;
                self.writer
                    .write_deflated(row.name, row.options, output)
                    .map_err(zip_error)?;
            }
        }
        self.completed()
    }

    fn completed(&mut self) -> Result<(), ArchiveError> {
        if self.flush_entries {
            // Hiding an entry completes the one being written first. No
            // entry has an empty name, so nothing is hidden.
            match self.writer.hide_file("") {
                Err(ZipError::FileNotFound) => {}
                Err(error) => return Err(zip_error(error)),
                Ok(()) => return Err(ArchiveError::Io("a ZIP entry without a name".into())),
            }
            self.writer.flush()?;
        }
        self.sample.entries_done += 1;
        (self.progress)(self.sample);
        Ok(())
    }
}
