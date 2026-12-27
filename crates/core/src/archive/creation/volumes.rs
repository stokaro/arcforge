//! Which new archives can be written in several parts, in which way, and
//! what a size chosen for the parts gives.

use std::ffi::OsString;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::{CreateCompression, CreateFormat, CreateOptions, ZipSizeMode};
use crate::archive::destination::DestinationParent;
use crate::archive::extraction::portable_collision_key;
use crate::archive::source::SplitName;
use crate::archive::source::group_digits;
use crate::archive::source::split::os_string_from_bytes;
use crate::archive::source::split_zip::SetName;
use crate::archive::{ArchiveError, NewArchiveInputs};

pub use crate::archive::rar::volume_size_label;

/// The smallest part of a new archive. The ZIP format sets it for its own
/// split archives, and the plain parts take the same.
pub const MIN_VOLUME_SIZE: u64 = 64 * 1024;

/// The largest part of a split ZIP: the ZIP format allows no larger one.
pub const MAX_SPLIT_ZIP_VOLUME_SIZE: u64 = u32::MAX as u64;

/// The most parts of a split ZIP: its records number them, from 0, in two
/// bytes, or in four with ZIP64, and the last number stands for ZIP64.
pub(in crate::archive) fn most_split_zip_volumes(mode: ZipSizeMode) -> u64 {
    #[cfg(test)]
    if let Some(most) = MOST_SPLIT_ZIP_VOLUMES.get() {
        return most;
    }
    match mode {
        ZipSizeMode::Classic => u16::MAX.into(),
        ZipSizeMode::AllowZip64 => u32::MAX.into(),
    }
}

#[cfg(test)]
thread_local! {
    /// The most parts of every split ZIP on this thread.
    pub(in crate::archive) static MOST_SPLIT_ZIP_VOLUMES: std::cell::Cell<Option<u64>> =
        const { std::cell::Cell::new(None) };
}

/// The part sizes the desktop offers, with their labels: removable media
/// and the largest file that FAT32 holds.
pub const VOLUME_SIZES: [(u64, &str); 6] = [
    (100 * 1000 * 1000, "100 MB"),
    (700 * 1000 * 1000, "700 MB (CD)"),
    (1000 * 1000 * 1000, "1 GB"),
    (4_095 * 1024 * 1024, "4 GB (FAT32)"),
    (4_700 * 1000 * 1000, "4.7 GB (DVD)"),
    (25 * 1000 * 1000 * 1000, "25 GB (Blu-ray)"),
];

/// How a new archive is cut into parts.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VolumeKind {
    /// As the format itself defines it: a split ZIP (`name.z01`, `name.z02`
    /// and on, then `name.zip`), or RAR volumes (`name.part1.rar` and on).
    Native,
    /// The finished file cut into pieces with nothing added, as 7-Zip cuts
    /// it: `name.7z.001`, `name.7z.002` and on.
    Numbered,
}

impl VolumeKind {
    pub const ALL: [Self; 2] = [Self::Native, Self::Numbered];

    /// The word in a preset and after `--volume-kind`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Numbered => "numbered",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }
}

/// The parts of a new archive that is not a RAR, whose volumes are part of
/// its own options.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct VolumeOptions {
    /// The most bytes a part holds.
    pub size: u64,
    pub kind: VolumeKind,
}

/// How many parts a new archive probably has.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct VolumeEstimate {
    /// The parts it has if its files do not get smaller.
    pub volumes: u64,
    /// Whether the files are compressed, so there may be fewer.
    pub compressed: bool,
}

impl VolumeEstimate {
    /// "1 part", "About 12 parts", "Up to 12 parts".
    pub fn label(self) -> String {
        match self.volumes {
            1 => "1 part".into(),
            count if self.compressed => format!("Up to {count} parts"),
            count => format!("About {count} parts"),
        }
    }
}

impl CreateFormat {
    /// The ways a new archive in this format can be cut into parts, the
    /// default first. None when it cannot: [`Self::volumes_problem`] says
    /// why.
    pub const fn volume_kinds(self) -> &'static [VolumeKind] {
        match self {
            Self::Zip => &[VolumeKind::Native, VolumeKind::Numbered],
            Self::Rar(_) => &[VolumeKind::Native],
            Self::SevenZip(options) if options.self_extracting => &[],
            Self::SevenZip(_) | Self::Tar(_) | Self::Stream(_) | Self::Cab | Self::Wim(_) => {
                &[VolumeKind::Numbered]
            }
        }
    }

    /// Why a new archive in this format cannot be in several parts.
    pub const fn volumes_problem(self) -> Option<&'static str> {
        if self.volume_kinds().is_empty() {
            Some(
                "a self-extracting archive is one program, which cannot run in parts; create a 7z archive in parts, or a self-extracting archive in one file",
            )
        } else {
            None
        }
    }

    /// The sizes a part of this format can have, in bytes.
    pub const fn volume_sizes(self, kind: VolumeKind) -> RangeInclusive<u64> {
        match (self, kind) {
            // rars refuses a size that cannot hold a volume's headers.
            (Self::Rar(_), _) => 1..=u64::MAX,
            (Self::Zip, VolumeKind::Native) => MIN_VOLUME_SIZE..=MAX_SPLIT_ZIP_VOLUME_SIZE,
            _ => MIN_VOLUME_SIZE..=u64::MAX,
        }
    }

    /// The sizes of [`VOLUME_SIZES`] that a part of this format can have.
    pub fn suggested_volume_sizes(
        self,
        kind: VolumeKind,
    ) -> impl Iterator<Item = (u64, &'static str)> {
        let sizes = self.volume_sizes(kind);
        VOLUME_SIZES
            .into_iter()
            .filter(move |(size, _)| sizes.contains(size))
    }

    /// Why this format cannot have parts of `size` bytes cut as `kind`
    /// says.
    pub fn volume_problem(self, volumes: VolumeOptions) -> Option<String> {
        let VolumeOptions { size, kind } = volumes;
        if let Some(problem) = self.volumes_problem() {
            return Some(problem.into());
        }
        if !self.volume_kinds().contains(&kind) {
            return Some(match kind {
                VolumeKind::Native => format!(
                    "a .{} archive has no parts of its own format; choose numbered parts, such as name.{0}.001",
                    self.extension()
                ),
                VolumeKind::Numbered => format!(
                    "a .{} archive is written in its own volumes, not in numbered parts",
                    self.extension()
                ),
            });
        }
        let sizes = self.volume_sizes(kind);
        if size < *sizes.start() {
            Some(format!(
                "a part holds at least {}",
                volume_size_label(*sizes.start())
            ))
        } else if size > *sizes.end() {
            Some(format!(
                "a part of a split ZIP holds at most {} bytes; choose a smaller size, or numbered parts (name.zip.001)",
                sizes.end()
            ))
        } else {
            None
        }
    }
}

impl CreateOptions {
    /// The parts the new archive is written in, for every format.
    pub fn volumes(&self) -> Option<VolumeOptions> {
        match self.format {
            CreateFormat::Rar(rar) => rar.volume_size.map(|size| VolumeOptions {
                size,
                kind: VolumeKind::Native,
            }),
            _ => self.volumes,
        }
    }

    /// Write the archive in parts, or with `None` as one file. A kind that
    /// the format does not have is kept, and refused when the options are
    /// checked.
    pub fn set_volumes(&mut self, volumes: Option<VolumeOptions>) {
        match &mut self.format {
            CreateFormat::Rar(rar) => {
                rar.volume_size = volumes.map(|volumes| volumes.size);
                self.volumes = None;
            }
            _ => self.volumes = volumes,
        }
    }

    /// Take the parts along to another format, which was just set: with its
    /// own names where it does not have the chosen ones, and as one file
    /// where it has no parts of this size.
    pub fn refit_volumes(&mut self) {
        let Some(volumes) = self.volumes.take() else {
            return;
        };
        if let CreateFormat::Rar(rar) = &mut self.format {
            rar.volume_size = rar.volume_size.or(Some(volumes.size));
            return;
        }
        let kinds = self.format.volume_kinds();
        let kind = if kinds.contains(&volumes.kind) {
            Some(volumes.kind)
        } else {
            kinds.first().copied()
        };
        self.volumes = kind
            .map(|kind| VolumeOptions { kind, ..volumes })
            .filter(|volumes| self.format.volume_problem(*volumes).is_none());
    }

    /// Why the chosen parts are not possible.
    pub fn volumes_problem(&self) -> Option<String> {
        if self.volumes.is_some() && matches!(self.format, CreateFormat::Rar(_)) {
            return Some("a RAR has its volume size in its own options".into());
        }
        self.format.volume_problem(self.volumes()?)
    }

    /// Why the archive of `inputs` cannot be in the chosen parts, where that
    /// shows before it is written: stored files that make more parts than a
    /// split ZIP can number. Compressed files say it once they are written.
    pub fn volume_count_problem(&self, inputs: &NewArchiveInputs) -> Option<String> {
        let volumes = self.volumes()?;
        if self.format != CreateFormat::Zip
            || volumes.kind != VolumeKind::Native
            || self.compresses()
        {
            return None;
        }
        let bytes = inputs.staged().fold(0_u64, |total, (name, input)| {
            // The local and the central header with the name in both.
            total
                .saturating_add(input.size)
                .saturating_add(76 + 2 * name.len() as u64)
        });
        let least = bytes.div_ceil(volumes.size.max(1));
        let most = most_split_zip_volumes(self.size_mode);
        (least > most).then(|| {
            format!(
                "these files need at least {} parts of {}, and a split ZIP{} has at most {}; choose a larger part size",
                group_digits(least),
                volume_size_label(volumes.size),
                match self.size_mode {
                    ZipSizeMode::Classic => " without ZIP64",
                    ZipSizeMode::AllowZip64 => "",
                },
                group_digits(most),
            )
        })
    }

    /// How many parts the archive of `inputs` probably has. `None` for one
    /// file.
    pub fn volume_estimate(&self, inputs: &NewArchiveInputs) -> Option<VolumeEstimate> {
        let size = self.volumes()?.size;
        let mut total = 1024_u64;
        for (name, input) in inputs.staged() {
            total = total
                .saturating_add(input.size)
                .saturating_add(self.entry_overhead(name.len() as u64, input.size));
        }
        Some(VolumeEstimate {
            volumes: total.div_ceil(size.max(1)).max(1),
            compressed: self.compresses(),
        })
    }

    /// What an entry takes besides its data, roughly.
    fn entry_overhead(&self, name: u64, size: u64) -> u64 {
        match self.format {
            // A header, and the data in blocks of 512 bytes.
            CreateFormat::Tar(_) => 512 + size.next_multiple_of(512) - size,
            // The name is in the local and in the central header.
            CreateFormat::Zip => 120 + 2 * name,
            _ => 32 + 2 * name,
        }
    }

    pub(super) fn compresses(&self) -> bool {
        match self.format {
            CreateFormat::Zip => self.compression != CreateCompression::Stored,
            CreateFormat::Stream(_) => true,
            CreateFormat::Rar(rar) => rar.level != 0,
            CreateFormat::Cab => false,
            CreateFormat::Wim(wim) => {
                wim.compression != crate::archive::wim::WimCompression::Stored
            }
            CreateFormat::SevenZip(sevenz) => sevenz.level != 0,
            CreateFormat::Tar(tar) => tar.compression.is_some(),
        }
    }

    /// The file name of part `index`, from 1, of the `total` parts that the
    /// new archive `destination` has. `None` for one file, for a name that
    /// has no such parts, and for a part past the last.
    pub fn volume_name(&self, destination: &Path, index: u64, total: u64) -> Option<PathBuf> {
        if index == 0 || index > total {
            return None;
        }
        let volumes = self.volumes()?;
        if let CreateFormat::Rar(rar) = self.format {
            return crate::archive::rar::volume_file_name(destination, rar.version, index, total);
        }
        VolumeSet::new(destination, volumes.kind)
            .ok()
            .map(|set| destination.with_file_name(set.name(index, total)))
    }
}

/// The files in the folder of the new archive `destination` that have a
/// name its parts can take, in the order of their numbers: parts of an
/// earlier archive with the same name. Nothing replaces them, and one with
/// a higher number than the new archive has parts would be read as its next
/// part. So a create in parts refuses to start beside one, with
/// [`ArchiveError::EarlierVolumes`], or for a RAR with
/// [`ArchiveError::DestinationExists`]. Names count as the same in any case
/// and Unicode form. Empty for an archive of one file.
pub fn earlier_volumes(
    destination: &Path,
    options: &CreateOptions,
) -> Result<Vec<PathBuf>, ArchiveError> {
    let Some(volumes) = options.volumes() else {
        return Ok(Vec::new());
    };
    let target = DestinationParent::open_file(
        destination,
        "choose a name for the archive in an existing folder",
    )?;
    let names = match options.format {
        CreateFormat::Rar(rar) => crate::archive::rar::volume_names_taken(&target, &rar)?,
        _ => VolumeSet::new(&target.path, volumes.kind)?.taken(&target)?,
    };
    Ok(names
        .into_iter()
        .map(|name| target.parent_path.join(name))
        .collect())
}

/// The names of the parts of one new archive.
#[derive(Clone, Debug)]
pub(in crate::archive) enum VolumeSet {
    /// `name.z01` and on, and `name.zip` for the last.
    SplitZip(SetName),
    /// `name.7z.001` and on, of the archive `name.7z`.
    Numbered(SplitName),
}

impl VolumeSet {
    /// The set of the new archive that the user named `destination`:
    /// `name.7z`, or `name.7z.001`, the first of its parts.
    pub(in crate::archive) fn new(
        destination: &Path,
        kind: VolumeKind,
    ) -> Result<Self, ArchiveError> {
        let leaf = destination
            .file_name()
            .ok_or_else(|| ArchiveError::InvalidDestination("the archive has no name".into()))?;
        match kind {
            VolumeKind::Native => SetName::parse(destination)
                .filter(|name| !name.numbered())
                .map(Self::SplitZip)
                .ok_or_else(|| {
                    ArchiveError::InvalidDestination(
                        "the last part of a split ZIP is name.zip; choose a name that ends in .zip, or numbered parts".into(),
                    )
                }),
            VolumeKind::Numbered => {
                let named = SplitName::parse(destination)
                    .filter(|name| name.index == 1 && name.part(1) == leaf);
                let first = named.or_else(|| {
                    let mut first = leaf.to_owned();
                    first.push(".001");
                    SplitName::parse(Path::new(&first))
                });
                first.map(Self::Numbered).ok_or_else(|| {
                    ArchiveError::InvalidDestination("the archive has no name".into())
                })
            }
        }
    }

    /// The file name of part `index`, from 1, of `total`.
    pub(in crate::archive) fn name(&self, index: u64, total: u64) -> OsString {
        match self {
            Self::SplitZip(name) if index >= total => name.last(),
            Self::SplitZip(name) => name.part_number(index),
            Self::Numbered(first) => first.part(index),
        }
    }

    /// The file name of the archive as one file.
    pub(in crate::archive) fn archive(&self) -> OsString {
        match self {
            Self::SplitZip(name) => name.last(),
            Self::Numbered(first) => os_string_from_bytes(first.joined_bytes().to_vec()),
        }
    }

    /// The number of the part of this set that is named `name`, in any
    /// case, with the last part of a split ZIP after all others.
    fn number_of(&self, name: &Path) -> Option<u64> {
        match self {
            Self::SplitZip(ours) => SetName::parse(name)
                .filter(|theirs| same_name(theirs.stem(), ours.stem()))
                .map(|theirs| theirs.number().unwrap_or(u64::MAX)),
            Self::Numbered(first) => SplitName::parse(name)
                .filter(|theirs| same_name(theirs.joined_bytes(), first.joined_bytes()))
                .map(|theirs| theirs.index),
        }
    }

    /// The names in the destination's folder that a part of this set can
    /// have, in the order of their numbers.
    pub(in crate::archive) fn taken(
        &self,
        target: &DestinationParent,
    ) -> Result<Vec<OsString>, ArchiveError> {
        let mut taken = Vec::new();
        for entry in target.parent.entries()? {
            let name = entry?.file_name();
            if let Some(number) = self.number_of(Path::new(&name)) {
                taken.push((number, name));
            }
        }
        taken.sort();
        Ok(taken.into_iter().map(|(_, name)| name).collect())
    }
}

/// Whether two names are one on a disk that ignores case or the form of
/// Unicode text.
fn same_name(left: &[u8], right: &[u8]) -> bool {
    match (std::str::from_utf8(left), std::str::from_utf8(right)) {
        (Ok(left), Ok(right)) => portable_collision_key(left) == portable_collision_key(right),
        _ => left.eq_ignore_ascii_case(right),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::rar::{RarVersion, RarWriteOptions};
    use crate::archive::sevenz::SevenZipWriteOptions;

    fn zip(kind: VolumeKind, size: u64) -> CreateOptions {
        CreateOptions {
            volumes: Some(VolumeOptions { size, kind }),
            ..CreateOptions::default()
        }
    }

    fn name(options: &CreateOptions, path: &str, index: u64, total: u64) -> Option<String> {
        options
            .volume_name(Path::new(path), index, total)
            .map(|path| path.to_string_lossy().replace('\\', "/"))
    }

    #[test]
    fn every_format_says_how_it_can_be_split_or_why_not() {
        let sevenz = CreateFormat::SevenZip(SevenZipWriteOptions::default());
        assert_eq!(
            CreateFormat::Zip.volume_kinds(),
            [VolumeKind::Native, VolumeKind::Numbered]
        );
        assert_eq!(sevenz.volume_kinds(), [VolumeKind::Numbered]);
        assert_eq!(sevenz.volumes_problem(), None);
        let program = CreateFormat::SevenZip(SevenZipWriteOptions {
            self_extracting: true,
            ..SevenZipWriteOptions::default()
        });
        assert!(program.volume_kinds().is_empty());
        assert!(program.volumes_problem().unwrap().contains("one program"));
    }

    #[test]
    fn a_split_zip_has_the_sizes_of_the_zip_format() {
        let problem = |kind, size| zip(kind, size).volumes_problem();
        for kind in VolumeKind::ALL {
            assert!(
                problem(kind, MIN_VOLUME_SIZE - 1)
                    .unwrap()
                    .contains("64 KiB")
            );
            assert_eq!(problem(kind, MIN_VOLUME_SIZE), None);
            assert_eq!(problem(kind, MAX_SPLIT_ZIP_VOLUME_SIZE), None);
        }
        assert!(
            problem(VolumeKind::Native, MAX_SPLIT_ZIP_VOLUME_SIZE + 1)
                .unwrap()
                .contains("4294967295")
        );
        assert_eq!(
            problem(VolumeKind::Numbered, MAX_SPLIT_ZIP_VOLUME_SIZE + 1),
            None
        );
        let offered = |kind| {
            CreateFormat::Zip
                .suggested_volume_sizes(kind)
                .map(|(_, label)| label)
                .collect::<Vec<_>>()
        };
        assert_eq!(offered(VolumeKind::Native).last(), Some(&"4 GB (FAT32)"));
        assert_eq!(offered(VolumeKind::Numbered).len(), VOLUME_SIZES.len());
    }

    #[test]
    fn the_numbers_of_the_parts_grow_past_their_digits() {
        let native = zip(VolumeKind::Native, MIN_VOLUME_SIZE);
        assert_eq!(name(&native, "/x/a.zip", 1, 3).unwrap(), "/x/a.z01");
        assert_eq!(name(&native, "/x/a.zip", 3, 3).unwrap(), "/x/a.zip");
        assert_eq!(name(&native, "/x/a.zip", 1, 1).unwrap(), "/x/a.zip");
        assert_eq!(name(&native, "/x/a.zip", 100, 200).unwrap(), "/x/a.z100");
        assert_eq!(name(&native, "/x/A.ZIP", 2, 3).unwrap(), "/x/A.Z02");
        assert_eq!(name(&native, "/x/a.zip", 4, 3), None);
        assert_eq!(name(&native, "/x/a.jar", 1, 3), None);
        let numbered = zip(VolumeKind::Numbered, MIN_VOLUME_SIZE);
        assert_eq!(name(&numbered, "a.zip", 1, 1).unwrap(), "a.zip.001");
        assert_eq!(name(&numbered, "a.zip", 999, 1000).unwrap(), "a.zip.999");
        assert_eq!(name(&numbered, "a.zip", 1000, 1000).unwrap(), "a.zip.1000");
        assert_eq!(name(&numbered, "a.zip.001", 2, 3).unwrap(), "a.zip.002");
        assert_eq!(name(&numbered, "a.zip.002", 2, 3).unwrap(), "a.zip.002.002");
        assert_eq!(name(&CreateOptions::default(), "a.zip", 1, 1), None);
    }

    #[test]
    fn a_rar_keeps_its_volume_size_in_its_own_options() {
        let mut options = CreateOptions {
            format: CreateFormat::Rar(RarWriteOptions::default()),
            ..CreateOptions::default()
        };
        assert_eq!(options.volumes(), None);
        let volumes = VolumeOptions {
            size: 1 << 20,
            kind: VolumeKind::Native,
        };
        options.set_volumes(Some(volumes));
        assert_eq!(options.volumes(), Some(volumes));
        assert!(matches!(
            options.format,
            CreateFormat::Rar(RarWriteOptions {
                version: RarVersion::Rar5,
                volume_size: Some(1_048_576),
                ..
            })
        ));
        assert_eq!(options.volumes_problem(), None);
        #[cfg(not(arcforge_variant = "unpacker-free"))]
        assert_eq!(
            name(&options, "a.rar", 2, 12).as_deref(),
            Some("a.part02.rar")
        );
        options.set_volumes(None);
        assert_eq!(options.volumes(), None);
    }

    #[test]
    fn parts_of_an_earlier_archive_are_found_by_name() {
        let folder = std::env::temp_dir().join(format!(
            "arcforge-earlier-volumes-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir(&folder).unwrap();
        for name in [
            "a.7z.004",
            "A.7Z.002",
            "a.7z",
            "a.7z.x01",
            "b.7z.001",
            "a.7z.1000",
            "a.z10",
            "a.zip",
            "a.z02",
            "a.zx",
        ] {
            std::fs::write(folder.join(name), b"x").unwrap();
        }
        let found = |name: &str, options: &CreateOptions| {
            earlier_volumes(&folder.join(name), options)
                .unwrap()
                .into_iter()
                .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        let sevenz = CreateOptions {
            format: CreateFormat::SevenZip(SevenZipWriteOptions::default()),
            volumes: Some(VolumeOptions {
                size: MIN_VOLUME_SIZE,
                kind: VolumeKind::Numbered,
            }),
            ..CreateOptions::default()
        };
        assert_eq!(
            found("a.7z", &sevenz),
            ["A.7Z.002", "a.7z.004", "a.7z.1000"]
        );
        assert_eq!(
            found("a.zip", &zip(VolumeKind::Native, MIN_VOLUME_SIZE)),
            ["a.z02", "a.z10", "a.zip"]
        );
        assert!(found("a.zip", &zip(VolumeKind::Numbered, MIN_VOLUME_SIZE)).is_empty());
        assert!(found("a.zip", &CreateOptions::default()).is_empty());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn another_format_takes_the_parts_along_where_it_has_them() {
        let sevenz = |self_extracting| {
            CreateFormat::SevenZip(SevenZipWriteOptions {
                self_extracting,
                ..SevenZipWriteOptions::default()
            })
        };
        let numbered = |size| {
            Some(VolumeOptions {
                size,
                kind: VolumeKind::Numbered,
            })
        };
        let refit = |options: &CreateOptions, format| {
            let mut options = options.clone();
            options.format = format;
            options.refit_volumes();
            assert_eq!(options.volumes_problem(), None);
            options.volumes()
        };
        let split = zip(VolumeKind::Native, 1 << 20);
        assert_eq!(refit(&split, sevenz(false)), numbered(1 << 20));
        assert_eq!(refit(&split, sevenz(true)), None);
        assert_eq!(
            refit(&split, CreateFormat::Rar(RarWriteOptions::default())),
            split.volumes
        );
        let mut large = split;
        large.format = sevenz(false);
        large.volumes = numbered(5 << 30);
        assert_eq!(refit(&large, CreateFormat::Zip), numbered(5 << 30));
    }

    #[test]
    fn an_estimate_says_whether_it_is_a_limit() {
        let label = |volumes, compressed| {
            VolumeEstimate {
                volumes,
                compressed,
            }
            .label()
        };
        assert_eq!(label(1, true), "1 part");
        assert_eq!(label(12, true), "Up to 12 parts");
        assert_eq!(label(12, false), "About 12 parts");
    }
}
