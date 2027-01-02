//! Copy raw and reconstructed content through the same stream budget.
use super::super::derived::Output;
use super::super::registry::{ArchiveSession, EntryAccess};
use super::super::source::SourceWindow;
use super::super::source::{ImageOrigin, ReadSource, SourceIdentity, SourceSlice};
use super::super::{
    ArchiveEntry, ArchiveError, ArchiveLimits, ArchivePassword, ArchiveStream, CancellationToken,
    DownloadMark, EntryId, EntryStream, FilenamePolicy, FormatDetail, OpenPhase, OpenProgress,
    OpenProgressSink, PasswordStatus, ProviderMetadataProperties, SkipReason, StreamLimits,
    StreamProgress, StreamTotals, StreamedEntry,
};
use super::index::{Item, Piece, bad, note_repeated};
use super::names::Names;
use std::io::Write;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug)]
pub(super) struct Session {
    pub input: Arc<dyn ReadSource>,
    pub payload_map_bytes: u64,
    pub source: Arc<dyn ReadSource>,
    pub origin: Arc<ImageOrigin>,
    pub format: String,
    pub read: u64,
    pub items: Vec<Item>,
    /// What reads the names again in another encoding, when some need one.
    pub renamed: Option<Renamed>,
    pub info: Vec<FormatDetail>,
    /// See [`super::index::Index::note`].
    pub notes: Vec<String>,
    /// See [`super::index::Index::damage`].
    pub damage: Option<String>,
    /// See [`super::index::Index::doubt`].
    pub doubt: bool,
    /// What the password opened: see [`super::index::Index::decrypt`].
    pub unlocked: Option<super::disk::Unlocked>,
}

/// The entries as they were listed, and the names among them that need an
/// encoding.
#[derive(Debug)]
pub(super) struct Renamed {
    pub names: Names,
    pub entries: Vec<ArchiveEntry>,
}

/// A sentence as a clause, to follow a colon.
fn clause(sentence: &str) -> String {
    let text = sentence.trim_end_matches('.');
    match text.strip_prefix("The ") {
        Some(rest) => format!("the {rest}"),
        None => text.to_owned(),
    }
}

fn not_read(reason: &str, damaged: bool) -> ArchiveError {
    if damaged {
        ArchiveError::InvalidArchive(reason.into())
    } else {
        ArchiveError::Unsupported(reason.into())
    }
}
impl Session {
    fn check(&self) -> Result<(), ArchiveError> {
        self.source.check_unchanged()
    }
    fn item(&self, id: EntryId) -> Result<&Item, ArchiveError> {
        let item = self.record(id)?;
        if let [
            Piece::NotRead {
                reason, damaged, ..
            },
        ] = item.parts.as_slice()
        {
            return Err(not_read(reason, *damaged));
        }
        Ok(item)
    }

    // Only metadata and extraction planning may inspect an unavailable item.
    fn record(&self, id: EntryId) -> Result<&Item, ArchiveError> {
        usize::try_from(id)
            .ok()
            .and_then(|i| self.items.get(i))
            .ok_or(ArchiveError::EntryNotFound(id))
    }
}
impl ArchiveSession for Session {
    fn target_from_top<'a>(&self, target: &'a str) -> Option<&'a str> {
        super::disk::target_from_top(&self.format, target)
    }
    fn extraction_note(&self, id: EntryId) -> Option<&'static str> {
        let copy = matches!(self.item(id).ok()?.parts.as_slice(), [Piece::Disk(_)]);
        (copy && self.format == super::disk::SNAPSHOTS).then_some(super::disk::COPY_NOTE)
    }
    fn reinterpret(
        &self,
        policy: &FilenamePolicy,
        cancel: &CancellationToken,
        _progress: &OpenProgressSink,
    ) -> Result<Vec<ArchiveEntry>, ArchiveError> {
        policy.validate().map_err(ArchiveError::Unsupported)?;
        let renamed = self.renamed.as_ref().ok_or_else(|| {
            ArchiveError::Unsupported("the names of this volume say their encoding".into())
        })?;
        let mut entries = renamed.entries.clone();
        renamed.names.apply(&mut entries, policy);
        note_repeated(&mut entries, || cancel.check())?;
        Ok(entries)
    }
    fn copy_workspace(&self, id: EntryId) -> Result<u64, ArchiveError> {
        Ok(self.item(id)?.workspace)
    }
    fn map_bytes(&self) -> u64 {
        self.items
            .iter()
            .map(|item| match item.parts.as_slice() {
                [Piece::Disk(map)] => map.retained(),
                [Piece::Udif(image)] => image.retained(),
                [Piece::Btrfs(data)] => data.retained(),
                _ => 0,
            })
            .fold(self.payload_map_bytes, u64::saturating_add)
    }
    fn mapped_entry(
        &self,
        id: EntryId,
        parent: &Arc<dyn ReadSource>,
        identity: &SourceIdentity,
        request: &super::super::source::OpenRequest<'_>,
    ) -> Result<Option<Arc<dyn ReadSource>>, ArchiveError> {
        // An entry of an encrypted image is a range of the decrypted bytes.
        let parent = &match &self.unlocked {
            Some(unlocked) => unlocked.volume.source(Arc::clone(parent)),
            None => Arc::clone(parent),
        };
        if let [Piece::Udif(image)] = self.item(id)?.parts.as_slice() {
            self.check()?;
            return image
                .child(parent, identity, Arc::clone(&self.origin), request)
                .map(Some);
        }
        if let [Piece::Disk(map)] = self.item(id)?.parts.as_slice() {
            self.check()?;
            // The tracks of a CUE sheet or an MDS descriptor are in the
            // files it names, which only the session's own source joins. A
            // virtual disk can need other files, too.
            let backing = if super::disk::is_disc_set(&self.format)
                || super::disk::is_linked(&self.format)
                || super::disk::uses_partitions(&self.format)
            {
                &self.source
            } else {
                parent
            };
            let tracks = self.items.iter().enumerate().filter_map(|(id, item)| {
                match item.parts.as_slice() {
                    [Piece::Disk(other)] => Some((id as EntryId, other)),
                    _ => None,
                }
            });
            return Ok(Some(map.track_source(
                Arc::clone(backing),
                identity,
                Arc::clone(&self.origin),
                tracks,
            )));
        }
        if let [Piece::Btrfs(data)] = self.item(id)?.parts.as_slice() {
            self.check()?;
            let origin = Arc::clone(&self.origin);
            return Ok(Some(data.source(&self.source, identity, origin)));
        }
        Ok(None)
    }
    fn entry_window(&self, id: EntryId) -> Result<Option<SourceWindow>, ArchiveError> {
        if super::disk::is_table(&self.format)
            || matches!(
                self.format.as_str(),
                super::disk::BOOT | super::disk::SESSIONS
            )
            || super::mac::stores_forks(&self.format)
        {
            self.check()?;
            if let [Piece::Source(span)] = self.item(id)?.parts.as_slice() {
                return Ok(Some(SourceWindow::new(span.at, span.len)?));
            }
        }
        Ok(None)
    }
    fn is_disk_part(&self, id: EntryId) -> bool {
        use super::disk;
        disk::is_table(&self.format)
            || matches!(
                self.format.as_str(),
                disk::RAW | disk::BOOT | disk::SESSIONS
            )
            || self.record(id).is_ok_and(|item| {
                matches!(item.parts.as_slice(), [Piece::Disk(_) | Piece::Udif(_)])
            })
    }
    fn stored_source(
        self: Arc<Self>,
        id: EntryId,
        _policy: &FilenamePolicy,
        _limits: &ArchiveLimits,
        cancel: &CancellationToken,
        identity: SourceIdentity,
    ) -> Result<Option<Arc<dyn ReadSource>>, ArchiveError> {
        cancel.check()?;
        self.check()?;
        let [Piece::Source(span)] = self.item(id)?.parts.as_slice() else {
            return Ok(None);
        };
        let slice = SourceSlice::new(Arc::clone(&self.source), span.at, span.len)?;
        Ok(Some(Arc::new(slice.with_identity(identity))))
    }
    fn damage(&self) -> Option<String> {
        self.damage.as_deref().map(clause)
    }
    fn contents_in_doubt(&self) -> bool {
        self.doubt
    }
    fn found_while_reading(&self) -> Vec<String> {
        self.notes.clone()
    }
    fn unlisted_part(&self) -> Option<String> {
        self.damage().or_else(|| {
            (self.format != super::disk::RAW)
                .then(|| "the exported views do not contain the whole original file".into())
        })
    }
    fn password_status(&self) -> PasswordStatus {
        match self.unlocked {
            Some(_) => PasswordStatus::Checked,
            None => PasswordStatus::NotNeeded,
        }
    }
    fn password_for_reopen(&self) -> Option<ArchivePassword> {
        let unlocked = self.unlocked.as_ref()?;
        Some(unlocked.password.share())
    }
    fn source_length(&self) -> Option<u64> {
        Some(self.input.len())
    }
    fn volume_files(&self) -> Vec<std::path::PathBuf> {
        self.input.set_files()
    }
    fn bytes_read_opening(&self) -> Option<u64> {
        Some(self.read)
    }
    fn preview_checks_data(&self) -> bool {
        false
    }
    fn checks(&self) -> Vec<String> {
        let note = match self.format.as_str() {
            super::disk::RAW => {
                "The whole image is available as raw bytes. No partition metadata was checked."
            }
            super::disk::SQUASHFS => {
                "Opening checks directory and block references. Reading checks each compressed block. There is no checksum for stored file data."
            }
            super::disk::CRAMFS => {
                "Opening checks the image CRC-32 and file layout. Reading a file checks each zlib block."
            }
            super::disk::ISO => {
                "Volume descriptors, directory records and file extents are checked. ISO 9660 has no checksums; zisofs blocks are checked when read."
            }
            super::disk::UDF => {
                "Descriptor tags, their CRCs and file extents are checked. UDF does not verify the contents of files."
            }
            super::disk::CUE | super::disk::NRG | super::disk::MDS => {
                "Track layout was checked on open. Reading a raw data track checks each sector's sync, address and EDC; audio and 2048-byte tracks carry no checks."
            }
            super::disk::ISZ => {
                "The chunk table was checked on open. Reading checks each zlib chunk's Adler-32 and each bzip2 chunk's CRCs; stored chunks and the ISZ checksums are not checked."
            }
            super::disk::DMG if matches!(self.items.as_slice(), [Item { parts, .. }] if matches!(parts.as_slice(), [Piece::Disk(_)])) => {
                "Opening checks the password. The image has no checksum of the disk in it."
            }
            super::disk::DMG => {
                "Reading the disk checks the data fork and the CRC-32 of each allocated region. The checks do not cover skipped sectors."
            }
            format if super::disk::is_virtual(format) => {
                "ArcForge checked the logical block map. The image provides no checksum for the contents of the guest disk."
            }
            "lvm" => {
                "The checksums of the label and of the description of the volume group were checked, and that each volume is inside of the image. LVM keeps no checksum of the data."
            }
            format if super::disk::is_table(format) => {
                "Partition bounds and overlaps were checked. A GUID partition table also has a checksum of its header and one of its entries, which were checked in the copy that is shown. A warning says what is wrong with the other copy. File contents have no partition-level checksum."
            }
            super::disk::BOOT => {
                "The checksum of the boot catalog was checked. The boot images have no checksum."
            }
            super::disk::SESSIONS => {
                "The place of each session was checked. Opening a session checks its files."
            }
            "hfs" => {
                "Opening checks the B-tree nodes and counts, folder valences, the volume's file and folder counts and that every extent is in allocated blocks. HFS keeps no checksum for file contents."
            }
            "hfsplus" | "hfsx" => {
                "Opening checks the B-tree nodes and counts, folder valences and that every extent is in allocated blocks. HFS+ keeps no checksum for file contents; reading a compressed file checks each chunk."
            }
            "apfs" => {
                "Opening checks the checksum, type and level of every metadata object, the B-tree counts and each inode's links. APFS keeps no checksum for file contents; reading a compressed file checks each chunk."
            }
            "apfs-snapshots" => {
                "Opening checks the snapshot records and each snapshot's superblock. Opening a snapshot checks its files."
            }
            "ext2" | "ext3" | "ext4" => {
                "Opening checks the inode, the names and the file map of every item that a folder names, with their checksums where the volume has them, and that no two of these items have the same blocks. Inodes that no folder names are not looked at. The file system keeps no checksum of file contents."
            }
            "xfs" => {
                "Opening checks the inode, the names and the map of every item that a folder names, with their checksums on a volume of version 5, and that no two of these items have the same blocks unless files can share them. Inodes that no folder names are not looked at. The file system keeps no checksum of file contents."
            }
            "btrfs" | "btrfs-subvolumes" => {
                "Opening checks every node of the trees that it reads, with its checksum, and the inode, the names and the map of every item that a folder names. The data of files is checked with its checksums when it is read, but for files that have none. If one copy is damaged, another one is used."
            }
            "ntfs" => {
                "Opening checks the file records and index blocks of every item that a folder names, with their update sequence, and that no two of these items have the same clusters. Records that no folder names are not looked at. The file system keeps no checksum of file contents."
            }
            format if super::disk::is_volume(format) => {
                "Volume layout, directory records and file allocation are checked. The filesystem does not verify the contents of ordinary files."
            }
            super::IHEX => {
                "Each line's length and checksum and the decoded address ranges were checked on open."
            }
            super::UEFI => {
                "Opening checks volume and file headers and each file checksum when present. Publisher signatures are not verified."
            }
            super::mail::TNEF => {
                "Opening checks the length and checksum of every attribute. Attachments carry no checksum of their own."
            }
            super::mail::EML | super::mail::MHT | super::mail::MBOX => {
                "Opening finds every part and the size it decodes to; reading checks that each part still decodes to that size. MIME has no checksums, and S/MIME or PGP signatures are not checked."
            }
            super::mail::TBB => {
                "Opening checks that each message ends where the next one starts, and finds every part and the size it decodes to; reading checks that each part still decodes to that size. The base has no checksums, and S/MIME or PGP signatures are not checked."
            }
            super::mac::BINHEX => "Opening checks the header's CRC. Reading a fork checks its CRC.",
            super::mac::stuffit::FORMAT => {
                "Opening checks the header of each file. Reading a fork checks its CRC."
            }
            super::mac::MACBINARY | super::mac::APPLESINGLE | super::mac::APPLEDOUBLE => {
                "Opening checks the header and where each fork is. The forks have no checksum."
            }
            _ => {
                "The file layout and read lengths are checked. Program signatures and payload authenticity are not verified."
            }
        };
        vec![note.into()]
    }
    fn verify_metadata(
        &self,
        _limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        cancel.check()?;
        self.check()
    }
    fn metadata_properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let mut info = match entry {
            Some(id) => self
                .record(id)
                .map(|item| item.details.clone())
                .unwrap_or_default(),
            None => self.info.clone(),
        };
        if entry.is_none() {
            info.push(FormatDetail::new("Checks", self.checks().join(" ")))
        }
        ProviderMetadataProperties {
            header_encrypted: entry.is_none().then_some(self.unlocked.is_some()),
            format_details: info,
            ..Default::default()
        }
    }
    fn extraction_skip(&self, id: EntryId) -> Option<SkipReason> {
        matches!(
            self.record(id).ok()?.parts.as_slice(),
            [Piece::NotRead { .. }]
        )
        .then_some(SkipReason::NotRead)
    }

    fn check_entry(&self, _access: EntryAccess, id: EntryId) -> Result<(), ArchiveError> {
        self.item(id).map(|_| ())
    }
    fn preview_within(&self, id: EntryId, limits: &ArchiveLimits) -> bool {
        self.item(id).is_ok_and(|item| {
            item.size.saturating_add(item.discarded) <= limits.max_preview_bytes
                && item.input
                    <= limits
                        .max_read_bytes
                        .min(limits.max_preview_compressed_bytes)
        })
    }
    fn preview(
        &self,
        id: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, ArchiveError> {
        self.preview_with_progress(id, policy, limits, cancel, &OpenProgressSink::default())
    }

    fn preview_with_progress(
        &self,
        id: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<Vec<u8>, ArchiveError> {
        let options = StreamLimits {
            max_entries: 1,
            max_entry_bytes: limits.max_preview_bytes,
            max_total_bytes: limits.max_preview_bytes,
            max_read_bytes: limits
                .max_read_bytes
                .min(limits.max_preview_compressed_bytes),
            operation_timeout: limits.operation_timeout,
            decoder_memory: limits.decoder_memory,
        };
        let mut reader = self.begin_stream(policy, &options, cancel)?;
        let mut bytes = Vec::new();
        reader.copy_entry(id, &mut bytes, &mut |item| {
            progress.report(OpenProgress::bytes(
                OpenPhase::Copying,
                item.entry_bytes_written,
                Some(item.entry_size),
            ));
        })?;
        reader.finish()?;
        Ok(bytes)
    }

    fn begin_stream<'a>(
        &'a self,
        _policy: &'a FilenamePolicy,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        let started = Instant::now();
        cancel.check()?;
        self.check()?;
        Ok(Box::new(Reader {
            session: self,
            source_checked: started,
            limits: limits.clone(),
            cancel: cancel.clone(),
            started,
            totals: StreamTotals::default(),
            failed: None,
            entry_error: false,
            blocks: super::disk::Blocks::default(),
            plan: Plan::default(),
        }))
    }
}

/// How long a stream goes on without looking at the file behind the source.
const SOURCE_CHECKS: Duration = Duration::from_millis(100);

struct Reader<'a> {
    session: &'a Session,
    source_checked: Instant,
    limits: StreamLimits,
    cancel: CancellationToken,
    started: Instant,
    totals: StreamTotals,
    failed: Option<ArchiveError>,
    /// The last failure is in the data of one entry.
    entry_error: bool,
    blocks: super::disk::Blocks,
    plan: Plan,
}

/// The entries with compressed blocks that are copied next, and how far these
/// blocks were looked up.
#[derive(Default)]
struct Plan {
    entries: Vec<EntryId>,
    /// The entry that is copied after the current one.
    next: usize,
    /// The entry and its piece where the search for blocks goes on.
    seen: (usize, usize),
}

impl Plan {
    /// How many planned entries can be left out before the plan is dropped.
    const SKIPPED: usize = 4096;

    fn has_blocks(item: &Item) -> bool {
        item.parts
            .iter()
            .any(|part| matches!(part, Piece::Packed(_)))
    }

    /// Go on with `entry`. The result says whether it is a part of the plan.
    fn start(&mut self, entry: EntryId) -> bool {
        let rest = self.entries.get(self.next..).unwrap_or_default();
        let skipped = rest.iter().take(Self::SKIPPED).position(|id| *id == entry);
        if let Some(skipped) = skipped {
            self.next += skipped + 1;
            self.seen = self.seen.max((self.next - 1, 0));
        } else {
            self.entries = vec![entry];
            self.next = 1;
            self.seen = (0, 0);
        }
        skipped.is_some()
    }

    /// The next compressed block that a planned entry needs.
    fn block(&mut self, session: &Session) -> Option<super::disk::Block> {
        loop {
            let entry = *self.entries.get(self.seen.0)?;
            let parts = session.item(entry).map_or(&[][..], |item| &item.parts);
            match parts.get(self.seen.1) {
                Some(Piece::Packed(block)) => {
                    self.seen.1 += 1;
                    return Some(*block);
                }
                Some(_) => self.seen.1 += 1,
                None => self.seen = (self.seen.0 + 1, 0),
            }
        }
    }
}
impl Reader<'_> {
    fn check(&self) -> Result<(), ArchiveError> {
        if let Some(error) = &self.failed {
            return Err(error.clone());
        }
        self.cancel.check()?;
        if self.started.elapsed() >= self.limits.operation_timeout {
            return Err(ArchiveError::LimitExceeded("object stream time".into()));
        }
        Ok(())
    }

    /// Check that the source is the file that was opened. That opens its path
    /// again, which takes longer than a small entry. The check at the end of
    /// the stream covers what is read between two checks.
    fn check_source(&mut self) -> Result<(), ArchiveError> {
        if self.source_checked.elapsed() >= SOURCE_CHECKS {
            self.session.check()?;
            self.source_checked = Instant::now();
        }
        Ok(())
    }

    fn budget(&self, totals: &mut StreamTotals, item: &Item) -> Result<(), ArchiveError> {
        self.check()?;
        let limits = &self.limits;
        if totals.entries >= limits.max_entries
            || item.size > limits.max_entry_bytes
            || item.size.saturating_add(item.discarded)
                > limits
                    .max_total_bytes
                    .saturating_sub(totals.bytes_written)
                    .saturating_sub(totals.bytes_discarded)
            || item.input > limits.max_read_bytes.saturating_sub(totals.bytes_read)
        {
            return Err(ArchiveError::LimitExceeded("object export".into()));
        }
        if item.workspace != 0 {
            limits.decoder_memory.check(item.workspace)?;
        }
        totals.bytes_discarded += item.discarded;
        totals.entries += 1;
        totals.bytes_read += item.input;
        totals.bytes_written += item.size;
        Ok(())
    }
    fn copy(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        self.check()?;
        let session = self.session;
        let item = session.item(entry)?;
        let mut planned = self.totals;
        self.budget(&mut planned, item)?;
        self.check_source()?;
        // Folders and links come when the caller wants them, and take nothing
        // from the plan.
        if Plan::has_blocks(item) && !self.plan.start(entry) {
            self.blocks.restart();
        }
        let mut written = 0;
        let mut output = Output {
            entry,
            size: item.size,
            base: self.totals.bytes_written,
            written: &mut written,
            sink,
            progress,
            cancel: &self.cancel,
            deadline: self.limits.deadline(self.started),
        };
        let mut buffer = [0; 32768];
        let result = (|| {
            for piece in &item.parts {
                output.check()?;
                match piece {
                    Piece::NotRead {
                        reason, damaged, ..
                    } => return Err(not_read(reason, *damaged)),
                    Piece::Packed(block) => {
                        let work = super::disk::Work {
                            cancel: &self.cancel,
                            deadline: output.deadline,
                            memory: self.limits.decoder_memory,
                        };
                        let source = session.source.as_ref();
                        self.blocks
                            .prepare(source, work, &mut || self.plan.block(session));
                        block.copy(source, &mut self.blocks, &mut self.totals, &mut output)?
                    }
                    Piece::Ntfs(packed) => {
                        packed.copy(session.source.as_ref(), &mut self.totals, &mut output)?
                    }
                    Piece::Btrfs(data) => {
                        data.copy(session.source.as_ref(), &mut self.totals, &mut output)?
                    }
                    Piece::BinHex(fork) => {
                        fork.copy(session.source.as_ref(), &mut self.totals, &mut output)?
                    }
                    Piece::StuffIt(fork) => {
                        fork.copy(session.source.as_ref(), &mut self.totals, &mut output)?
                    }
                    Piece::RichText(body) => body.copy(
                        session.source.as_ref(),
                        &mut buffer,
                        &mut self.totals.bytes_read,
                        self.totals.bytes_discarded,
                        &mut output,
                    )?,
                    Piece::Transfer(transfer) => {
                        let discarded = self.totals.bytes_discarded;
                        let mut decoder = transfer.encoding.decoder();
                        let mut decoded = 0_u64;
                        let mut failure = None;
                        // Write decoded bytes until the part's size is passed
                        // or the output fails.
                        let mut send = |bytes: &[u8], output: &mut Output<'_>| {
                            if failure.is_some() {
                                return;
                            }
                            decoded += bytes.len() as u64;
                            if decoded > transfer.decoded {
                                failure = Some(bad("an encoded part decodes past its size"));
                            } else if let Err(error) = output.send(bytes, discarded) {
                                failure = Some(error);
                            }
                        };
                        let span = transfer.source;
                        let mut at = span.at;
                        while at < span.end() {
                            output.check()?;
                            let len = (span.end() - at).min(buffer.len() as u64) as usize;
                            let n = session.source.read_counted(
                                at,
                                &mut buffer[..len],
                                &mut self.totals.bytes_read,
                            )?;
                            if n == 0 {
                                return Err(bad("short object read"));
                            }
                            decoder.feed(&buffer[..n], &mut |bytes| send(bytes, &mut output));
                            at += n as u64;
                        }
                        decoder.finish(&mut |bytes| send(bytes, &mut output));
                        drop(send);
                        if let Some(error) = failure {
                            return Err(error);
                        }
                        if decoded != transfer.decoded {
                            return Err(bad("an encoded part decodes to another size"));
                        }
                    }
                    Piece::Udif(image) => image.copy(
                        session.source.as_ref(),
                        &self.limits,
                        &mut self.totals.bytes_read,
                        &mut output,
                    )?,
                    Piece::Disk(map) => {
                        let mut at = 0;
                        while at < map.len {
                            output.check()?;
                            let n = map.read(
                                session.source.as_ref(),
                                at,
                                &mut buffer,
                                &mut self.totals.bytes_read,
                            )?;
                            output.send(&buffer[..n], self.totals.bytes_discarded)?;
                            at += n as u64;
                        }
                    }
                    Piece::Zero(length) => {
                        buffer.fill(0);
                        let mut remaining = *length;
                        while remaining != 0 {
                            let n = remaining.min(buffer.len() as u64) as usize;
                            output.send(&buffer[..n], self.totals.bytes_discarded)?;
                            remaining -= n as u64;
                        }
                    }
                    Piece::Ready(data) => {
                        for bytes in data.chunks(buffer.len()) {
                            output.send(bytes, self.totals.bytes_discarded)?;
                        }
                    }
                    Piece::Shared(data, range) => {
                        for bytes in data[range.clone()].chunks(buffer.len()) {
                            output.send(bytes, self.totals.bytes_discarded)?;
                        }
                    }
                    Piece::Source(span) => {
                        let mut at = span.at;
                        while at < span.end() {
                            output.check()?;
                            let len = (span.end() - at).min(buffer.len() as u64) as usize;
                            let n = session.source.read_counted(
                                at,
                                &mut buffer[..len],
                                &mut self.totals.bytes_read,
                            )?;
                            if n == 0 {
                                return Err(bad("short object read"));
                            }
                            output.send(&buffer[..n], self.totals.bytes_discarded)?;
                            at += n as u64;
                        }
                    }
                }
            }
            Ok::<_, ArchiveError>(())
        })();
        self.totals.bytes_written += written;
        result?;
        self.check()?;
        self.check_source()?;
        self.totals.entries += 1;
        Ok(StreamedEntry {
            entry_id: entry,
            bytes_written: written,
            // BinHex and StuffIt have a CRC for each fork. The copy above
            // failed if it is wrong.
            crc32_verified: match session.format.as_str() {
                super::mac::BINHEX | super::mac::stuffit::FORMAT => true,
                // What is in the metadata was checked when it was read.
                format if super::disk::is_btrfs(format) => {
                    let mut parts = item.parts.iter();
                    parts.all(|part| !matches!(part, Piece::Btrfs(data) if !data.is_checked()))
                }
                _ => false,
            },
        })
    }
}
impl EntryStream for Reader<'_> {
    fn preflight_entries(
        &mut self,
        entries: &mut dyn Iterator<Item = EntryId>,
    ) -> Result<(), ArchiveError> {
        let mut totals = self.totals;
        let result = (|| {
            self.check()?;
            self.plan = Plan::default();
            for entry in entries {
                let item = self.session.item(entry)?;
                self.budget(&mut totals, item)?;
                if Plan::has_blocks(item) {
                    self.plan.entries.push(entry);
                }
            }
            self.session.check()
        })();
        if let Err(e) = &result {
            self.failed = Some(e.clone());
        }
        result
    }
    fn will_read(&mut self, entries: &mut dyn Iterator<Item = EntryId>) {
        self.blocks.restart();
        let session = self.session;
        self.plan = Plan {
            entries: entries
                .filter(|id| session.item(*id).is_ok_and(Plan::has_blocks))
                .collect(),
            ..Plan::default()
        };
    }
    fn copy_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        let result = self.copy(entry, sink, progress);
        self.entry_error = matches!(
            result,
            Err(ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_))
        );
        if let Err(e) = &result {
            self.failed = Some(e.clone());
        }
        result
    }
    fn resume_after_entry_error(&mut self) -> bool {
        if !std::mem::take(&mut self.entry_error) {
            return false;
        }
        self.failed = None;
        true
    }
    fn totals(&self) -> StreamTotals {
        self.totals
    }
    fn download_mark(&self) -> Result<Option<DownloadMark>, ArchiveError> {
        self.session.origin.mark()
    }
    fn finish(self: Box<Self>) -> Result<StreamTotals, ArchiveError> {
        self.check()?;
        self.session.check()?;
        Ok(self.totals)
    }
}
