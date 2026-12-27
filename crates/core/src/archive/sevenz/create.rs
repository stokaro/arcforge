//! Create and verify standalone 7z archives in a private destination stage.
//!
//! Files go one to a block, or into solid blocks of up to
//! [`super::SOLID_BLOCK_BYTES`] each by default. With a password, every block is encrypted
//! with AES-256, the key derived as 7-Zip derives it, with 2^19 rounds of
//! SHA-256, one random salt for the archive and a random IV for each block;
//! the header is encrypted too when the names are to be hidden.
//!
//! A self-extracting archive for Windows (#120) starts with the program
//! the Windows package carries; the 7z follows it, written as it would be
//! alone, with no password.

use std::cell::Cell;
use std::io::{self, Read, Write as _};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use same_file::Handle;
use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
use sevenz_rust2::{
    ArchiveEntry, ArchiveWriter, EncoderConfiguration, EncoderMethod, NtTime, SourceReader,
};

use super::super::creation::CreationGuard;
use super::super::creation::parts::{
    PartsTarget, PartsWriter, PublishedParts, check_room, joined, publish,
};
use super::super::destination::DestinationParent;
use super::super::free_space::SpaceChecked;
use super::super::provider::{
    Current, StagingZip, VerifiedFile, check_zip_destination, look_at, verify_directory,
};
use super::super::registry::{ArchiveSession as _, snapshot_id};
use super::super::{
    ArchiveCapabilities, ArchivePassword, ArchiveSnapshot, CreatePhase, CreateProgress,
    CreateReport, CreatedArchive, InputAction, NewArchiveEncryption, NewArchiveInputs,
    OpenProgressSink, StagedInput, StreamLimits,
};
use super::options::{SEVENZ_CREATE_POLICY, SevenZipWriteOptions};
use super::sfx;
use super::{
    ArchiveError, ArchiveLimits, ArchiveProvider, Binding, CancellationToken, FilenamePolicy,
    ProviderSource, SevenZipProvider, attributes, header_error, open_source, password_text,
};

/// The SHA-256 rounds of the key derivation, as a power of two: 7-Zip's.
const AES_CYCLES_POWER: u8 = 19;

impl SevenZipWriteOptions {
    /// Whole files share a block until the next one would cross the limit.
    /// A larger member occupies a block of its own.
    fn starts_block(self, pending: u64, next: u64) -> bool {
        pending > 0 && (!self.solid || pending.saturating_add(next) > self.block_bytes())
    }

    pub(super) fn encoder(self, size: u64, cancel: &CancellationToken) -> EncoderConfiguration {
        if self.level == 0 {
            return EncoderConfiguration::new(EncoderMethod::COPY);
        }
        let level = u32::from(self.level);
        // Keep small streams on one worker. Splitting a short input cannot
        // produce more work and would reserve a whole unused chunk.
        let mut options = match self.chunk_bytes() {
            Some(bytes) if size > bytes => {
                let mut options =
                    Lzma2Options::from_level_mt(level, self.worker_count().into(), bytes);
                options.set_cancellation(cancel.shared_flag());
                options
            }
            _ => Lzma2Options::from_level(level),
        };
        options.set_dictionary_size(self.dictionary_bytes(size));
        options.into()
    }
}

/// The AES-256 layer of new 7z blocks: the password as 7z derives keys
/// from it, and the archive's salt. The writer gives each block, and the
/// header, a random vector, so no two share one under the same key.
pub(super) struct BlockEncryption(AesEncoderOptions);

impl BlockEncryption {
    pub(super) fn new(password: &ArchivePassword) -> Result<Self, ArchiveError> {
        if password.expose().is_empty() {
            return Err(ArchiveError::Unsupported(
                "a 7z password cannot be empty".into(),
            ));
        }
        let mut options = AesEncoderOptions::new(password_text(password)?.into());
        options.num_cycles_power = AES_CYCLES_POWER;
        Ok(Self(options))
    }

    fn coder(&self) -> EncoderConfiguration {
        self.0.clone().into()
    }

    /// The coders of a block: AES-256 first when `encryption` is given,
    /// over the `method`, over an optional `filter`.
    pub(super) fn methods(
        encryption: Option<&Self>,
        method: EncoderConfiguration,
        filter: Option<EncoderConfiguration>,
    ) -> Result<Vec<EncoderConfiguration>, ArchiveError> {
        let mut methods = Vec::with_capacity(3);
        if let Some(encryption) = encryption {
            methods.push(encryption.coder());
        }
        methods.push(method);
        methods.extend(filter);
        Ok(methods)
    }

    /// Have `writer` encrypt the header it writes when `names` is set:
    /// it takes the AES coder from the last coders set, so they get a new
    /// IV for it.
    pub(super) fn header<W: io::Write + io::Seek>(
        encryption: Option<&Self>,
        names: bool,
        writer: &mut ArchiveWriter<W>,
    ) -> Result<(), ArchiveError> {
        match encryption.filter(|_| names) {
            Some(encryption) => {
                writer.set_content_methods(vec![
                    encryption.coder(),
                    EncoderConfiguration::new(EncoderMethod::LZMA),
                ]);
                writer.set_encrypt_header(true);
            }
            None => writer.set_encrypt_header(false),
        }
        Ok(())
    }
}

pub(in crate::archive) fn new_destination(
    destination: &Path,
) -> Result<DestinationParent, ArchiveError> {
    let target =
        DestinationParent::open_file(destination, "choose a 7z filename under an existing parent")?;
    check_zip_destination(&target)?;
    Ok(target)
}

pub(in crate::archive) fn check_creation(
    inputs: &NewArchiveInputs,
    options: &SevenZipWriteOptions,
    skip_problems: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    cancel.check()?;
    if let Some((_, reason)) = options.tuning_problems().next() {
        return Err(ArchiveError::Unsupported(reason.into()));
    }
    if options.self_extracting {
        sfx::program(options.sfx_x64)?;
    }
    let summary = inputs.preview().summary();
    if !skip_problems
        && let Some(problem) = inputs.preview().problems().next()
        && let InputAction::Skip { reason } = &problem.action
    {
        return Err(ArchiveError::InputUnavailable {
            path: problem.source.as_ref().map_or_else(
                || problem.path.clone(),
                |path| path.to_string_lossy().into_owned(),
            ),
            reason: reason.to_string(),
        });
    }
    if summary.added == 0 && summary.skipped != 0 {
        return Err(ArchiveError::Unsupported(
            "none of the selected inputs can be added; review the input plan".into(),
        ));
    }
    // Only the write limits bound the entries and bytes: with
    // `StreamLimits::user_started` a 7z takes any number of them.
    if summary.added as u64 > limits.max_entries || summary.bytes > limits.max_total_bytes {
        return Err(ArchiveError::LimitExceeded(
            "7z creation entries or bytes".into(),
        ));
    }

    // The writer collects its header in memory, and the archive must open
    // again when the user opens it. Allow space for each name and
    // conservatively account for its entry, block, dates and checksums:
    // the header takes that much memory to write and to read back.
    let mut header_bytes = 128_u64;
    let mut pending = 0_u64;
    let mut largest = 0_u64;
    for (name, input) in inputs.staged() {
        cancel.check()?;
        header_bytes = header_bytes.saturating_add(128 + name.encode_utf16().count() as u64 * 2);
        if !input.directory && input.size > 0 {
            if options.starts_block(pending, input.size) {
                pending = 0;
            }
            pending = pending.saturating_add(input.size);
            largest = largest.max(pending);
        }
        if input.size > limits.max_entry_bytes {
            return Err(ArchiveError::LimitExceeded(
                "7z creation metadata or entry size".into(),
            ));
        }
    }
    // Verification decodes the blocks one at a time. Both its window and
    // the chosen dictionary grow monotonically with the uncompressed size.
    let verify_bytes = if largest == 0 || options.level == 0 {
        0
    } else {
        super::coders::Method::Lzma2 {
            dictionary: options.dictionary_bytes(largest),
        }
        .memory(largest)
    };
    limits.decoder_memory.check(header_bytes.max(verify_bytes))
}

#[allow(clippy::too_many_arguments)] // The creation's call, with the password apart from the options.
pub(in crate::archive) fn create_archive(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &SevenZipWriteOptions,
    encryption: Option<&NewArchiveEncryption>,
    skip_problems: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    let target = new_destination(destination)?;
    create_guarded(
        inputs,
        &target,
        options,
        encryption,
        skip_problems,
        limits,
        cancel,
        progress,
        &mut CreationGuard::default(),
    )
}

#[allow(clippy::too_many_arguments)] // 7z configuration and its publication check.
pub(in crate::archive) fn create_guarded(
    inputs: &NewArchiveInputs,
    target: &DestinationParent,
    options: &SevenZipWriteOptions,
    encryption: Option<&NewArchiveEncryption>,
    skip_problems: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
    guard: &mut CreationGuard<'_>,
) -> Result<CreatedArchive, ArchiveError> {
    let started = Instant::now();
    let remaining_time = || {
        limits
            .operation_timeout
            .checked_sub(started.elapsed())
            .filter(|remaining| !remaining.is_zero())
            .ok_or_else(|| ArchiveError::LimitExceeded("7z creation deadline".into()))
    };
    let control = || {
        cancel.check()?;
        remaining_time().map(|_| ())
    };
    check_creation(inputs, options, skip_problems, limits, cancel)?;
    let program = if options.self_extracting {
        if encryption.is_some() {
            return Err(ArchiveError::Unsupported(
                "a self-extracting archive cannot have a password: the program that unpacks it does not decrypt".into(),
            ));
        }
        sfx::check_destination(&target.path)?;
        Some(sfx::program(options.sfx_x64)?)
    } else {
        None
    };
    let blocks = encryption
        .map(|encryption| BlockEncryption::new(&encryption.password))
        .transpose()?;
    control()?;
    let stage = StagingZip::new(target)?;
    let file = stage.create_file()?;
    guard.set_mark(&stage, &file)?;
    // With no limit set nothing else bounds the write: the stage keeps the
    // free-space reserve of its volume, as extraction does.
    let mut output = SpaceChecked::new(file.into_std());
    let start = match &program {
        Some(program) => {
            output.write_all(&program.bytes)?;
            program.len()
        }
        None => 0,
    };
    let mut writer = ArchiveWriter::new(sfx::Offset::new(output, start)).map_err(header_error)?;
    let summary = inputs.preview().summary();
    let reporter = Reporter::new(inputs, progress);
    let (written, folders) = write_entries(
        &mut writer,
        inputs,
        options,
        blocks.as_ref(),
        encryption.is_some_and(|encryption| encryption.encrypt_names),
        Feedback {
            cancel,
            control: &control,
            report_bytes: &|count| reporter.read(count),
            entry_done: &|| reporter.entry_done(),
        },
    )?;
    inputs.require_some(written.len())?;
    let mut file = writer.finish()?.into_inner().finish()?;
    crate::durable::sync_all(&file)?;
    let bytes_written = file.metadata()?.len();
    let program_reads = match &program {
        Some(program) => sfx::verify(&mut file, program, bytes_written - start)?,
        None => 0,
    };
    // Taken after writing, through the handle written: see create_file.
    let identity = Handle::from_file(file.try_clone()?)?;
    drop(file);
    // No handle that wrote the stage stays open: see reopen_written.
    #[cfg(windows)]
    let identity = stage.seal_for_review(identity)?;
    #[cfg(not(windows))]
    let identity = stage.reopen_written(identity)?;
    // Only the creation's own limits bound reading its listing back.
    let archive_limits = ArchiveLimits {
        max_read_bytes: limits.max_read_bytes,
        operation_timeout: remaining_time()?,
        decoder_memory: limits.decoder_memory,
        ..ArchiveLimits::user_started()
    };
    let (contents, mut session, metadata_reads) = open_source(
        ProviderSource::new(stage.path(), stage.open_file()?),
        Some(&stage),
        start,
        &archive_limits,
        cancel,
        encryption.map(|encryption| &encryption.password),
        &OpenProgressSink::default(),
    )?;
    if session.identity != identity {
        return Err(ArchiveError::DestinationChanged);
    }
    if program.is_some() && !sfx::decodes(&session.archive) {
        return Err(ArchiveError::Unsupported(
            "the new archive uses a method the self-extracting program does not decode".into(),
        ));
    }

    let policy = FilenamePolicy::default();
    let verification_limits = StreamLimits {
        max_read_bytes: limits.max_read_bytes - metadata_reads,
        operation_timeout: remaining_time()?,
        ..limits.clone()
    };
    let verification_reads = verify_entries(
        &session,
        Binding::Stage(&stage),
        &written,
        encryption,
        &verification_limits,
        cancel,
        &control,
        &reporter,
    )?;

    let id = snapshot_id()?;
    // Keep subsequent reads on the same limits as an open the user started.
    session.limits = ArchiveLimits::user_started();
    let descriptor = SevenZipProvider.descriptor();
    let capabilities = ArchiveCapabilities::new(&descriptor, descriptor.variants[0].clone());
    reporter.phase(CreatePhase::Publishing);
    guard.check(metadata_reads + verification_reads + program_reads)?;
    control()?;
    let staged_file = stage.open_file()?;
    if Handle::from_file(staged_file.try_clone()?)? != identity
        || super::SourceStamp::read(&staged_file)? != session.stamp
    {
        return Err(ArchiveError::DestinationChanged);
    }
    drop(staged_file);
    control()?;
    stage.publish(&identity)?;
    session.path.clone_from(&target.path);
    let post_commit_warnings = stage.finish(identity, &mut |file| session.hold_file(file));
    let snapshot = ArchiveSnapshot::from_parts(
        id,
        target.path.clone(),
        format!("{:x}", session.metadata.revision),
        contents,
        policy,
        capabilities,
        Arc::new(session),
    );
    Ok(CreatedArchive {
        report: CreateReport {
            destination: target.path.to_string_lossy().into_owned(),
            format: "7z".into(),
            files: written.len() - folders,
            links: 0,
            folders,
            skipped: summary.skipped,
            left_out: Vec::new(),
            notes: Vec::new(),
            bytes_written,
            volumes: Vec::new(),
            recovery_volumes: Vec::new(),
            post_commit_warnings,
            self_extracting: program.as_ref().map(sfx::Program::report),
        },
        metadata_policy: SEVENZ_CREATE_POLICY,
        snapshot,
    })
}

/// Create the archive in numbered parts at `place`. The parts are read back
/// where they are, as one file, and are not opened again.
#[allow(clippy::too_many_arguments)] // The creation's call, with the password apart from the options.
pub(in crate::archive) fn create_parts(
    inputs: &NewArchiveInputs,
    place: &PartsTarget,
    options: &SevenZipWriteOptions,
    encryption: Option<&NewArchiveEncryption>,
    skip_problems: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreateReport, ArchiveError> {
    let started = Instant::now();
    let remaining_time = || {
        limits
            .operation_timeout
            .checked_sub(started.elapsed())
            .filter(|remaining| !remaining.is_zero())
            .ok_or_else(|| ArchiveError::LimitExceeded("7z creation deadline".into()))
    };
    let control = || {
        cancel.check()?;
        remaining_time().map(|_| ())
    };
    check_creation(inputs, options, skip_problems, limits, cancel)?;
    let summary = inputs.preview().summary();
    if options.level == 0 {
        check_room(&place.target, summary.bytes)?;
    }
    let blocks = encryption
        .map(|encryption| BlockEncryption::new(&encryption.password))
        .transpose()?;
    let password = encryption.map(|encryption| &encryption.password);
    control()?;
    let stage = StagingZip::new(&place.target)?;
    let mut writer = ArchiveWriter::new(PartsWriter::new(&stage, &place.set, place.size))
        .map_err(header_error)?;
    let reporter = Reporter::new(inputs, progress);
    let (written, folders) = write_entries(
        &mut writer,
        inputs,
        options,
        blocks.as_ref(),
        encryption.is_some_and(|encryption| encryption.encrypt_names),
        Feedback {
            cancel,
            control: &control,
            report_bytes: &|count| reporter.read(count),
            entry_done: &|| reporter.entry_done(),
        },
    )?;
    inputs.require_some(written.len())?;
    let parts = writer.finish()?.finish(cancel)?;
    let source = joined(&stage, &parts, &place.set, cancel)?;
    let archive_limits = ArchiveLimits {
        max_read_bytes: limits.max_read_bytes,
        operation_timeout: remaining_time()?,
        decoder_memory: limits.decoder_memory,
        ..ArchiveLimits::user_started()
    };
    let first = &parts[0].name;
    let (_, session, metadata_reads) = super::open_parts(
        &source,
        &stage.named_path(first),
        stage.open_named(first)?,
        &archive_limits,
        cancel,
        password,
        None,
        &OpenProgressSink::default(),
    )?;
    let verification_limits = StreamLimits {
        max_read_bytes: limits.max_read_bytes - metadata_reads,
        operation_timeout: remaining_time()?,
        ..limits.clone()
    };
    verify_entries(
        &session,
        Binding::Parts(&source),
        &written,
        encryption,
        &verification_limits,
        cancel,
        &control,
        &reporter,
    )?;
    drop(session);
    source.check_unchanged()?;
    drop(source);
    reporter.phase(CreatePhase::Publishing);
    control()?;
    let bytes_written = PublishedParts::bytes(&parts);
    let published = publish(place, stage, &parts, cancel)?;
    Ok(CreateReport {
        destination: published.paths[0].to_string_lossy().into_owned(),
        format: "7z".into(),
        files: written.len() - folders,
        links: 0,
        folders,
        skipped: summary.skipped,
        left_out: Vec::new(),
        notes: Vec::new(),
        bytes_written,
        volumes: published.paths,
        recovery_volumes: Vec::new(),
        post_commit_warnings: published.warnings,
        self_extracting: None,
    })
}

/// Read the staged archive back and compare every entry with what was
/// written. Returns the bytes read.
#[allow(clippy::too_many_arguments)] // The stage, the plan, and the creation's terms.
fn verify_entries(
    session: &super::Session,
    binding: Binding<'_>,
    written: &[Written<'_>],
    encryption: Option<&NewArchiveEncryption>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    control: &dyn Fn() -> Result<(), ArchiveError>,
    reporter: &Reporter<'_>,
) -> Result<u64, ArchiveError> {
    if session.archive.files.len() != written.len()
        || session.metadata.encrypted
            != encryption.is_some_and(|encryption| encryption.encrypt_names)
    {
        return Err(mismatch("entry count or header encryption"));
    }
    reporter.phase(CreatePhase::Verifying);
    let mut stream = session.stream_for(binding, limits, None, cancel)?;
    for (index, (name, input, checksum)) in written.iter().enumerate() {
        control()?;
        let entry = &session.archive.files[index];
        if entry.name != name.trim_end_matches('/')
            || entry.is_directory != input.directory
            || entry.size != input.size
            || entry.has_crc.then_some(entry.crc as u32) != *checksum
            || entry
                .has_last_modified_date
                .then_some(entry.last_modified_date)
                != modification_time(input)
            || (entry
                .has_windows_attributes
                .then_some(entry.windows_attributes))
                != Some(attributes::of(input.directory, input.mode))
            || session.archive.is_file_encrypted(index)
                != (encryption.is_some() && entry.has_stream)
        {
            return Err(mismatch(
                "entry name, type, size, checksum, modification time, attributes or encryption",
            ));
        }
        if !input.directory {
            let output = stream.copy_entry(index as u64, &mut io::sink(), &mut |at| {
                reporter.decoded(at.total_bytes_written);
            })?;
            if !output.crc32_verified || output.bytes_written != input.size {
                return Err(mismatch("decoded entry data"));
            }
        }
        reporter.entry_done();
    }
    Ok(stream.finish()?.bytes_read)
}

/// How far the creation has come, for the closures that write and check.
struct Reporter<'a> {
    sample: Cell<CreateProgress>,
    reported: Cell<u64>,
    progress: std::cell::RefCell<&'a mut dyn FnMut(CreateProgress)>,
}

impl<'a> Reporter<'a> {
    fn new(inputs: &NewArchiveInputs, progress: &'a mut dyn FnMut(CreateProgress)) -> Self {
        let summary = inputs.preview().summary();
        let reporter = Self {
            sample: Cell::new(CreateProgress {
                phase: CreatePhase::Writing,
                entries_done: 0,
                entries_total: summary.added as u64,
                bytes_done: 0,
                bytes_total: summary.bytes,
            }),
            reported: Cell::new(0),
            progress: std::cell::RefCell::new(progress),
        };
        reporter.report();
        reporter
    }

    fn report(&self) {
        (self.progress.borrow_mut())(self.sample.get());
    }

    fn change(&self, change: impl FnOnce(&mut CreateProgress)) {
        let mut sample = self.sample.get();
        change(&mut sample);
        self.sample.set(sample);
    }

    /// Start `phase`. Only the checks count again.
    fn phase(&self, phase: CreatePhase) {
        self.change(|sample| {
            sample.phase = phase;
            if phase == CreatePhase::Verifying {
                sample.entries_done = 0;
                sample.bytes_done = 0;
            }
        });
        self.report();
    }

    /// `count` more bytes of the inputs were read.
    fn read(&self, count: usize) {
        self.change(|sample| sample.bytes_done += count as u64);
        let done = self.sample.get().bytes_done;
        if done - self.reported.get() >= 1024 * 1024 {
            self.report();
            self.reported.set(done);
        }
    }

    fn decoded(&self, bytes: u64) {
        self.change(|sample| sample.bytes_done = bytes);
        self.report();
    }

    fn entry_done(&self) {
        self.change(|sample| sample.entries_done += 1);
        self.report();
    }
}

/// An entry as it was written, with the CRC-32 its file had as it was read.
type Written<'i> = (&'i str, Current<'i>, Option<u32>);

/// Write every entry of `inputs`, and choose how the header is written.
/// Returns the entries in their order, and how many are folders.
fn write_entries<'i, W: io::Write + io::Seek>(
    writer: &mut ArchiveWriter<W>,
    inputs: &'i NewArchiveInputs,
    options: &SevenZipWriteOptions,
    blocks: Option<&BlockEncryption>,
    encrypt_names: bool,
    feedback: Feedback<'_>,
) -> Result<(Vec<Written<'i>>, usize), ArchiveError> {
    // The entries in the order they are written, with the CRC-32 each
    // file had as it was read.
    let mut written = Vec::with_capacity(inputs.preview().summary().added);
    let mut pending = Solid::default();
    let mut folders = 0;
    for (name, input) in inputs.staged() {
        (feedback.control)()?;
        // An input of a new archive is taken as it is now, or it is gone.
        if options.solid && !input.directory && input.size > 0 {
            if options.starts_block(pending.bytes, input.size) {
                pending.push(writer, options, blocks, &mut written, feedback)?;
            }
            pending.bytes = pending.bytes.saturating_add(input.size);
            pending.files.push((name, input));
            continue;
        }
        let (input, mut file) = if input.directory {
            verify_directory_as_found(input)?.map_or((None, None), |input| (Some(input), None))
        } else {
            VerifiedFile::open_as_found(input)?
                .map_or((None, None), |(file, input)| (Some(input), Some(file)))
        };
        let Some(input) = input else {
            (feedback.entry_done)();
            continue;
        };
        folders += usize::from(input.directory);
        if let Some(mut file) = file.take_if(|_| input.size > 0) {
            writer.set_content_methods(BlockEncryption::methods(
                blocks,
                options.encoder(input.size, feedback.cancel),
                None,
            )?);
            let source = InputReader {
                file: &mut file,
                input: &input,
                control: feedback.control,
                report_bytes: feedback.report_bytes,
            };
            writer
                .push_archive_entry(new_entry(name, &input), Some(source))
                .map_err(header_error)?;
            let crc = file
                .crc32()
                .ok_or_else(|| mismatch("input did not reach its verified end"))?;
            written.push((name, input, Some(crc)));
        } else {
            if let Some(mut file) = file {
                // Still empty.
                file.read(&input, &mut [0])?;
            }
            let mut entry = new_entry(name, &input);
            entry.has_stream = false;
            writer
                .push_archive_entry::<io::Empty>(entry, None)
                .map_err(header_error)?;
            written.push((name, input, None));
        }
        (feedback.entry_done)();
    }
    pending.push(writer, options, blocks, &mut written, feedback)?;
    (feedback.control)()?;
    BlockEncryption::header(blocks, encrypt_names, writer)?;
    Ok((written, folders))
}

/// A new entry for `input`, with its permissions, and its modification time
/// where 7z can represent it.
fn new_entry(name: &str, input: &StagedInput) -> ArchiveEntry {
    let mut entry = if input.directory {
        ArchiveEntry::new_directory(name.trim_end_matches('/'))
    } else {
        ArchiveEntry::new_file(name)
    };
    if let Some(time) = modification_time(input) {
        entry.has_last_modified_date = true;
        entry.last_modified_date = time;
    }
    attributes::set(&mut entry, input.mode);
    entry
}

/// What a write reports to and checks between reads.
#[derive(Clone, Copy)]
struct Feedback<'a> {
    cancel: &'a CancellationToken,
    control: &'a dyn Fn() -> Result<(), ArchiveError>,
    report_bytes: &'a dyn Fn(usize),
    entry_done: &'a dyn Fn(),
}

/// The files of the next solid block, in order.
#[derive(Default)]
struct Solid<'i> {
    files: Vec<(&'i str, &'i StagedInput)>,
    bytes: u64,
}

impl<'i> Solid<'i> {
    /// Write the files as one block and empty the batch.
    fn push<W: io::Write + io::Seek>(
        &mut self,
        writer: &mut ArchiveWriter<W>,
        options: &SevenZipWriteOptions,
        encryption: Option<&BlockEncryption>,
        written: &mut Vec<Written<'i>>,
        feedback: Feedback<'_>,
    ) -> Result<(), ArchiveError> {
        if self.files.is_empty() {
            return Ok(());
        }
        writer.set_content_methods(BlockEncryption::methods(
            encryption,
            options.encoder(self.bytes, feedback.cancel),
            None,
        )?);
        let planned = std::mem::take(&mut self.files);
        self.bytes = 0;
        // The records of the block come before its data, so each file is
        // looked at first.
        let mut files = Vec::with_capacity(planned.len());
        for (name, input) in planned {
            match look_at(input)? {
                // It is empty now, and has no place in a block.
                Some(input) if input.size == 0 => {
                    let mut entry = new_entry(name, &input);
                    entry.has_stream = false;
                    writer
                        .push_archive_entry::<io::Empty>(entry, None)
                        .map_err(header_error)?;
                    written.push((name, input, None));
                    (feedback.entry_done)();
                }
                Some(input) => files.push((name, input)),
                None => (feedback.entry_done)(),
            }
        }
        if files.is_empty() {
            return Ok(());
        }
        let checksums: Vec<Rc<Cell<Option<u32>>>> =
            files.iter().map(|_| Rc::new(Cell::new(None))).collect();
        let entries = files
            .iter()
            .map(|(name, input)| new_entry(name, input))
            .collect();
        let readers = files
            .iter()
            .zip(&checksums)
            .map(|((_, input), checksum)| {
                SourceReader::new(LazyInput {
                    input,
                    file: None,
                    ended: false,
                    checksum: Rc::clone(checksum),
                    feedback,
                })
            })
            .collect();
        writer
            .push_archive_entries(entries, readers)
            .map_err(header_error)?;
        for ((name, input), checksum) in files.into_iter().zip(checksums) {
            let crc = checksum
                .get()
                .ok_or_else(|| mismatch("input did not reach its verified end"))?;
            written.push((name, input, Some(crc)));
            (feedback.entry_done)();
        }
        Ok(())
    }
}

/// A staged file in a solid block, opened when the writer reaches it so a
/// block of many files does not hold them all open. Its CRC-32, read in
/// order to its checked end, goes to `checksum`.
struct LazyInput<'a> {
    input: &'a StagedInput,
    file: Option<VerifiedFile>,
    ended: bool,
    checksum: Rc<Cell<Option<u32>>>,
    feedback: Feedback<'a>,
}

impl Read for LazyInput<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.ended {
            return Ok(0);
        }
        (self.feedback.control)().map_err(io::Error::other)?;
        let file = match &mut self.file {
            Some(file) => file,
            None => self
                .file
                .insert(VerifiedFile::open(self.input).map_err(io::Error::other)?),
        };
        let count = file.read(self.input, buffer).map_err(io::Error::other)?;
        if count == 0 && !buffer.is_empty() {
            self.checksum.set(file.crc32());
            self.file = None;
            self.ended = true;
        }
        (self.feedback.report_bytes)(count);
        Ok(count)
    }
}

fn modification_time(input: &StagedInput) -> Option<NtTime> {
    input.modified.and_then(|time| time.try_into().ok())
}

fn mismatch(field: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("the staged 7z failed verification ({field})"))
}

/// A folder of the plan as it is now. `None` leaves out one that is gone.
fn verify_directory_as_found(input: &StagedInput) -> Result<Option<Current<'_>>, ArchiveError> {
    if input.live.is_none() {
        verify_directory(input)?;
    }
    look_at(input)
}

struct InputReader<'a> {
    file: &'a mut VerifiedFile,
    input: &'a StagedInput,
    control: &'a dyn Fn() -> Result<(), ArchiveError>,
    report_bytes: &'a dyn Fn(usize),
}

impl Read for InputReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        (self.control)().map_err(io::Error::other)?;
        let count = self
            .file
            .read(self.input, buffer)
            .map_err(io::Error::other)?;
        (self.report_bytes)(count);
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No more reads after cancellation. Only the encoder can refuse the
    /// last partially filled chunk when the writer drains its workers.
    #[test]
    fn compression_controls_stop_while_the_parallel_encoder_drains() {
        use std::io::Read;
        let cancel = CancellationToken::new();
        let options = SevenZipWriteOptions {
            threads: Some(2),
            ..SevenZipWriteOptions::level(1)
        };
        let size = options.chunk_bytes().unwrap() + 17;
        let mut writer = ArchiveWriter::new(io::Cursor::new(Vec::new())).unwrap();
        writer.set_content_methods(vec![options.encoder(size, &cancel)]);
        let mut input = io::repeat(37).take(size);
        struct StopAtEof<'a>(&'a mut dyn Read, &'a CancellationToken);
        impl Read for StopAtEof<'_> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let n = self.0.read(buf)?;
                if n == 0 {
                    self.1.cancel();
                }
                Ok(n)
            }
        }
        let result = writer
            .push_archive_entry(
                ArchiveEntry::new_file("payload.bin"),
                Some(StopAtEof(&mut input, &cancel)),
            )
            .map_err(header_error);
        assert!(cancel.is_cancelled());
        assert!(matches!(result, Err(ArchiveError::Cancelled)), "{result:?}");
    }
}
