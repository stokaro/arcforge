//! InstallShield cabinets, `ISc(` (#1016): a list of files, in `data1.hdr`
//! or at the start of `data1.cab`, and their data in `data1.cab`,
//! `data2.cab` and so on. No Microsoft cabinet has this form.

mod data;
mod header;
pub(super) mod set;

use std::collections::{BTreeSet, HashMap};
use std::io::Read;
use std::sync::Arc;

use sha2::{Digest, Sha256};

use super::{CAB, DEFLATE, STORED, attributes, invalid};
use crate::archive::container::EntryChecksum;
use crate::archive::derived::dos_time;
use crate::archive::members::{Costs, Decoded, MemberFormat, MemberSession, entries, hex};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::{ArchiveContents, OpenedArchive};
use crate::archive::source::{Beside, Parts, ReadMeter, ReadSource, SetSource, SidecarKind};
use crate::archive::tar::part;
use crate::archive::{
    ArchiveEntry, ArchiveError, ArchiveLimits, CancellationToken, EntryFacts, EntryId, EntryKind,
    FilenameChoice, FilenamePolicy, FormatDetail, ModifiedTime, OpenPhase, OpenProgress,
    OpenProgressSink, ProviderMetadataProperties,
};
use data::{Piece, Stored};
use header::{COMMON, COMPRESSED, Common, Contents, Data, Header, Listed, SPLIT};
use set::{SetName, VOLUME_HEAD, Volume};

/// Media of 1.44 MB each for a set of 5 GB.
const MAX_VOLUMES: usize = 4096;

pub(super) fn recognizes(prefix: &[u8]) -> bool {
    prefix.starts_with(header::SIGNATURE)
}

/// Where the data of a file starts.
#[derive(Clone, Debug)]
enum Place {
    /// In this volume.
    Volume(u32),
    /// In a file of its own beside the set.
    Loose { at: u64, length: u64, path: String },
    /// Why it is not read.
    Refused(String),
}

#[derive(Debug)]
struct Set {
    common: Common,
    major: u32,
    unicode: bool,
    files: Vec<Listed>,
    groups: Vec<Vec<u8>>,
    /// The folder a group is shown as.
    folders: Vec<Vec<u8>>,
    places: Vec<Place>,
    volumes: HashMap<u32, Result<Volume, String>>,
    names: Vec<String>,
    placeholders: u64,
    damage: Vec<String>,
    warnings: Vec<String>,
    /// How many records the list has. A volume counts by them.
    records: u32,
    /// The files that lie beside the set, which are not its own.
    shared: Option<Arc<Parts>>,
}

/// The state of an open.
struct Opening<'a> {
    beside: Beside<'a>,
    source: SetSource,
    selected: Arc<dyn ReadSource>,
    selected_name: String,
    /// Where each file that is open starts, by its name in lowercase.
    open: HashMap<String, (u64, Arc<dyn ReadSource>)>,
    name: SetName,
    meter: &'a ReadMeter,
    limits: &'a ArchiveLimits,
    cancel: &'a CancellationToken,
    hash: Sha256,
}

impl Opening<'_> {
    fn reader(&self, source: &Arc<dyn ReadSource>) -> BudgetReader {
        BudgetReader::over_source(
            Arc::clone(source),
            Some(self.meter.clone()),
            self.limits,
            self.cancel,
        )
    }

    /// The first bytes of a file, `length` of them if it has so many.
    fn head(&self, source: &Arc<dyn ReadSource>, length: usize) -> Result<Vec<u8>, ArchiveError> {
        let mut head = vec![0; source.len().min(length as u64) as usize];
        self.reader(source).read_exact(&mut head)?;
        Ok(head)
    }

    /// Open a file of the set once, and return where it starts.
    fn file(
        &mut self,
        kind: SidecarKind,
        path: &[String],
    ) -> Result<(u64, Arc<dyn ReadSource>), ArchiveError> {
        let key = path.join("/").to_lowercase();
        if let Some((at, source)) = self.open.get(&key) {
            return Ok((*at, Arc::clone(source)));
        }
        let source = if key == self.selected_name.to_lowercase() {
            Arc::clone(&self.selected)
        } else {
            self.beside.open(kind, path)?
        };
        let at = self.source.push(Arc::clone(&source))?;
        self.hash.update(source.len().to_le_bytes());
        self.open.insert(key, (at, Arc::clone(&source)));
        Ok((at, source))
    }

    /// The list of the set, from the file that has it.
    fn list(&mut self) -> Result<Header, ArchiveError> {
        let read = |this: &mut Self, source: &Arc<dyn ReadSource>, common| {
            let mut reader = this.reader(source);
            Header::read(&mut reader, common, this.limits, &mut this.hash)
        };
        let selected = Arc::clone(&self.selected);
        let head = self.head(&selected, COMMON)?;
        let common = Common::parse(&head).ok_or_else(|| invalid("it has no valid header"))?;
        if common.has_list() {
            // The same file is the first volume when the set has no header
            // file.
            let name = self.selected_name.clone();
            self.file(SidecarKind::Header, &[name])?;
            return read(self, &selected, common);
        }
        let wanted = self.name.header();
        let missing = match self.file(SidecarKind::Header, std::slice::from_ref(&wanted)) {
            Ok((_, source)) => {
                let head = self.head(&source, COMMON)?;
                let common = Common::parse(&head).filter(|common| common.has_list());
                return match common {
                    Some(common) => read(self, &source, common),
                    None => Err(invalid(format!("“{wanted}” has no list of files"))),
                };
            }
            Err(error @ ArchiveError::MissingSidecar { .. }) => error,
            Err(error) => return Err(error),
        };
        // Sets from before version 5 have no header file.
        let first = self.name.cabinet(1);
        match self.file(SidecarKind::Volume { index: 0 }, &[first]) {
            Ok((_, source)) => {
                let head = self.head(&source, COMMON)?;
                if let Some(common) = Common::parse(&head).filter(|common| common.has_list()) {
                    return read(self, &source, common);
                }
            }
            Err(ArchiveError::MissingSidecar { .. }) => {}
            Err(error) => return Err(error),
        }
        if self.beside.asks() {
            return Err(missing);
        }
        Err(ArchiveError::Unsupported(format!(
            "“{}” is one volume of an InstallShield cabinet. The list of its files is in “{wanted}”, which is not beside it.",
            self.selected_name
        )))
    }

    /// Volume `number`, or why it cannot be read.
    fn volume(&mut self, number: u32, major: u32) -> Result<Result<Volume, String>, ArchiveError> {
        self.cancel.check()?;
        let index = u64::from(number).saturating_sub(1);
        // A set in one file can have any name.
        let name = if self.name.volume && self.name.number == number {
            self.selected_name.clone()
        } else {
            self.name.cabinet(number)
        };
        match self.file(SidecarKind::Volume { index }, std::slice::from_ref(&name)) {
            Ok((at, source)) => {
                let head = self.head(&source, VOLUME_HEAD)?;
                self.hash.update(&head);
                Volume::parse(&head, at, source.len(), major)
                    .map(Ok)
                    .ok_or_else(|| invalid(format!("“{name}” is not a volume of this set")))
            }
            Err(ArchiveError::MissingSidecar { .. }) if !self.beside.asks() => {
                Ok(Err(format!("“{name}” is missing")))
            }
            Err(error) => Err(error),
        }
    }
}

impl Set {
    fn read(opening: &mut Opening<'_>, policy: &FilenamePolicy) -> Result<Self, ArchiveError> {
        let header = opening.list()?;
        let reader = opening.reader(&opening.selected);
        let Contents {
            files,
            groups,
            placeholders,
            damage,
        } = header.contents(&reader, opening.limits)?;
        let mut set = Self {
            common: header.common,
            major: header.major,
            unicode: header.unicode(),
            folders: groups
                .iter()
                .map(|name| folder(name, header.unicode()))
                .collect(),
            groups,
            places: Vec::with_capacity(files.len()),
            files,
            volumes: HashMap::new(),
            names: Vec::new(),
            placeholders,
            damage,
            warnings: Vec::new(),
            records: header.files,
            shared: None,
        };
        let mut present = opening.name.volumes(&mut opening.beside)?;
        if opening.name.volume {
            present.insert(opening.name.number);
        }
        present.remove(&0);
        if present.len() > MAX_VOLUMES {
            return Err(ArchiveError::LimitExceeded(format!(
                "more than {MAX_VOLUMES} volumes of an InstallShield cabinet"
            )));
        }
        if set.major <= 5 {
            // Each volume says which files it has.
            for &number in &present {
                set.load(opening, number)?;
            }
        }
        for index in 0..set.files.len() {
            opening.cancel.check()?;
            let place = set.place(opening, index, policy)?;
            set.places.push(place);
        }
        let mut missing: Vec<&str> = set
            .volumes
            .values()
            .filter_map(|volume| volume.as_ref().err().map(String::as_str))
            .collect();
        missing.sort_unstable();
        set.warnings.extend(
            missing
                .into_iter()
                .map(|reason| format!("{reason}. The files in it are listed and cannot be read.")),
        );
        let mut numbers: Vec<u32> = set
            .volumes
            .iter()
            .filter(|(_, volume)| volume.is_ok())
            .map(|(&number, _)| number)
            .collect();
        numbers.sort_unstable();
        set.names = numbers
            .into_iter()
            .map(|number| opening.name.cabinet(number))
            .collect();
        if set.loose() > 0 {
            set.shared = opening.beside.parts();
        }
        Ok(set)
    }

    fn loose(&self) -> usize {
        let loose = |place: &&Place| matches!(place, Place::Loose { .. });
        self.places.iter().filter(loose).count()
    }

    /// Open volume `number` if it is not open yet.
    fn load(&mut self, opening: &mut Opening<'_>, number: u32) -> Result<(), ArchiveError> {
        if !self.volumes.contains_key(&number) {
            if self.volumes.len() == MAX_VOLUMES {
                return Err(ArchiveError::LimitExceeded(format!(
                    "more than {MAX_VOLUMES} volumes of an InstallShield cabinet"
                )));
            }
            let volume = opening.volume(number, self.major)?;
            self.volumes.insert(number, volume);
        }
        Ok(())
    }

    fn volume(&self, number: u32) -> Result<&Volume, String> {
        match self.volumes.get(&number) {
            Some(Ok(volume)) => Ok(volume),
            Some(Err(reason)) => Err(reason.clone()),
            None => Err(format!("volume {number} is not open")),
        }
    }

    /// Before version 6, a volume says which files it has. This is the first
    /// one that has record `index`, or the one that should have it.
    fn holder(&self, index: u32) -> u32 {
        let found = self
            .volumes
            .iter()
            .filter_map(|(&number, volume)| Some((number, volume.as_ref().ok()?)));
        let first = found
            .clone()
            .filter(|(_, volume)| volume.has(index))
            .map(|(number, _)| number)
            .min();
        let Some(first) = first else {
            return found
                .filter(|(_, volume)| volume.last < index)
                .map(|(number, _)| number)
                .max()
                .unwrap_or(0)
                .saturating_add(1);
        };
        // A volume can count the file after its last one, of which it has no
        // byte.
        match (self.volume(first), self.volume(first.saturating_add(1))) {
            (Ok(volume), Ok(next))
                if volume.last == index && volume.last_part.1 == 0 && next.first == index =>
            {
                first + 1
            }
            _ => first,
        }
    }

    /// Find where the data of file `index` starts, and open what it needs.
    fn place(
        &mut self,
        opening: &mut Opening<'_>,
        index: usize,
        policy: &FilenamePolicy,
    ) -> Result<Place, ArchiveError> {
        let data = self.files[index].data.clone();
        if data.unknown_flags() != 0 {
            return Ok(Place::Refused(format!(
                "The file has the flags {:#x}, which ArcForge does not know. It can be encrypted.",
                data.unknown_flags()
            )));
        }
        let mut number = match data.volume {
            Some(number) => u32::from(number),
            None => self.holder(data.index),
        };
        if number == 0 {
            // Damaged: volumes count from 1. The read says so.
            return Ok(Place::Volume(0));
        }
        self.load(opening, number)?;
        let first = number;
        if self.major < 5
            && data.stored() > 0
            && self.volume(first).is_ok_and(|v| v.length == data.offset)
        {
            return self.loose_place(opening, index, policy);
        }
        // Open each volume that a split file goes on in.
        let mut left = data.stored();
        while let Ok(volume) = self.volume(number) {
            if number == first && !self.splits(&data, volume) {
                break;
            }
            let part = if number == first {
                volume.last_part.1
            } else {
                volume.first_part.1
            };
            left = left.saturating_sub(part);
            if left == 0 || part == 0 || number == u32::from(u16::MAX) {
                break;
            }
            number += 1;
            self.load(opening, number)?;
        }
        Ok(match self.volume(number) {
            Ok(_) => Place::Volume(first),
            Err(reason) => Place::Refused(format!("The file is not complete: {reason}.")),
        })
    }

    /// Whether the file goes on in the volume after `volume`. Version 5 does
    /// not flag it: the volume then has less than the whole file. The last
    /// file of the set is not split, whatever its part says.
    fn splits(&self, data: &Data, volume: &Volume) -> bool {
        data.flags & SPLIT != 0
            || self.major <= 5
                && volume.last == data.index
                && data.index + 1 < self.records
                && volume.last_part.1 != 0
                && volume.last_part.1 != data.stored()
    }

    /// Media with loose files have a cabinet without data. The packed bytes
    /// are in a file with the name and the length of the unpacked one:
    /// padded, or cut inside the last empty block, to reach it.
    fn loose_place(
        &self,
        opening: &mut Opening<'_>,
        index: usize,
        policy: &FilenamePolicy,
    ) -> Result<Place, ArchiveError> {
        let file = &self.files[index];
        let mut name = part::resolve(
            &file.path,
            self.unicode,
            policy.choice_for(index as EntryId),
        );
        name.separate_backslashes();
        let path: Vec<String> = name
            .display
            .split('/')
            .filter(|part| !part.is_empty())
            .map(str::to_owned)
            .collect();
        let shown = path.join("/");
        match opening.file(SidecarKind::Loose, &path) {
            Ok((at, source)) => Ok(Place::Loose {
                at,
                length: source.len(),
                path: shown,
            }),
            Err(ArchiveError::MissingSidecar { .. }) => Ok(Place::Refused(format!(
                "The file lies beside the cabinet, as “{shown}”, and is missing."
            ))),
            Err(ArchiveError::SidecarDenied { reason, .. }) => Ok(Place::Refused(format!(
                "The file lies beside the cabinet, as “{shown}”, and is not read: {reason}."
            ))),
            Err(error) => Err(error),
        }
    }

    fn file(&self, id: EntryId) -> Option<(&Listed, &Place)> {
        let index = usize::try_from(id).ok()?;
        Some((self.files.get(index)?, self.places.get(index)?))
    }

    /// The pieces of the stored bytes of a file, and the volumes they are in.
    fn pieces(&self, data: &Data, place: &Place) -> Result<(Vec<Piece>, u32), ArchiveError> {
        let size = data.stored();
        let mut number = match place {
            Place::Volume(number) => *number,
            Place::Loose { at, length, .. } => {
                let length = size.min(*length);
                return Ok((vec![Piece { at: *at, length }], 0));
            }
            Place::Refused(reason) => return Err(ArchiveError::Unsupported(reason.clone())),
        };
        let outside = || invalid("the data of a file lies outside its volume");
        let piece = |volume: &Volume, offset: u64, length: u64| {
            let end = offset.checked_add(length).ok_or_else(outside)?;
            if offset < COMMON as u64 || end > volume.length {
                return Err(outside());
            }
            Ok(Piece {
                at: volume.at + offset,
                length,
            })
        };
        let volume = self.volume(number).map_err(invalid)?;
        if !self.splits(data, volume) {
            return Ok((vec![piece(volume, data.offset, size)?], number));
        }
        let mut pieces = Vec::new();
        let mut left = size;
        loop {
            let volume = self.volume(number).map_err(invalid)?;
            let (offset, length) = if pieces.is_empty() {
                volume.last_part
            } else {
                volume.first_part
            };
            if length == 0 || length > left {
                return Err(invalid("the parts of a split file do not add up"));
            }
            pieces.push(piece(volume, offset, length)?);
            left -= length;
            if left == 0 {
                return Ok((pieces, number));
            }
            number += 1;
        }
    }

    fn version(&self) -> String {
        match self.major {
            0 => format!("before 5 ({:#010x})", self.common.version),
            major => format!("{major} ({:#010x})", self.common.version),
        }
    }

    fn checked_files(&self) -> usize {
        let checked = |file: &&Listed| file.data.md5.is_some();
        self.files.iter().filter(checked).count()
    }
}

/// A group is no folder of the set, so its name can have characters that a
/// folder of Windows cannot, as `<Support>English Files` does.
fn folder(name: &[u8], unicode: bool) -> Vec<u8> {
    // In a name of two-byte characters, the second byte can be a backslash
    // or a bar.
    let plain = unicode || name.is_ascii();
    let mut folder: Vec<u8> = name
        .iter()
        .map(|&byte| match byte {
            0..0x20 | b'<' | b'>' | b':' | b'"' | b'/' | b'?' | b'*' => b'_',
            b'\\' | b'|' if plain => b'_',
            byte => byte,
        })
        .collect();
    for byte in folder.iter_mut().rev() {
        if !matches!(byte, b'.' | b' ') {
            break;
        }
        *byte = b'_';
    }
    folder
}

impl MemberFormat for Set {
    const NAME: &'static str = "InstallShield";
    const CHECKSUMS: bool = false;
    type State = ();

    fn costs(&self, id: EntryId) -> Option<Costs> {
        let (file, _) = self.file(id)?;
        Some(Costs {
            size: Some(file.data.size),
            packed: file.data.stored(),
            memory: data::MEMORY,
            before: 0,
        })
    }

    fn is_directory(&self, _id: EntryId) -> bool {
        false
    }

    fn refusal(&self, id: EntryId) -> Option<&str> {
        match self.file(id)?.1 {
            Place::Refused(reason) => Some(reason),
            _ => None,
        }
    }

    fn checked(&self, id: EntryId) -> bool {
        self.file(id)
            .is_some_and(|(file, _)| file.data.md5.is_some())
    }

    fn decode(
        &self,
        id: EntryId,
        (): &mut (),
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let (file, place) = self.file(id).ok_or(ArchiveError::EntryNotFound(id))?;
        reader.check()?;
        let (pieces, _) = self.pieces(&file.data, place)?;
        data::decode(
            Stored::new(reader, pieces, file.data.flags),
            &file.data,
            self.major,
            output,
        )
    }

    fn properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let mut details = Vec::new();
        let mut detail = |label, value: String| {
            if !value.is_empty() {
                details.push(FormatDetail::new(label, value));
            }
        };
        match entry {
            None => {
                detail("InstallShield version", self.version());
                detail("Volumes", self.names.join(", "));
                detail(
                    "File groups",
                    self.groups
                        .iter()
                        .map(|name| shown(name, self.unicode))
                        .collect::<Vec<_>>()
                        .join(", "),
                );
                let loose = self.loose();
                if loose > 0 {
                    detail("Files beside the cabinet", loose.to_string());
                }
                if self.placeholders > 0 {
                    detail("Records without a file", self.placeholders.to_string());
                }
                let methods: BTreeSet<&str> = self.files.iter().map(codec).collect();
                detail(
                    "Methods",
                    methods.into_iter().collect::<Vec<_>>().join(", "),
                );
                detail("Checks", self.checks().join(" "));
            }
            Some(id) => {
                if let Some((file, place)) = self.file(id) {
                    if let Some(group) = file.group.and_then(|g| self.groups.get(g as usize)) {
                        detail("File group", shown(group, self.unicode));
                    }
                    detail("Attributes", attributes(file.attributes));
                    detail("Data", self.located(&file.data, place));
                }
            }
        }
        ProviderMetadataProperties {
            header_encrypted: entry.is_none().then_some(false),
            volume_count: entry
                .is_none()
                .then(|| self.names.len().try_into().unwrap_or(u32::MAX).max(1)),
            decoded_comment: None,
            comment_encoding: None,
            format_details: details,
        }
    }

    fn checks(&self) -> Vec<String> {
        let (checked, all) = (self.checked_files(), self.files.len());
        vec![if checked == 0 {
            "The cabinet has no checksums. Reading a file compares only its size with the one in the list.".into()
        } else if checked == all {
            "Each file has an MD5, which is compared when the file is read.".into()
        } else {
            format!(
                "{checked} of the {all} files have an MD5, which is compared when a file is read. For the others only the size is compared."
            )
        }]
    }

    fn count(&self) -> usize {
        self.files.len()
    }

    fn entry(&self, id: EntryId, policy: &FilenamePolicy) -> Option<ArchiveEntry> {
        let (file, _) = self.file(id)?;
        Some(self.listed(file, id, policy))
    }

    fn damage(&self) -> Option<String> {
        (!self.damage.is_empty()).then(|| self.damage.join("; "))
    }

    fn shared_inputs(&self) -> Option<&Parts> {
        self.shared.as_deref()
    }
}

fn codec(file: &Listed) -> &'static str {
    if file.data.flags & COMPRESSED == 0 {
        STORED
    } else {
        DEFLATE
    }
}

fn shown(name: &[u8], unicode: bool) -> String {
    part::resolve(name, unicode, FilenameChoice::default()).display
}

impl Set {
    /// Where the data of a file is, for Info.
    fn located(&self, data: &Data, place: &Place) -> String {
        match place {
            Place::Loose { path, .. } => format!("Beside the cabinet, as “{path}”"),
            Place::Refused(reason) => reason.clone(),
            Place::Volume(first) => match self.pieces(data, place) {
                Ok((_, last)) if last > *first => format!("Volumes {first} to {last}"),
                _ => format!("Volume {first}"),
            },
        }
    }

    fn listed(&self, file: &Listed, id: EntryId, policy: &FilenamePolicy) -> ArchiveEntry {
        let mut raw = Vec::new();
        if let Some(folder) = file
            .group
            .and_then(|group| self.folders.get(group as usize))
            && !folder.is_empty()
        {
            raw.extend_from_slice(folder);
            raw.push(b'\\');
        }
        raw.extend_from_slice(&file.path);
        let mut name = part::resolve(&raw, self.unicode, policy.choice_for(id));
        name.separate_backslashes();
        let (dos_seconds, modified) = dos_time(file.date, file.time);
        let packed = file.data.stored();
        ArchiveEntry {
            id,
            raw_name_hex: hex(&raw),
            raw_local_name_hex: hex(&raw),
            raw_extra_hex: String::new(),
            raw_local_extra_hex: String::new(),
            raw_comment_hex: String::new(),
            flags: 0,
            local_flags: 0,
            compressed_size: packed,
            size: file.data.size,
            compression_method: 0,
            crc32: 0,
            kind: EntryKind::File,
            unix_mode: None,
            posix_permissions: None,
            is_directory: false,
            encrypted: false,
            local_header_offset: file.at,
            modified,
            modified_time: ModifiedTime {
                utc_seconds: None,
                dos_seconds,
            },
            warnings: Vec::new(),
            container: EntryFacts {
                size: Some(file.data.size),
                packed_size: Some(packed),
                checksums: file.data.md5.iter().map(EntryChecksum::md5).collect(),
                codec: Some(codec(file).into()),
            },
            link: None,
            name,
        }
    }
}

/// Open the set that `selected` belongs to.
#[allow(clippy::too_many_arguments)]
pub(super) fn open(
    selected: Arc<dyn ReadSource>,
    name: &str,
    beside: Beside<'_>,
    meter: &ReadMeter,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<OpenedArchive, ArchiveError> {
    cancel.check()?;
    selected.check_unchanged()?;
    let before = meter.total();
    progress.report(OpenProgress::bytes(OpenPhase::Reading, 0, None));
    let mut opening = Opening {
        beside,
        source: SetSource::new(&selected)?,
        selected: Arc::clone(&selected),
        selected_name: name.to_owned(),
        open: HashMap::new(),
        name: SetName::parse(name),
        meter,
        limits,
        cancel,
        hash: Sha256::new(),
    };
    opening.hash.update(b"ArcForge InstallShield cabinet v1");
    let set = Set::read(&mut opening, policy)?;
    let entries = entries(&set, policy, cancel, progress)?;
    let Opening { source, hash, .. } = opening;
    // A set in one file is read where it is.
    let source: Arc<dyn ReadSource> = if source.count() == 1 {
        selected
    } else {
        Arc::new(source)
    };
    source.check_unchanged()?;
    let uncompressed_size = entries
        .iter()
        .fold(0_u64, |sum, entry| sum.saturating_add(entry.size));
    let mut warnings = Vec::new();
    if let Some(damage) = set.damage() {
        warnings.push(format!("The archive is damaged: {damage}."));
    }
    warnings.extend(set.warnings.iter().cloned());
    Ok(OpenedArchive {
        format: CAB.into(),
        metadata_revision: format!("{:x}", hash.finalize()),
        contents: ArchiveContents {
            entries,
            compressed_size: source.len(),
            uncompressed_size,
            comment_hex: String::new(),
            warnings,
        },
        disabled: Vec::new(),
        session: Arc::new(MemberSession {
            source,
            opened_read: meter.total() - before,
            format: set,
        }),
    })
}
