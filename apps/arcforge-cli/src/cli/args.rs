//! The option groups that several commands share. The text of each field is
//! its help: the first line for the short page, the rest for the long one.

use std::ffi::OsString;
use std::path::PathBuf;

use arcforge_core::archive::preset::ZipCompression;
use arcforge_core::archive::wim::WimCompression;
use arcforge_core::archive::{
    CreateCompression, EntryId, FilenameEncoding, FilterKind, NameCandidateId,
};
use arcforge_core::settings::ZipWriteProfile;
use clap::{ArgAction, Args, ValueHint};

use super::values;

/// `auto` is `None`: the encoding ArcForge chooses by itself.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct EncodingChoice(pub Option<FilenameEncoding>);

/// `ID=NAME`, where the name is an encoding.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct EntryEncoding {
    pub entry: EntryId,
    pub encoding: EncodingChoice,
}

/// `ID=CANDIDATE`, one of the names a listing offers for an entry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct EntryName {
    pub entry: EntryId,
    pub candidate: NameCandidateId,
}

/// `--compression` of `create`: the ZIP methods and the WIM ones.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Compression {
    Deflate,
    Stored,
    Bzip2,
    Lzma,
    Xpress,
    Lzx,
}

impl Compression {
    /// The method of a ZIP at `level`, or at its own default, or `None`
    /// for one only a WIM has.
    pub(crate) const fn zip(self, level: Option<u8>) -> Option<CreateCompression> {
        const fn or(level: Option<u8>, default: u8) -> u8 {
            match level {
                Some(level) => level,
                None => default,
            }
        }
        Some(match self {
            Self::Deflate => CreateCompression::Deflate {
                level: or(level, 6),
            },
            Self::Stored => CreateCompression::Stored,
            Self::Bzip2 => CreateCompression::Bzip2 {
                level: or(level, 9),
            },
            Self::Lzma => CreateCompression::Lzma {
                level: or(level, 6),
            },
            Self::Xpress | Self::Lzx => return None,
        })
    }

    /// The method of a ZIP that a preset can have.
    pub(crate) const fn preset(self) -> Option<ZipCompression> {
        match self {
            Self::Deflate => Some(ZipCompression::Deflate),
            Self::Stored => Some(ZipCompression::Stored),
            Self::Bzip2 | Self::Lzma | Self::Xpress | Self::Lzx => None,
        }
    }

    /// The method of a WIM, or `None` for one only a ZIP has.
    pub(crate) const fn wim(self) -> Option<WimCompression> {
        match self {
            Self::Stored => Some(WimCompression::Stored),
            Self::Xpress => Some(WimCompression::Xpress),
            Self::Lzx => Some(WimCompression::Lzx),
            Self::Deflate | Self::Bzip2 | Self::Lzma => None,
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Deflate => "deflate",
            Self::Stored => "stored",
            Self::Bzip2 => "bzip2",
            Self::Lzma => "lzma",
            Self::Xpress => "xpress",
            Self::Lzx => "lzx",
        }
    }
}

/// `--color`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Color {
    #[default]
    Auto,
    Always,
    Never,
}

/// The options that work at every level.
#[derive(Args, Clone, Debug, Default)]
#[command(next_help_heading = "Global options")]
pub(crate) struct Global {
    /// Show help: -h for a summary, --help for everything
    #[arg(short, long, global = true, action = ArgAction::SetTrue)]
    pub help: bool,
    /// Leave out notices, progress and the confirmation of a save
    ///
    /// Errors, warnings and reports you asked for are still shown. Cannot be
    /// combined with --verbose.
    #[arg(short, long, global = true)]
    pub quiet: bool,
    /// Also show how the archive was opened and how long it took
    ///
    /// The notes go to standard error. Cannot be combined with --quiet.
    #[arg(short, long, global = true)]
    pub verbose: bool,
    /// Color text for people: auto, always or never
    ///
    /// auto, the default, uses color on a terminal when NO_COLOR is not set.
    /// JSON and CSV never have color.
    #[arg(long, value_name = "when", global = true, value_parser = values::color())]
    pub color: Option<Color>,
    /// Do not show a progress line
    ///
    /// Without this option progress is shown on a terminal only.
    #[arg(long, global = true)]
    pub no_progress: bool,
}

/// `--json` of a command that also writes text.
#[derive(Args, Clone, Copy, Debug, Default)]
#[command(next_help_heading = "Output")]
pub(crate) struct Json {
    /// Write one JSON document instead of text
    ///
    /// A failure is one JSON document on a line of standard error. See 'afc
    /// help output'.
    #[arg(long)]
    pub json: bool,
}

/// The password of an encrypted archive.
#[derive(Args, Clone, Copy, Debug, Default)]
#[command(next_help_heading = "Password")]
pub(crate) struct Password {
    /// Ask for the password at the terminal
    ///
    /// The password is not shown while you type. You are asked only when the
    /// archive needs one, and up to three times. Cannot be combined with
    /// --password-stdin.
    #[arg(long, conflicts_with = "password_stdin")]
    pub ask_password: bool,
    /// Read the password from the first line of standard input
    ///
    /// Standard input must be a pipe or a file. For scripts.
    #[arg(long)]
    pub password_stdin: bool,
}

/// How the file is read.
#[derive(Args, Clone, Debug, Default)]
#[command(next_help_heading = "Opening the archive")]
pub(crate) struct OpenAs {
    /// Read the file as this format or at this place
    ///
    /// An ID from info or from an error, such as zip@4096, a format such as
    /// gzip, or a family such as tar. split reads the parts of a split file
    /// joined. deflate-raw and lzma2-raw read a stream that has no header.
    #[arg(long, value_name = "interpretation", value_parser = values::interpretation())]
    pub open_as: Option<String>,
    /// Use a file for a name the archive needs beside it
    ///
    /// For a volume that is in another folder or has another name. Repeat for
    /// each file.
    #[arg(long, value_name = "name=path", value_parser = values::sidecar())]
    pub sidecar: Vec<(OsString, PathBuf)>,
}

/// Archives inside the archive.
#[derive(Args, Clone, Debug, Default)]
#[command(next_help_heading = "Archives inside the archive")]
pub(crate) struct Inner {
    /// Open this entry as an archive and work on that one
    ///
    /// The ID is from list. Add =interpretation to say how to read it, as with
    /// --open-as. Repeat to go one archive deeper each time. An archive inside
    /// another is read-only.
    #[arg(long, value_name = "id[=interpretation]", value_parser = values::inner())]
    pub inner: Vec<(EntryId, Option<String>)>,
    /// Largest private copy of one --inner entry, in bytes
    #[arg(long, value_name = "bytes", value_parser = values::positive())]
    pub max_spool_bytes: Option<u64>,
    /// How many --inner levels may be opened
    #[arg(long, value_name = "count", value_parser = values::positive_u32())]
    pub max_inner_depth: Option<u32>,
    /// Most bytes decoded to reach --inner entries
    #[arg(long, value_name = "bytes", value_parser = values::positive())]
    pub max_inner_decoded_bytes: Option<u64>,
    /// Most bytes of private copies at the same time
    ///
    /// Without a limit the copy stops while the volume has 256 MiB free, or 5%
    /// of a volume under 5 GiB.
    #[arg(long, value_name = "bytes", value_parser = values::positive())]
    pub max_inner_temp_bytes: Option<u64>,
}

/// How entry names are decoded. See 'afc help filenames'.
#[derive(Args, Clone, Debug, Default)]
#[command(next_help_heading = "Filename recovery")]
pub(crate) struct Names {
    /// Encoding of names that do not declare one
    #[arg(long, value_name = "encoding", value_parser = values::encoding(true), ignore_case = true)]
    pub filename_encoding: Option<EncodingChoice>,
    /// When --filename-encoding applies
    ///
    /// fallback, the default, decodes only names that declare no encoding.
    /// force also decodes names that declare another one.
    #[arg(long, value_name = "mode", value_parser = values::encoding_mode())]
    pub filename_encoding_mode: Option<bool>,
    /// Use the filename choices in this profile and no others
    ///
    /// 'afc names export-profile' writes one. Cannot be combined with the other
    /// options of this group except --metadata-revision.
    #[arg(
        long,
        value_name = "file",
        value_hint = ValueHint::FilePath,
        conflicts_with_all = ["filename_encoding", "filename_encoding_mode", "entry_encoding", "recover_entry", "entry_name"]
    )]
    pub filename_profile: Option<PathBuf>,
    /// Encoding of one entry's name when it declares none
    ///
    /// Repeat for more entries. Needs --metadata-revision.
    #[arg(long, value_name = "id=encoding", value_parser = values::entry_encoding(true))]
    pub entry_encoding: Vec<EntryEncoding>,
    /// Decode one entry's name with this encoding, whatever it declares
    ///
    /// Repeat for more entries. Needs --metadata-revision.
    #[arg(long, value_name = "id=encoding", value_parser = values::entry_encoding(false))]
    pub recover_entry: Vec<EntryEncoding>,
    /// Choose one of the names an entry has
    ///
    /// 'afc list --json' shows the candidates. Repeat for more entries. Needs
    /// --metadata-revision.
    #[arg(long, value_name = "id=candidate", value_parser = values::entry_name())]
    pub entry_name: Vec<EntryName>,
    /// Stop if the archive's metadata changed since this revision
    ///
    /// list and info show the revision: 64 hexadecimal digits. It is needed
    /// with every option that names an entry by ID.
    #[arg(long, value_name = "revision", value_parser = values::revision())]
    pub metadata_revision: Option<String>,
}

/// Limits of every command that opens an archive.
#[derive(Args, Clone, Copy, Debug, Default)]
#[command(next_help_heading = "Limits")]
pub(crate) struct WorkLimits {
    /// Most entries to open and work on
    ///
    /// Without limit options a command has no entry, size, read or time limit.
    /// test and hash read at most four times the archive and 8 GiB more. See
    /// 'afc help limits'.
    #[arg(long, value_name = "count", value_parser = values::positive())]
    pub max_entries: Option<u64>,
    /// Most bytes to read from the archive file
    ///
    /// One budget for the whole command: opening, every --inner level and the
    /// work.
    #[arg(long, value_name = "bytes", value_parser = values::positive())]
    pub max_read_bytes: Option<u64>,
    /// Stop after this many seconds
    ///
    /// One budget for the whole command.
    #[arg(long, value_name = "seconds", value_parser = values::positive())]
    pub time_limit_seconds: Option<u64>,
}

/// The memory of one decoder.
#[derive(Args, Clone, Copy, Debug, Default)]
#[command(next_help_heading = "Limits")]
pub(crate) struct MemoryLimit {
    /// Most memory one decoder may use
    ///
    /// For large XZ, LZMA, lzip, Zstandard, 7z and RAR dictionaries. Without it
    /// a decoder uses what the data needs while that much is available.
    #[arg(long, value_name = "bytes", value_parser = values::positive())]
    pub max_memory_bytes: Option<u64>,
}

/// Limits of the commands that write entries.
#[derive(Args, Clone, Copy, Debug, Default)]
#[command(next_help_heading = "Limits")]
pub(crate) struct EntryLimits {
    /// Most uncompressed bytes of one entry
    #[arg(long, value_name = "bytes", value_parser = values::positive())]
    pub max_entry_bytes: Option<u64>,
    /// Most uncompressed bytes of all entries
    #[arg(long, value_name = "bytes", value_parser = values::positive())]
    pub max_total_bytes: Option<u64>,
}

/// The ZIP write profile.
#[derive(Args, Clone, Copy, Debug, Default)]
#[command(next_help_heading = "Limits")]
pub(crate) struct ZipLimits {
    /// A set of limits for writing a ZIP
    ///
    /// A --max-* option changes one value of the set. Another format accepts
    /// only no-limits.
    #[arg(long, value_name = "profile", value_parser = values::zip_write_limits())]
    pub zip_write_limits: Option<ZipWriteProfile>,
}

/// Choose entries, or files on disk, by rules.
#[derive(Args, Clone, Debug, Default)]
#[command(next_help_heading = "Filter")]
pub(crate) struct Filter {
    /// Select matching paths, e.g. '*.jpg'
    ///
    /// A pattern has *, ?, [a-z] and {a,b}. With a slash in it, it is for the
    /// whole path, where ** is any folders. With a slash at the end it is for
    /// folders only. A folder brings what is in it. Repeat for more patterns.
    #[arg(long, value_name = "glob")]
    pub include: Vec<String>,
    /// Leave out matching paths
    ///
    /// Takes away from what the other filter options select. Repeat for more
    /// patterns.
    #[arg(long, value_name = "glob")]
    pub exclude: Vec<String>,
    /// Select by kind
    ///
    /// Repeat for more kinds.
    #[arg(long, value_name = "kind", value_parser = values::kind())]
    pub kind: Vec<FilterKind>,
    /// Select files larger than this
    ///
    /// Bytes, or a number with k, m, g, KiB, MiB or GiB, such as 10m.
    #[arg(long, value_name = "size", value_parser = values::size())]
    pub larger_than: Option<u64>,
    /// Select files smaller than this
    #[arg(long, value_name = "size", value_parser = values::size())]
    pub smaller_than: Option<u64>,
    /// Select files changed before this
    ///
    /// An age such as 12h, 30d or 2w, or a date such as 2026-01-31. A file
    /// without a date is never selected.
    #[arg(long, value_name = "age|date")]
    pub older_than: Option<String>,
    /// Select files changed since this
    #[arg(long, value_name = "age|date")]
    pub newer_than: Option<String>,
    /// Tell A from a in --include and --exclude
    #[arg(long)]
    pub match_case: bool,
    /// Use the rules in this JSON file
    ///
    /// Instead of the other options of this group. See 'afc help filters'.
    #[arg(long, value_name = "file", value_hint = ValueHint::FilePath)]
    pub filter: Option<PathBuf>,
}

/// Show what a filter selects.
#[derive(Args, Clone, Copy, Debug, Default)]
#[command(next_help_heading = "Filter")]
pub(crate) struct ListAffected {
    /// Show the entries the filter selects, and stop
    ///
    /// Needs a filter option. Works with --json and --csv.
    #[arg(long)]
    pub list_affected: bool,
}

/// `--csv` of a command whose --list-affected can be CSV.
#[derive(Args, Clone, Copy, Debug, Default)]
#[command(next_help_heading = "Output")]
pub(crate) struct AffectedCsv {
    /// Write the --list-affected listing as CSV
    ///
    /// UTF-8 with CRLF line ends. Cannot be combined with --json.
    #[arg(long, conflicts_with = "json")]
    pub csv: bool,
}

/// Where an edit of an archive is saved.
#[derive(Args, Clone, Debug, Default)]
#[command(next_help_heading = "Saving")]
pub(crate) struct Save {
    /// Save to a new archive and keep the source
    ///
    /// Its folder must exist. A file that exists is not replaced unless you add
    /// --overwrite.
    #[arg(short, long, value_name = "new-archive", value_hint = ValueHint::FilePath, value_parser = values::path(), conflicts_with_all = ["in_place"])]
    pub output: Option<PathBuf>,
    /// Replace the source archive
    ///
    /// The result is written beside the source and checked, then it takes the
    /// source's name in one step. The source stays as it was when that fails.
    #[arg(long, conflicts_with = "overwrite")]
    pub in_place: bool,
    /// Let --output replace an archive that exists
    #[arg(long)]
    pub overwrite: bool,
    /// Save only if the review still has this ID
    ///
    /// The dry run for the same destination shows the ID. Cannot be combined
    /// with --dry-run.
    #[arg(long, value_name = "id", value_parser = values::review_id(), conflicts_with = "dry_run")]
    pub expect_rewrite: Option<String>,
    /// Show what would be saved, and write nothing
    #[arg(short = 'n', long)]
    pub dry_run: bool,
}

/// `--preset` and what belongs to it.
#[derive(Args, Clone, Debug, Default)]
#[command(next_help_heading = "Preset")]
pub(crate) struct PresetUse {
    /// Use the settings of this preset
    ///
    /// Every option beside it wins over it. What neither says comes from the
    /// desktop's settings, then from the defaults here. --dry-run shows each
    /// value and where it is from. No preset is used unless you name one.
    #[arg(long, value_name = "name")]
    pub preset: Option<String>,
    /// Use a preset from an exported file without saving it
    ///
    /// Add --preset when the file has more than one.
    #[arg(long, value_name = "file", value_hint = ValueHint::FilePath, value_parser = values::path())]
    pub preset_file: Option<PathBuf>,
    /// Run the programs of the preset this once
    ///
    /// For a preset whose programs nobody approved on this computer.
    #[arg(long)]
    pub allow_programs: bool,
}

/// What follows a successful operation. See 'afc help post-actions'.
#[derive(Args, Clone, Debug, Default)]
#[command(next_help_heading = "After the work")]
pub(crate) struct After {
    /// Move the sources to the Trash or the Recycle Bin
    ///
    /// The sources are what was put into the archive, or with extract the
    /// archive and its volumes. They move only after the result was checked.
    /// Cannot be combined with --after-move-sources.
    #[arg(long, conflicts_with = "after_move_sources")]
    pub after_trash_sources: bool,
    /// Move the sources into this folder
    ///
    /// The folder must exist. Nothing in it is replaced.
    #[arg(long, value_name = "dir", value_hint = ValueHint::DirPath, value_parser = values::absolute_path())]
    pub after_move_sources: Option<PathBuf>,
    /// Run this program
    ///
    /// A path, which is not looked up in PATH, without a shell. The program
    /// gets a JSON document about the operation on standard input.
    #[arg(long, value_name = "program", value_hint = ValueHint::ExecutablePath, value_parser = values::absolute_path())]
    pub after_run: Option<PathBuf>,
    /// One argument for the program of --after-run
    ///
    /// May start with a hyphen. {archive}, {result} and {operation} as a whole
    /// argument stand for that value. Repeat in order.
    #[arg(long, value_name = "text", allow_hyphen_values = true)]
    pub after_run_argument: Vec<String>,
    /// End the program after this many seconds
    ///
    /// The default is 600.
    #[arg(long, value_name = "seconds")]
    pub after_run_limit: Option<u32>,
    /// Show the result in the file manager
    #[arg(long)]
    pub after_reveal: bool,
    /// Show a notification
    #[arg(long)]
    pub after_notify: bool,
    /// Read all of this from a JSON plan
    ///
    /// Instead of the other options of this group. A plan can run several
    /// programs.
    #[arg(long, value_name = "file", value_hint = ValueHint::FilePath, value_parser = values::absolute_path())]
    pub after_plan: Option<PathBuf>,
}
