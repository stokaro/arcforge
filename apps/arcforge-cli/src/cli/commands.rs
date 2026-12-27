//! Every command with its arguments and options. What a page says besides is
//! in [`super::pages`].

use std::ffi::OsString;
use std::path::PathBuf;

use arcforge_core::archive::preset::{PresetFormat, PresetKind, PresetLevel};
use arcforge_core::archive::rar::RarRecoveryVolumes;
use arcforge_core::archive::tar::TarVariant;
use arcforge_core::archive::{
    AppleDoubleChoice, ConflictChoice, ConversionFormat, EntryId, ListingFormat, NameChoice,
    UpdateMode, VolumeKind, ZipSizeMode,
};
use clap::{Args, Parser, Subcommand, ValueHint};

use super::args::{
    AffectedCsv, After, Compression, EncodingChoice, EntryLimits, Filter, Global, Inner, Json,
    ListAffected, MemoryLimit, Names, OpenAs, Password, PresetUse, Save, WorkLimits, ZipLimits,
};
use super::completion::Dialect;
use super::values;

/// `afc` and everything after it.
#[derive(Debug, Parser)]
#[command(
    name = "afc",
    disable_help_flag = true,
    disable_help_subcommand = true,
    disable_version_flag = true
)]
pub(crate) struct Cli {
    /// Show the version
    #[arg(short = 'V', long, help_heading = "Global options")]
    pub version: bool,
    #[command(flatten)]
    pub global: Global,
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    Create(Box<Create>),
    Extract(Box<Extract>),
    List(Box<List>),
    Info(Box<Info>),
    Preview(Box<Preview>),
    Test(Box<Test>),
    Hash(Box<Hash>),
    Convert(Box<Convert>),
    Update(Box<Update>),
    Delete(Box<Delete>),
    Rename(Box<Rename>),
    Move(Box<Transfer>),
    Copy(Box<Transfer>),
    Mkdir(Box<Mkdir>),
    Comment(Box<Comment>),
    Password(Box<ChangePassword>),
    #[command(subcommand)]
    Names(NamesCommand),
    Cleanup(Box<Cleanup>),
    #[command(subcommand)]
    Export(Export),
    Inventory(Box<Inventory>),
    #[command(subcommand)]
    Volumes(Volumes),
    Repair(Repair),
    Split(Split),
    Join(Join),
    #[command(subcommand)]
    Preset(Preset),
    #[command(subcommand)]
    Mc(Mc),
    Mount(Mount),
    #[command(subcommand)]
    Quicklook(Quicklook),
    Formats(Formats),
    Commands(Report),
    Doctor(Report),
    Version(Report),
    Completion(Completion),
    Help(Help),
}

impl Command {
    /// Whether the text of a successful run only confirms what was done, so
    /// that `--quiet` leaves it out. A preview is what was asked for.
    pub fn confirms(&self) -> bool {
        match self {
            Self::Create(create) => !create.dry_run,
            Self::Extract(extract) => !extract.dry_run && !extract.list_affected.list_affected,
            Self::Convert(convert) => !convert.dry_run,
            Self::Update(update) => !update.edit.save.dry_run,
            Self::Delete(delete) => {
                !delete.edit.save.dry_run && !delete.list_affected.list_affected
            }
            Self::Rename(rename) => !rename.edit.save.dry_run,
            Self::Move(transfer) | Self::Copy(transfer) => !transfer.edit.save.dry_run,
            Self::Mkdir(mkdir) => !mkdir.edit.save.dry_run,
            Self::Comment(comment) => !comment.edit.save.dry_run,
            Self::Password(change) => !change.edit.save.dry_run,
            Self::Names(NamesCommand::Convert(convert)) => !convert.edit.save.dry_run,
            Self::Cleanup(cleanup) => !cleanup.dry_run,
            Self::Names(NamesCommand::ExportProfile(_))
            | Self::Export(_)
            | Self::Volumes(Volumes::Rebuild(_))
            | Self::Repair(_)
            | Self::Split(_)
            | Self::Join(_) => true,
            Self::Preset(preset) => matches!(
                preset,
                Preset::Import(_) | Preset::Rename(_) | Preset::Duplicate(_) | Preset::Remove(_)
            ),
            Self::Mc(Mc::Menu(McMenu::Install(change) | McMenu::Uninstall(change)))
            | Self::Mc(Mc::View(McView::Uninstall(change))) => !change.dry_run,
            Self::Mc(Mc::View(McView::Install(install))) => !install.dry_run,
            Self::Mc(Mc::View(McView::Prune(_))) => true,
            // A report, or the path of the view that was prepared.
            _ => false,
        }
    }
}

#[derive(Debug, Subcommand)]
pub(crate) enum NamesCommand {
    Preview(Box<NamesPreview>),
    ExportProfile(Box<NamesExportProfile>),
    Convert(Box<NamesConvert>),
}

#[derive(Debug, Subcommand)]
pub(crate) enum Export {
    Listing(Box<ExportListing>),
    Entry(Box<ExportEntry>),
    Message(Box<ExportMessage>),
}

#[derive(Debug, Subcommand)]
pub(crate) enum Volumes {
    Check(VolumesCheck),
    Rebuild(VolumesRebuild),
}

#[derive(Debug, Subcommand)]
pub(crate) enum Preset {
    List(PresetList),
    Show(PresetShow),
    Import(PresetImport),
    Export(PresetExport),
    Rename(PresetRename),
    Duplicate(PresetDuplicate),
    Remove(PresetRemove),
    Default(PresetDefault),
}

#[derive(Debug, Subcommand)]
pub(crate) enum Mc {
    #[command(subcommand)]
    Menu(McMenu),
    #[command(subcommand)]
    View(McView),
}

#[derive(Debug, Subcommand)]
pub(crate) enum McMenu {
    Install(McMenuChange),
    Uninstall(McMenuChange),
}

#[derive(Debug, Subcommand)]
pub(crate) enum McView {
    Install(McViewInstall),
    Uninstall(McMenuChange),
    Prepare(Box<McViewPrepare>),
    Open(McViewOpen),
    Prune(McViewPrune),
}

#[derive(Debug, Subcommand)]
pub(crate) enum Quicklook {
    Status(Report),
}

/// What every command that opens an archive takes.
#[derive(Args, Clone, Debug, Default)]
pub(crate) struct Open {
    #[command(flatten)]
    pub password: Password,
    #[command(flatten)]
    pub open_as: OpenAs,
    #[command(flatten)]
    pub names: Names,
    #[command(flatten)]
    pub work: WorkLimits,
    #[command(flatten)]
    pub memory: MemoryLimit,
}

/// `--scan-entries` of the commands that can do without the directory.
#[derive(Args, Clone, Copy, Debug, Default)]
#[command(next_help_heading = "Opening the archive")]
pub(crate) struct Scan {
    /// Find entries of a damaged ZIP by their own headers
    ///
    /// For a ZIP whose end or directory is missing. What it finds is not
    /// confirmed by a directory. It takes no password and no --open-as, --inner
    /// or --sidecar.
    #[arg(long, conflicts_with_all = ["ask_password", "password_stdin", "open_as", "inner", "sidecar"])]
    pub scan_entries: bool,
}

/// Entries by ID, for a command that takes any number of them.
#[derive(Args, Clone, Debug, Default)]
pub(crate) struct Entries {
    /// Use an entry by ID from list. Repeat to select more
    ///
    /// Cannot be combined with a filter. Two entries with the same name have
    /// different IDs.
    #[arg(
        long,
        value_name = "id",
        value_parser = values::entry(),
        conflicts_with_all = [
            "include", "exclude", "kind", "larger_than", "smaller_than", "older_than",
            "newer_than", "match_case", "filter"
        ]
    )]
    pub entry: Vec<EntryId>,
}

#[derive(Args, Debug)]
pub(crate) struct Mount {
    /// The archive to read
    #[arg(value_name = "archive", required_unless_present_any = ["list", "unmount"], value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: Option<PathBuf>,
    /// List this account's mounted archives
    #[arg(long, conflicts_with_all = ["archive", "unmount", "idle_seconds"])]
    pub list: bool,
    /// Unmount a folder shown by --list
    #[arg(long, value_name = "folder", value_hint = ValueHint::DirPath, value_parser = values::path(), conflicts_with_all = ["archive", "idle_seconds"])]
    pub unmount: Option<PathBuf>,
    /// Allow other apps on this account to read decrypted names and files for this mount only
    #[arg(long, requires = "mount_password", conflicts_with_all = ["list", "unmount"])]
    pub include_protected: bool,
    /// Ask for the archive password in this terminal before mounting
    #[arg(long, group = "mount_password", requires = "include_protected")]
    pub ask_password: bool,
    /// Read one password from a pipe or file on standard input before mounting
    #[arg(long, group = "mount_password", requires = "include_protected")]
    pub password_stdin: bool,
    /// ArcForge supplies a view identity after the password on the same pipe.
    #[arg(long, hide = true, requires = "password_stdin")]
    pub workspace_view_stdin: bool,
    /// Unmount after 1 to 86400 idle seconds. The default is 900
    #[arg(long, value_name = "seconds", default_value_t = 900, value_parser = clap::value_parser!(u64).range(1..=86400))]
    pub idle_seconds: u64,
    #[command(flatten)]
    pub json: Json,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, clap::ValueEnum)]
pub(crate) enum SfxTarget {
    Native,
    #[value(name = "x64")]
    X64,
}

#[derive(Args, Debug)]
pub(crate) struct Create {
    /// The new archive. Its folder must exist
    ///
    /// The suffix chooses the format, such as .zip, .7z, .rar or .tar.gz. With
    /// --each or --preset-destination every argument is an input.
    #[arg(value_name = "archive", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: Option<PathBuf>,
    /// Files and folders to put into it
    ///
    /// A folder brings what is in it.
    #[arg(value_name = "input", value_hint = ValueHint::AnyPath, value_parser = values::path())]
    pub inputs: Vec<PathBuf>,
    /// Write one archive for each input into this folder
    ///
    /// The folder must exist. Needs --format: zip, or a format for one file
    /// such as gzip or xz.
    #[arg(long, value_name = "dir", value_hint = ValueHint::DirPath, value_parser = values::path(), conflicts_with = "preset_destination")]
    pub each: Option<PathBuf>,
    /// Format of the new archive, when the name does not say it
    ///
    /// Without it the longest suffix ArcForge can write decides, so src.tar.gz
    /// is a TAR in gzip. A name with the suffix of another format is an error.
    #[arg(short, long, value_name = "format", value_parser = values::create_format())]
    pub format: Option<PresetFormat>,
    /// How hard to compress
    ///
    /// A higher level is smaller and slower, and 0 stores files in 7z and RAR.
    /// Each format has its own levels: see 'afc help formats'.
    #[arg(long, value_name = "level", value_parser = values::level())]
    pub level: Option<PresetLevel>,
    /// How files in a ZIP or a WIM are stored
    ///
    /// Every program reads a ZIP with deflate. With bzip2 or lzma it is often
    /// smaller, and few programs besides 7-Zip and Python open it.
    #[arg(long, value_name = "method", value_parser = values::compression())]
    pub compression: Option<Compression>,
    /// Whether a ZIP may use ZIP64
    #[arg(long, value_name = "mode", value_parser = values::zip_size())]
    pub size: Option<ZipSizeMode>,
    /// Variant of a TAR
    #[arg(long, value_name = "variant", value_parser = values::tar_variant())]
    pub tar_format: Option<TarVariant>,
    /// Limit the 7z LZMA2 dictionary to a power of two from 4 KiB to 16 MiB
    ///
    /// Small blocks use less. By default the level sets this limit.
    #[arg(long, value_name = "size", value_parser = values::size())]
    pub dictionary_size: Option<u64>,
    /// Choose 1 through 4 compression threads for a 7z LZMA2 stream
    ///
    /// The default is one. Additional workers need memory for independent
    /// chunks and may make the result larger. Use --dry-run to see the cost.
    #[arg(long, value_name = "count")]
    pub threads: Option<u8>,
    /// Group whole 7z files up to this size with --solid
    ///
    /// From 1 byte to 256 MiB. One larger file gets its own block.
    #[arg(long, value_name = "size", value_parser = values::size())]
    pub solid_block_size: Option<u64>,
    /// Compress files together: RAR as one stream, 7z in blocks up to 256 MiB
    #[arg(long)]
    pub solid: bool,
    /// Create a self-extracting 7z archive for Windows
    ///
    /// The .exe extracts into a new folder beside it. Requires --format 7z
    /// and no password. Omit the CPU to use the native program. Use
    /// --self-extracting=x64 for x64 PCs and Windows 11 on Arm.
    #[arg(long, value_enum, num_args=0..=1, require_equals=true, default_missing_value="native", value_name="cpu", conflicts_with_all = ["ask_password", "password_stdin", "preset", "preset_file"])]
    pub self_extracting: Option<SfxTarget>,
    /// Write the archive in volumes of at most this size
    ///
    /// Bytes, or a number with k, m, g, KiB, MiB or GiB, from 64 KiB on. A ZIP
    /// becomes name.z01, name.z02 and name.zip, a RAR 5 name.part01.rar and
    /// on, a RAR 4 name.rar, name.r00 and on, and any other format
    /// name.7z.001, name.7z.002 and on. RAR takes a smaller size too.
    #[arg(long, value_name = "size", value_parser = values::size())]
    pub volume_size: Option<u64>,
    /// Names and layout of the volumes of a ZIP
    ///
    /// native is a split ZIP (name.z01, name.zip), the default. numbered cuts
    /// the ZIP into name.zip.001, name.zip.002 and on, as 7-Zip does. Needs
    /// --volume-size.
    #[arg(long, value_name = "kind", value_parser = values::volume_kind())]
    pub volume_kind: Option<VolumeKind>,
    /// Add a recovery record to a RAR, in percent of its size
    ///
    /// From 1 to 100. It repairs damage of about that size.
    #[arg(long, value_name = "percent", value_parser = values::recovery_record())]
    pub recovery_record: Option<u8>,
    /// Add recovery volumes to a RAR 5 volume set
    ///
    /// A count such as 2, or a percent of the volumes such as 10%. Each can
    /// rebuild one missing or damaged volume. Needs --volume-size.
    #[arg(long, value_name = "count|percent%", value_parser = values::recovery_volumes())]
    pub recovery_volumes: Option<RarRecoveryVolumes>,
    /// Continue without the inputs that cannot be added
    ///
    /// Without it nothing is written when an input has a problem.
    #[arg(long)]
    pub skip_problems: bool,
    /// Show what would be written, and write nothing
    #[arg(short = 'n', long)]
    pub dry_run: bool,
    #[command(flatten)]
    pub filter: Filter,
    #[command(flatten)]
    pub gitignore: GitIgnore,
    #[command(flatten)]
    pub encryption: NewEncryption,
    #[command(flatten)]
    pub preset: PresetUse,
    #[command(flatten)]
    pub preset_destination: PresetDestination,
    #[command(flatten)]
    pub after: After,
    #[command(flatten)]
    pub work: WorkLimits,
    #[command(flatten)]
    pub entry_limits: EntryLimits,
    #[command(flatten)]
    pub memory: MemoryLimit,
    #[command(flatten)]
    pub zip: ZipLimits,
    #[command(flatten)]
    pub json: Json,
}

#[derive(Args, Clone, Copy, Debug, Default)]
#[command(next_help_heading = "Filter")]
pub(crate) struct GitIgnore {
    /// Leave out .git and what .gitignore files name
    ///
    /// What you name yourself goes in all the same.
    #[arg(long)]
    pub gitignore: bool,
}

/// The password of a new archive.
#[derive(Args, Clone, Copy, Debug, Default)]
#[command(next_help_heading = "Password")]
pub(crate) struct NewEncryption {
    /// Encrypt with a password that you type twice
    ///
    /// ZIP, 7z and RAR 5 use AES-256, RAR 4 uses AES-128. The password is not
    /// shown. Cannot be combined with --password-stdin.
    #[arg(long, conflicts_with = "password_stdin")]
    pub ask_password: bool,
    /// Encrypt with a password from the first line of standard input
    ///
    /// Standard input must be a pipe or a file. For scripts.
    #[arg(long)]
    pub password_stdin: bool,
    /// Encrypt the names of the entries too
    ///
    /// For RAR and 7z. Needs a password. The names in a ZIP are never
    /// encrypted.
    #[arg(long)]
    pub encrypt_names: bool,
}

#[derive(Args, Clone, Copy, Debug, Default)]
#[command(next_help_heading = "Preset")]
pub(crate) struct PresetDestination {
    /// Let the preset say where the result goes
    ///
    /// Every argument is then an input. Without it the first argument is the
    /// new archive, or --each is its folder. Needs --preset or --preset-file.
    #[arg(long)]
    pub preset_destination: bool,
}

#[derive(Args, Debug)]
pub(crate) struct Extract {
    /// The archive to read
    #[arg(value_name = "archive", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    /// Create a new directory. Its parent must exist
    ///
    /// The directory itself must not exist. Cannot be combined with --into.
    #[arg(short, long, value_name = "dir", value_hint = ValueHint::DirPath, value_parser = values::path(), conflicts_with = "into")]
    pub output: Option<PathBuf>,
    /// Use an existing folder. File conflicts default to stop
    ///
    /// Every output is checked first, and nothing is written while one is
    /// blocked. Links in the folder are never followed.
    #[arg(long, value_name = "dir", value_hint = ValueHint::DirPath, value_parser = values::path())]
    pub into: Option<PathBuf>,
    /// What to do with a file that exists
    #[arg(long, value_name = "action", value_parser = values::if_exists())]
    pub if_exists: Option<ConflictChoice>,
    /// What to do with a folder that exists
    #[arg(long, value_name = "action", value_parser = values::folders())]
    pub folders: Option<ConflictChoice>,
    /// What to do with a name that the folder cannot use
    ///
    /// Such as What's new?.txt on Windows, a name that is too long, or
    /// README beside Readme on a disk that ignores case. Each character that
    /// is not allowed becomes _, and a name that is taken gets a number:
    /// README (1). The report and --dry-run list the new names. Folders that
    /// differ only in case become one folder.
    #[arg(long, value_name = "action", value_parser = values::names())]
    pub names: Option<NameChoice>,
    /// Action for one output path
    ///
    /// The paths are in --dry-run. It wins over --if-exists and --folders.
    /// Repeat for more paths.
    #[arg(long, value_name = "path=action", value_parser = values::path_choice())]
    pub choice: Vec<(String, ConflictChoice)>,
    /// Extract an entry by ID from list. Repeat to select more
    ///
    /// Cannot be combined with a filter. Two entries with the same name have
    /// different IDs.
    #[arg(
        long,
        value_name = "id",
        value_parser = values::entry(),
        conflicts_with_all = [
            "include", "exclude", "kind", "larger_than", "smaller_than", "older_than",
            "newer_than", "match_case", "filter"
        ]
    )]
    pub entry: Vec<EntryId>,
    /// Write files without their folders
    #[arg(long)]
    pub flat: bool,
    /// Leave out folders that would stay empty
    #[arg(long)]
    pub skip_empty_folders: bool,
    /// Restore the exact permissions, and report what could not be restored
    ///
    /// Files and folders get the times and permissions of the archive anyway,
    /// as from tar and unzip, and the umask takes some permissions away. With
    /// this option it does not. The report counts the restored times and
    /// permissions, and names those that the disk cannot store.
    #[arg(long, conflicts_with = "private")]
    pub preserve_metadata: bool,
    /// Give only yourself access to the extracted files and folders
    ///
    /// Files get the mode 0600 and folders 0700, whatever the archive and the
    /// umask say. On Windows the folder decides, as always.
    #[arg(long)]
    pub private: bool,
    /// Do not mark the files as downloaded
    ///
    /// The system then does not check them before they run. By default the mark
    /// of the archive is set on what is extracted.
    #[arg(long)]
    pub leave_out_download_mark: bool,
    /// What to do with macOS metadata files, such as ._photo.jpg
    ///
    /// Only a ._ file that holds nothing but metadata and belongs to one item
    /// counts.
    #[arg(long, value_name = "choice", value_parser = values::apple_double(cfg!(target_os = "macos")))]
    pub apple_double: Option<AppleDoubleChoice>,
    /// Show what would be written without extracting
    #[arg(short = 'n', long)]
    pub dry_run: bool,
    #[command(flatten)]
    pub filter: Filter,
    #[command(flatten)]
    pub list_affected: ListAffected,
    #[command(flatten)]
    pub preset: PresetUse,
    #[command(flatten)]
    pub after: After,
    #[command(flatten)]
    pub open: Open,
    #[command(flatten)]
    pub scan: Scan,
    #[command(flatten)]
    pub inner: Inner,
    #[command(flatten)]
    pub entry_limits: EntryLimits,
    #[command(flatten)]
    pub json: Json,
    #[command(flatten)]
    pub csv: AffectedCsv,
}

#[derive(Args, Debug)]
pub(crate) struct List {
    /// The archive to read
    #[arg(value_name = "archive", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    #[command(flatten)]
    pub json: Json,
    #[command(flatten)]
    pub output: ListOutput,
    #[command(flatten)]
    pub filter: Filter,
    #[command(flatten)]
    pub list_affected: ListAffected,
    #[command(flatten)]
    pub open: Open,
    #[command(flatten)]
    pub scan: Scan,
    #[command(flatten)]
    pub inner: Inner,
}

#[derive(Args, Clone, Copy, Debug, Default)]
#[command(next_help_heading = "Output")]
pub(crate) struct ListOutput {
    /// Write CSV: UTF-8 with a header row and CRLF line ends
    ///
    /// Cannot be combined with --json.
    #[arg(long, conflicts_with = "json")]
    pub csv: bool,
    /// With --json, use one model for every format
    ///
    /// Entries have parents, folders that only paths imply, and null for what
    /// is not known. Needs --json.
    #[arg(long, conflicts_with = "list_affected")]
    pub container: bool,
}

#[derive(Args, Debug)]
pub(crate) struct Info {
    /// The archive to read
    #[arg(value_name = "archive", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    /// Show this entry's properties. Repeat to show more
    ///
    /// The ID is from list. An AppleDouble file is read, and the report says
    /// what it describes and holds.
    #[arg(long, value_name = "id", value_parser = values::entry())]
    pub entry: Vec<EntryId>,
    #[command(flatten)]
    pub json: Json,
    #[command(flatten)]
    pub open: Open,
    #[command(flatten)]
    pub scan: Scan,
    #[command(flatten)]
    pub inner: Inner,
}

#[derive(Args, Debug)]
pub(crate) struct Preview {
    /// The archive to read
    #[arg(value_name = "archive", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    /// The entry to show, by ID from list
    #[arg(long, value_name = "id", value_parser = values::entry(), required = true)]
    pub entry: EntryId,
    /// Largest entry to show
    ///
    /// From 1 to 1048576. The default is 262144. A larger entry is refused, not
    /// cut.
    #[arg(long, value_name = "bytes", value_parser = values::preview_bytes())]
    pub max_bytes: Option<u64>,
    #[command(flatten)]
    pub json: Json,
    #[command(flatten)]
    pub open: Open,
    #[command(flatten)]
    pub scan: Scan,
    #[command(flatten)]
    pub inner: Inner,
}

#[derive(Args, Debug)]
pub(crate) struct Test {
    /// The archive to read
    #[arg(value_name = "archive", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    #[command(flatten)]
    pub entries: Entries,
    #[command(flatten)]
    pub json: Json,
    #[command(flatten)]
    pub csv: AffectedCsv,
    #[command(flatten)]
    pub filter: Filter,
    #[command(flatten)]
    pub list_affected: ListAffected,
    #[command(flatten)]
    pub open: Open,
    #[command(flatten)]
    pub scan: Scan,
    #[command(flatten)]
    pub inner: Inner,
}

#[derive(Args, Debug)]
pub(crate) struct Hash {
    /// The archive to read
    #[arg(value_name = "archive", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    #[command(flatten)]
    pub entries: Entries,
    /// Fail unless the one --entry has this SHA-256
    ///
    /// Needs exactly one --entry. Exit code 4 when the digest differs.
    #[arg(long, value_name = "sha256", value_parser = values::sha256())]
    pub expect: Option<String>,
    /// Check the archive against this sha256sum list
    ///
    /// Cannot be combined with --entry, --expect or a filter.
    #[arg(
        long,
        value_name = "file",
        value_hint = ValueHint::FilePath,
        value_parser = values::path(),
        conflicts_with_all = [
            "entry", "expect", "include", "exclude", "kind", "larger_than", "smaller_than",
            "older_than", "newer_than", "match_case", "filter"
        ]
    )]
    pub check: Option<PathBuf>,
    #[command(flatten)]
    pub json: Json,
    #[command(flatten)]
    pub csv: AffectedCsv,
    #[command(flatten)]
    pub filter: Filter,
    #[command(flatten)]
    pub list_affected: ListAffected,
    #[command(flatten)]
    pub open: Open,
    #[command(flatten)]
    pub scan: Scan,
    #[command(flatten)]
    pub inner: Inner,
}

#[derive(Args, Debug)]
pub(crate) struct Convert {
    /// The archive to read
    #[arg(value_name = "archive", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    /// Write the new archive here. Its folder must exist
    ///
    /// The file must not exist. The suffix chooses the format.
    #[arg(short, long, value_name = "new-archive", value_hint = ValueHint::FilePath, value_parser = values::path(), required = true)]
    pub output: PathBuf,
    /// Format of the new archive, when the name does not say it
    #[arg(short, long, value_name = "format", value_parser = values::conversion_format())]
    pub format: Option<ConversionFormat>,
    /// Continue when the new format cannot keep comments
    #[arg(long)]
    pub allow_comment_loss: bool,
    /// Continue when the new archive would not be encrypted
    #[arg(long)]
    pub allow_encryption_loss: bool,
    /// Store the file that a symbolic link leads to instead of the link
    ///
    /// Only a file that is in the archive too can be stored. Without this option
    /// links stay links in a ZIP and a TAR, and are left out of a 7z.
    #[arg(long)]
    pub follow_links: bool,
    /// Show the names and what changes, and write nothing
    #[arg(short = 'n', long)]
    pub dry_run: bool,
    #[command(flatten)]
    pub open: Open,
    #[command(flatten)]
    pub inner: Inner,
    #[command(flatten)]
    pub entry_limits: EntryLimits,
    #[command(flatten)]
    pub json: Json,
}

/// What every command that saves an archive takes.
#[derive(Args, Clone, Debug, Default)]
pub(crate) struct Edit {
    #[command(flatten)]
    pub save: Save,
    #[command(flatten)]
    pub after: After,
    #[command(flatten)]
    pub open: Open,
    #[command(flatten)]
    pub entry_limits: EntryLimits,
    #[command(flatten)]
    pub zip: ZipLimits,
    #[command(flatten)]
    pub json: Json,
}

#[derive(Args, Debug)]
pub(crate) struct Update {
    /// The archive to change
    #[arg(value_name = "archive", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    /// Files and folders on disk to add or replace
    #[arg(value_name = "path", value_hint = ValueHint::AnyPath, value_parser = values::path(), required = true)]
    pub inputs: Vec<PathBuf>,
    /// Add into this folder of the archive
    ///
    /// It is created if it is missing. The default, /, is the top of the
    /// archive.
    #[arg(long, value_name = "folder")]
    pub to: Option<String>,
    /// Which files are added and replaced
    #[arg(long, value_name = "mode", value_parser = values::update_mode())]
    pub mode: Option<UpdateMode>,
    /// Continue without the inputs that cannot be added
    ///
    /// Without it nothing is saved when an input has a problem or changes
    /// while it is read. The command names what is missing and ends with 11.
    #[arg(long)]
    pub skip_problems: bool,
    #[command(flatten)]
    pub filter: Filter,
    #[command(flatten)]
    pub gitignore: GitIgnore,
    #[command(flatten)]
    pub edit: Edit,
}

#[derive(Args, Debug)]
pub(crate) struct Delete {
    /// The archive to change
    #[arg(value_name = "archive", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    /// Delete an entry by ID from list. Repeat to select more
    ///
    /// Exactly these records are deleted. A folder's ID does not bring what is
    /// in it. Cannot be combined with a filter.
    #[arg(
        long,
        value_name = "id",
        value_parser = values::entry(),
        conflicts_with_all = [
            "include", "exclude", "kind", "larger_than", "smaller_than", "older_than",
            "newer_than", "match_case", "filter"
        ]
    )]
    pub entry: Vec<EntryId>,
    #[command(flatten)]
    pub filter: Filter,
    #[command(flatten)]
    pub list_affected: ListAffected,
    #[command(flatten)]
    pub edit: Edit,
    #[command(flatten)]
    pub csv: AffectedCsv,
}

#[derive(Args, Debug)]
pub(crate) struct Rename {
    /// The archive to change
    #[arg(value_name = "archive", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    /// The entry to rename, by ID from list
    ///
    /// Use --folder for a folder with everything in it.
    #[arg(long, value_name = "id", value_parser = values::entry(), conflicts_with = "folder")]
    pub entry: Option<EntryId>,
    /// The folder to rename, by its path in the archive
    #[arg(long, value_name = "path")]
    pub folder: Option<String>,
    /// The new name, without a folder
    ///
    /// Use move to put an item into another folder.
    #[arg(long, value_name = "name", required = true)]
    pub name: String,
    #[command(flatten)]
    pub edit: Edit,
}

/// `move` and `copy`.
#[derive(Args, Debug)]
pub(crate) struct Transfer {
    /// The archive to change
    #[arg(value_name = "archive", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    /// An entry by ID from list. Repeat to select more
    ///
    /// Use --folder for a folder with everything in it.
    #[arg(long, value_name = "id", value_parser = values::entry())]
    pub entry: Vec<EntryId>,
    /// A folder by its path in the archive. Repeat to select more
    #[arg(long, value_name = "path")]
    pub folder: Vec<String>,
    /// The folder inside the archive to put them into
    ///
    /// It must exist. / is the top of the archive.
    #[arg(long, value_name = "folder", required = true)]
    pub to: String,
    #[command(flatten)]
    pub edit: Edit,
}

#[derive(Args, Debug)]
pub(crate) struct Mkdir {
    /// The archive to change
    #[arg(value_name = "archive", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    /// The new folder's path in the archive
    ///
    /// The folder it is in must exist, as 2026 in 2026/summer.
    #[arg(value_name = "folder")]
    pub folder: String,
    #[command(flatten)]
    pub edit: Edit,
}

#[derive(Args, Debug)]
pub(crate) struct Comment {
    /// The archive to change
    #[arg(value_name = "archive", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    /// The new comment
    ///
    /// Saved as UTF-8. A RAR 1.5 to 4 comment takes ASCII only.
    #[arg(long, value_name = "text", allow_hyphen_values = true, conflicts_with_all = ["text_file", "clear"])]
    pub text: Option<String>,
    /// Read the new comment from this UTF-8 file
    #[arg(long, value_name = "file", value_hint = ValueHint::FilePath, value_parser = values::path(), conflicts_with = "clear")]
    pub text_file: Option<PathBuf>,
    /// Remove the comment
    #[arg(long)]
    pub clear: bool,
    #[command(flatten)]
    pub edit: Edit,
}

#[derive(Args, Debug)]
pub(crate) struct ChangePassword {
    /// The archive to change
    #[arg(value_name = "archive", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    /// Set a new password that you type twice
    #[arg(long, conflicts_with_all = ["new_password_stdin", "remove_password"])]
    pub ask_new_password: bool,
    /// Read the new password from standard input
    ///
    /// The first line, or the second when --password-stdin takes the first one
    /// for the password the archive has now.
    #[arg(long, conflicts_with = "remove_password")]
    pub new_password_stdin: bool,
    /// Write every file without encryption
    #[arg(long)]
    pub remove_password: bool,
    /// Encrypt the names of a 7z too. Needs a new password
    #[arg(long, conflicts_with = "no_encrypt_names")]
    pub encrypt_names: bool,
    /// Keep the names of a 7z readable. Needs a new password
    #[arg(long)]
    pub no_encrypt_names: bool,
    #[command(flatten)]
    pub edit: Edit,
}

#[derive(Args, Debug)]
pub(crate) struct NamesPreview {
    /// The ZIP to read
    #[arg(value_name = "zip", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    /// Apply the options to this entry only. Repeat to select more
    #[arg(long, value_name = "id", value_parser = values::entry())]
    pub entry: Vec<EntryId>,
    #[command(flatten)]
    pub json: Json,
    #[command(flatten)]
    pub open: Open,
    #[command(flatten)]
    pub inner: Inner,
}

#[derive(Args, Debug)]
pub(crate) struct NamesExportProfile {
    /// The ZIP to read
    #[arg(value_name = "zip", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    /// Write the profile to this new file
    #[arg(short, long, value_name = "file", value_hint = ValueHint::FilePath, value_parser = values::path(), required = true)]
    pub output: PathBuf,
    #[command(flatten)]
    pub json: Json,
    #[command(flatten)]
    pub open: Open,
    #[command(flatten)]
    pub inner: Inner,
}

#[derive(Args, Debug)]
pub(crate) struct NamesConvert {
    /// The ZIP to change
    #[arg(value_name = "zip", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    /// Convert the name of this entry only. Repeat to select more
    ///
    /// Needs --metadata-revision.
    #[arg(long, value_name = "id", value_parser = values::entry())]
    pub entry: Vec<EntryId>,
    /// Encoding of the entry comments, which are converted too
    #[arg(long, value_name = "encoding", value_parser = values::encoding(false), ignore_case = true)]
    pub comment_encoding: Option<EncodingChoice>,
    /// Use --comment-encoding also for a comment that declares another
    #[arg(long)]
    pub comment_recovery: bool,
    #[command(flatten)]
    pub edit: Edit,
}

#[derive(Args, Debug)]
pub(crate) struct Cleanup {
    /// The ZIP to change
    #[arg(value_name = "zip", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    /// Show what would be removed and the plan's ID, and write nothing
    #[arg(short = 'n', long)]
    pub dry_run: bool,
    /// Remove exactly what the plan with this ID shows
    ///
    /// --dry-run shows the ID. Nothing is written when the archive or the plan
    /// changed since.
    #[arg(long, value_name = "id", value_parser = values::plan_id(), conflicts_with = "dry_run")]
    pub expect_plan: Option<String>,
    #[command(flatten)]
    pub save: CleanupSave,
    #[command(flatten)]
    pub after: After,
    #[command(flatten)]
    pub work: WorkLimits,
    #[command(flatten)]
    pub zip: ZipLimits,
    #[command(flatten)]
    pub json: Json,
}

#[derive(Args, Clone, Debug, Default)]
#[command(next_help_heading = "Saving")]
pub(crate) struct CleanupSave {
    /// Save to a new ZIP and keep the source
    #[arg(short, long, value_name = "new-zip", value_hint = ValueHint::FilePath, value_parser = values::path(), conflicts_with = "in_place")]
    pub output: Option<PathBuf>,
    /// Replace the source ZIP
    ///
    /// The result is written beside the source and checked, then it takes the
    /// source's name in one step.
    #[arg(long)]
    pub in_place: bool,
    /// Save only if the review still has this ID
    ///
    /// The dry run for the same destination shows the ID.
    #[arg(long, value_name = "id", value_parser = values::review_id(), conflicts_with = "dry_run")]
    pub expect_rewrite: Option<String>,
}

#[derive(Args, Debug)]
pub(crate) struct ExportListing {
    /// The archive to read
    #[arg(value_name = "archive", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    /// Write the listing to this new file
    #[arg(short, long, value_name = "file", value_hint = ValueHint::FilePath, value_parser = values::path(), required = true)]
    pub output: PathBuf,
    /// Format of the listing
    #[arg(short, long, value_name = "format", value_parser = values::listing_format())]
    pub format: Option<ListingFormat>,
    /// List this entry only. Repeat to select more
    #[arg(long, value_name = "id", value_parser = values::entry())]
    pub entry: Vec<EntryId>,
    #[command(flatten)]
    pub json: Json,
    #[command(flatten)]
    pub open: Open,
    #[command(flatten)]
    pub inner: Inner,
}

#[derive(Args, Debug)]
pub(crate) struct ExportEntry {
    /// The archive to read
    #[arg(value_name = "archive", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    /// The entry to write, by ID from inventory
    #[arg(long, value_name = "id", value_parser = values::entry(), required = true)]
    pub entry: EntryId,
    /// The revision that inventory showed with that ID
    ///
    /// 64 lowercase hexadecimal digits. Nothing is written when the archive
    /// changed since.
    #[arg(long, value_name = "revision", value_parser = values::view_revision(), required = true)]
    pub view_revision: String,
    /// Write the content to this new file
    #[arg(short, long, value_name = "file", value_hint = ValueHint::FilePath, value_parser = values::path(), required = true)]
    pub output: PathBuf,
    #[command(flatten)]
    pub json: Json,
    #[command(flatten)]
    pub open: Open,
    #[command(flatten)]
    pub inner: Inner,
    #[command(flatten)]
    pub entry_limits: EntryLimits,
}

#[derive(Args, Debug)]
#[group(id = "target", required = true, multiple = false, args = ["output", "directory", "list_affected"])]
pub(crate) struct ExportMessage {
    /// The Outlook file to read
    #[arg(value_name = "archive", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    /// Write the only selected message to this new file
    #[arg(short, long, value_name = "file", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub output: Option<PathBuf>,
    /// Write the messages into this existing folder
    ///
    /// Folders of the store become folders. A file whose name is taken gets
    /// another name, and nothing is replaced.
    #[arg(long, value_name = "dir", value_hint = ValueHint::DirPath, value_parser = values::path())]
    pub directory: Option<PathBuf>,
    /// Export a message or a mail folder by ID from list. Repeat to select more
    ///
    /// Cannot be combined with a filter. A folder stands for the messages in it.
    #[arg(
        long,
        value_name = "id",
        value_parser = values::entry(),
        conflicts_with_all = [
            "include", "exclude", "kind", "larger_than", "smaller_than", "older_than",
            "newer_than", "match_case", "filter"
        ]
    )]
    pub entry: Vec<EntryId>,
    #[command(flatten)]
    pub filter: Filter,
    #[command(flatten)]
    pub list_affected: ListAffected,
    #[command(flatten)]
    pub json: Json,
    #[command(flatten)]
    pub csv: AffectedCsv,
    #[command(flatten)]
    pub open: Open,
    #[command(flatten)]
    pub inner: Inner,
    #[command(flatten)]
    pub entry_limits: EntryLimits,
}

#[derive(Args, Debug)]
pub(crate) struct Inventory {
    /// The archive to read
    #[arg(value_name = "archive", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    #[command(flatten)]
    pub open: Open,
    #[command(flatten)]
    pub inner: Inner,
}

#[derive(Args, Debug)]
pub(crate) struct VolumesCheck {
    /// Any volume of the RAR set
    #[arg(value_name = "volume", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub volume: PathBuf,
    #[command(flatten)]
    pub json: Json,
}

#[derive(Args, Debug)]
pub(crate) struct VolumesRebuild {
    /// Any volume of the RAR set
    #[arg(value_name = "volume", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub volume: PathBuf,
    /// Write the volumes into this folder
    ///
    /// The default is the folder of the set. A damaged volume needs another
    /// folder, because no file is replaced.
    #[arg(short, long, value_name = "dir", value_hint = ValueHint::DirPath, value_parser = values::path())]
    pub output: Option<PathBuf>,
    #[command(flatten)]
    pub json: Json,
}

#[derive(Args, Debug)]
pub(crate) struct Repair {
    /// The RAR archive or volume to repair
    #[arg(value_name = "rar", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    /// Write the repaired copy to this new file
    #[arg(short, long, value_name = "file", value_hint = ValueHint::FilePath, value_parser = values::path(), required = true)]
    pub output: PathBuf,
    #[command(flatten)]
    pub password: Password,
    #[command(flatten)]
    pub json: Json,
}

#[derive(Args, Debug)]
pub(crate) struct Split {
    /// The file to split
    #[arg(value_name = "file", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub file: PathBuf,
    /// Most bytes in one part
    ///
    /// Bytes, or a number with k, m, g, KiB, MiB or GiB, such as 100m.
    #[arg(long, value_name = "size", value_parser = values::size(), required = true)]
    pub part_size: u64,
    /// Name of the parts, without .001
    ///
    /// The default is the name of the file.
    #[arg(short, long, value_name = "base", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub output: Option<PathBuf>,
    #[command(flatten)]
    pub json: Json,
}

#[derive(Args, Debug)]
pub(crate) struct Join {
    /// Any part of the set, such as photos.zip.001 or photos.zip.aa
    #[arg(value_name = "part", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub part: PathBuf,
    /// Write the joined file here. It must not exist
    #[arg(short, long, value_name = "file", value_hint = ValueHint::FilePath, value_parser = values::path(), required = true)]
    pub output: PathBuf,
    /// Use a file for a part that is in another place
    ///
    /// The name is the one the part would have beside the others. Repeat for
    /// each part.
    #[arg(long, value_name = "name=path", value_parser = values::sidecar())]
    pub sidecar: Vec<(OsString, PathBuf)>,
    #[command(flatten)]
    pub json: Json,
}

#[derive(Args, Debug)]
pub(crate) struct PresetList {
    #[command(flatten)]
    pub json: Json,
}

#[derive(Args, Debug)]
pub(crate) struct PresetShow {
    /// The preset's name
    #[arg(value_name = "name")]
    pub name: String,
    #[command(flatten)]
    pub json: Json,
}

#[derive(Args, Debug)]
pub(crate) struct PresetImport {
    /// A file that preset export wrote
    #[arg(value_name = "file", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub file: PathBuf,
    /// Fail when a name is in use
    ///
    /// Without it such a preset gets a number after its name.
    #[arg(long)]
    pub keep_names: bool,
    #[command(flatten)]
    pub json: Json,
}

#[derive(Args, Debug)]
pub(crate) struct PresetExport {
    /// The presets to export. The default is all of them
    #[arg(value_name = "name")]
    pub names: Vec<String>,
    /// Write to this new file instead of standard output
    #[arg(short, long, value_name = "file", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub output: Option<PathBuf>,
}

#[derive(Args, Debug)]
pub(crate) struct PresetRename {
    /// The preset's name now
    #[arg(value_name = "name")]
    pub name: String,
    /// Its new name
    #[arg(value_name = "new-name")]
    pub new_name: String,
    #[command(flatten)]
    pub json: Json,
}

#[derive(Args, Debug)]
pub(crate) struct PresetDuplicate {
    /// The preset to copy
    #[arg(value_name = "name")]
    pub name: String,
    /// The copy's name. Without it ArcForge chooses one
    #[arg(value_name = "new-name")]
    pub new_name: Option<String>,
    #[command(flatten)]
    pub json: Json,
}

#[derive(Args, Debug)]
pub(crate) struct PresetRemove {
    /// The presets to remove
    #[arg(value_name = "name", required = true)]
    pub names: Vec<String>,
    #[command(flatten)]
    pub json: Json,
}

#[derive(Args, Debug)]
pub(crate) struct PresetDefault {
    /// The preset to offer first. Without it the defaults are shown
    #[arg(value_name = "name", conflicts_with = "clear")]
    pub name: Option<String>,
    /// Have no default for creating or for extracting
    #[arg(long, value_name = "use", value_parser = values::preset_kind())]
    pub clear: Option<PresetKind>,
    #[command(flatten)]
    pub json: Json,
}

/// Whose Midnight Commander profile is changed.
#[derive(Args, Clone, Debug, Default)]
#[command(next_help_heading = "Midnight Commander profile")]
pub(crate) struct McProfile {
    /// The Midnight Commander whose profile is changed
    ///
    /// A name on PATH or a path. The default is mc. It is asked where its
    /// profile is.
    #[arg(long, value_name = "program", value_hint = ValueHint::ExecutablePath, value_parser = values::program())]
    pub mc: Option<OsString>,
    /// Its configuration folder, as an absolute path
    ///
    /// Without it the folder that the program reports is used.
    #[arg(long, value_name = "dir", value_hint = ValueHint::DirPath, value_parser = values::full_path())]
    pub config_dir: Option<PathBuf>,
    /// Its data folder, as an absolute path
    #[arg(long, value_name = "dir", value_hint = ValueHint::DirPath, value_parser = values::full_path())]
    pub data_dir: Option<PathBuf>,
}

/// `install` and `uninstall` where nothing else is needed.
#[derive(Args, Debug)]
pub(crate) struct McMenuChange {
    /// Show what would change, and change nothing
    #[arg(short = 'n', long)]
    pub dry_run: bool,
    #[command(flatten)]
    pub profile: McProfile,
}

#[derive(Args, Debug)]
pub(crate) struct McViewInstall {
    /// The separate Midnight Commander that shows archives
    ///
    /// An absolute path. It must be the program the report is about.
    #[arg(long, value_name = "program", value_hint = ValueHint::ExecutablePath, value_parser = values::full_path(), required = true)]
    pub host: PathBuf,
    /// The passing report about that program
    ///
    /// An absolute path to the report.json that qualify_mc_host.py wrote on this
    /// computer.
    #[arg(long, value_name = "report", value_hint = ValueHint::FilePath, value_parser = values::full_path(), required = true)]
    pub qualification: PathBuf,
    /// Show what would change, and change nothing
    #[arg(short = 'n', long)]
    pub dry_run: bool,
    #[command(flatten)]
    pub profile: McProfile,
}

#[derive(Args, Debug)]
pub(crate) struct McViewPrepare {
    /// The ZIP to show
    #[arg(value_name = "zip", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub archive: PathBuf,
    /// A private folder for the view, with mode 0700
    #[arg(value_name = "dir", value_hint = ValueHint::DirPath, value_parser = values::path())]
    pub directory: PathBuf,
    #[command(flatten)]
    pub names: Names,
}

#[derive(Args, Debug)]
pub(crate) struct McViewOpen {
    /// The view that prepare wrote
    #[arg(value_name = "view", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub view: PathBuf,
    /// The separate Midnight Commander that shows archives
    ///
    /// An absolute path. It must be the program the report is about.
    #[arg(long, value_name = "program", value_hint = ValueHint::ExecutablePath, value_parser = values::full_path(), required = true)]
    pub host: PathBuf,
    /// The passing report about that program
    #[arg(long, value_name = "report", value_hint = ValueHint::FilePath, value_parser = values::full_path(), required = true)]
    pub qualification: PathBuf,
}

#[derive(Args, Debug)]
pub(crate) struct McViewPrune {
    /// The folder with the views
    #[arg(value_name = "dir", value_hint = ValueHint::DirPath, value_parser = values::path())]
    pub directory: PathBuf,
    /// Remove every view, not only those whose archive is gone or changed
    #[arg(long)]
    pub all: bool,
}

#[derive(Args, Debug)]
pub(crate) struct Formats {
    #[command(flatten)]
    pub json: Json,
    #[command(flatten)]
    pub markdown: Markdown,
}

#[derive(Args, Clone, Copy, Debug, Default)]
#[command(next_help_heading = "Output")]
pub(crate) struct Markdown {
    /// Write the matrix as a Markdown page
    #[arg(long, conflicts_with = "json")]
    pub markdown: bool,
}

/// A report that takes nothing but `--json`.
#[derive(Args, Debug)]
pub(crate) struct Report {
    #[command(flatten)]
    pub json: Json,
}

#[derive(Args, Debug)]
pub(crate) struct Completion {
    /// The shell the script is for
    #[arg(value_name = "shell", value_parser = values::shell())]
    pub shell: Dialect,
}

#[derive(Args, Debug)]
pub(crate) struct Help {
    /// A command with its group, or a topic
    #[arg(value_name = "command|topic")]
    pub path: Vec<String>,
}

/// The entry points that only ArcForge itself calls.
#[derive(Debug, Parser)]
#[command(
    name = "afc",
    disable_help_flag = true,
    disable_help_subcommand = true,
    disable_version_flag = true
)]
pub(crate) enum Private {
    /// An editor saved the copy that ArcForge gave it.
    #[command(name = "editor-saved")]
    EditorSaved(EditorSaved),
    /// The F2 action in Midnight Commander.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[command(name = "__mc-extract")]
    McExtract(McExtract),
    /// The file system callback of Midnight Commander.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[command(name = "__mc-extfs")]
    McExtfs(McExtfs),
}

#[derive(Args, Debug)]
pub(crate) struct EditorSaved {
    #[arg(value_name = "file", value_parser = values::path())]
    pub file: PathBuf,
    #[arg(value_name = "sha256", value_parser = values::sha256())]
    pub digest: String,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[derive(Args, Debug)]
pub(crate) struct McExtract {
    /// Print the version of the menu's protocol
    #[arg(long, exclusive = true)]
    pub protocol: bool,
    #[arg(long, conflicts_with_all = ["other_panel", "destination"])]
    pub interactive: bool,
    #[arg(long, conflicts_with = "destination")]
    pub other_panel: bool,
    #[arg(long, value_name = "dir", value_parser = values::path())]
    pub destination: Option<PathBuf>,
    #[arg(long, value_name = "encoding", value_parser = values::encoding(true), ignore_case = true)]
    pub filename_encoding: Option<EncodingChoice>,
    #[arg(long, value_name = "mode", value_parser = values::encoding_mode())]
    pub filename_encoding_mode: Option<bool>,
    #[command(flatten)]
    pub memory: MemoryLimit,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[derive(Args, Debug)]
pub(crate) struct McExtfs {
    /// What Midnight Commander passes on
    #[arg(
        value_name = "argument",
        trailing_var_arg = true,
        allow_hyphen_values = true
    )]
    pub arguments: Vec<OsString>,
}
