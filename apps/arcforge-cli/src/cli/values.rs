//! How the values of options are read. A value that cannot be used is
//! reported as `'--option' does not accept 'value': reason`, so each reason
//! here says what to write instead.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use arcforge_core::archive::preset::{PresetFormat, PresetKind, PresetLevel};
use arcforge_core::archive::rar::RarRecoveryVolumes;
use arcforge_core::archive::tar::TarVariant;
use arcforge_core::archive::{
    AppleDoubleChoice, ConflictChoice, ConversionFormat, EntryId, FilenameEncoding, FilterKind,
    ListingFormat, NameCandidateId, NameChoice, UpdateMode, VolumeKind, ZipSizeMode,
};
use arcforge_core::settings::ZipWriteProfile;
use clap::builder::{OsStringValueParser, PossibleValue, PossibleValuesParser, TypedValueParser};

use super::args::{Color, Compression, EncodingChoice, EntryEncoding, EntryName};
use super::completion::Dialect;

/// One of several words. Help and completion show them, and a wrong one is
/// answered with the closest.
fn words<T: Clone + Send + Sync + 'static>(
    choices: Vec<(PossibleValue, T)>,
) -> impl TypedValueParser<Value = T> {
    let values: Vec<_> = choices.iter().map(|(value, _)| value.clone()).collect();
    PossibleValuesParser::new(values).map(move |word| {
        choices
            .iter()
            .find(|(value, _)| value.matches(&word, false))
            .map(|(_, choice)| choice.clone())
            .expect("the parser accepts only these words")
    })
}

fn word(name: impl Into<String>) -> PossibleValue {
    PossibleValue::new(name.into())
}

pub(super) fn color() -> impl TypedValueParser<Value = Color> {
    words(vec![
        (word("auto"), Color::Auto),
        (word("always"), Color::Always),
        (word("never"), Color::Never),
    ])
}

pub(super) fn zip_write_limits() -> impl TypedValueParser<Value = ZipWriteProfile> {
    words(vec![
        (
            word("no-limits").help("No limit (default)"),
            ZipWriteProfile::NoLimits,
        ),
        (
            word("standard")
                .help("100,000 entries, 1 GiB an entry, 4 GiB in total, 8 GiB of reads, 5 minutes"),
            ZipWriteProfile::Standard,
        ),
        (
            word("large-archives")
                .help("16 GiB an entry, 64 GiB in total, 160 GiB of reads, 30 minutes"),
            ZipWriteProfile::LargeArchives,
        ),
    ])
}

pub(super) fn kind() -> impl TypedValueParser<Value = FilterKind> {
    words(vec![
        (word("file"), FilterKind::File),
        (word("folder"), FilterKind::Folder),
        (
            word("empty-folder").help("A folder with no file in it"),
            FilterKind::EmptyFolder,
        ),
        (word("link"), FilterKind::Link),
        (
            word("special").help("A device, a pipe or a socket"),
            FilterKind::Special,
        ),
    ])
}

/// What to do with a path that exists, for `--if-exists` and `--folders`.
fn conflicts(
    applies: fn(ConflictChoice) -> bool,
    help: fn(ConflictChoice) -> &'static str,
) -> impl TypedValueParser<Value = ConflictChoice> {
    let all = [
        ConflictChoice::Stop,
        ConflictChoice::Merge,
        ConflictChoice::Skip,
        ConflictChoice::Replace,
        ConflictChoice::KeepBoth,
        ConflictChoice::KeepNewer,
    ];
    words(
        all.into_iter()
            .filter(|choice| applies(*choice))
            .map(|choice| (word(choice.name()).help(help(choice)), choice))
            .collect(),
    )
}

pub(super) fn if_exists() -> impl TypedValueParser<Value = ConflictChoice> {
    conflicts(ConflictChoice::applies_to_files, |choice| match choice {
        ConflictChoice::Stop => "End before anything is written (default)",
        ConflictChoice::Skip => "Keep the file on disk",
        ConflictChoice::Replace => "Write the archive's file in its place",
        ConflictChoice::KeepBoth => "Write the archive's file under a new name",
        ConflictChoice::KeepNewer => "Replace it only with a newer file",
        ConflictChoice::Merge => unreachable!("a folder's choice"),
    })
}

pub(super) fn folders() -> impl TypedValueParser<Value = ConflictChoice> {
    conflicts(ConflictChoice::applies_to_folders, |choice| match choice {
        ConflictChoice::Merge => "Write into the folder (default)",
        ConflictChoice::Stop => "End before anything is written",
        ConflictChoice::Skip => "Leave out the folder and all in it",
        ConflictChoice::KeepBoth => "Write the folder under a new name",
        _ => unreachable!("a file's choice"),
    })
}

/// What to do with a name that the destination cannot use.
pub(super) fn names() -> impl TypedValueParser<Value = NameChoice> {
    words(vec![
        (
            word(NameChoice::Stop.name()).help("End before anything is written"),
            NameChoice::Stop,
        ),
        (
            word(NameChoice::Change.name()).help("Write it under a new name (default)"),
            NameChoice::Change,
        ),
    ])
}

/// `PATH=ACTION` of `--choice`.
pub(super) fn path_choice() -> impl TypedValueParser<Value = (String, ConflictChoice)> {
    text(|value| {
        let (path, action) = value
            .rsplit_once('=')
            .ok_or("write a path of the dry run, = and an action")?;
        let path = path.trim_end_matches('/');
        if path.is_empty() {
            return Err("write a path before =".into());
        }
        let choice = ConflictChoice::parse(action)
            .ok_or("the action after = is stop, skip, replace, keep-both, keep-newer or merge")?;
        Ok((path.to_owned(), choice))
    })
}

/// `macos` says whether the help is for a system that can apply the
/// metadata.
pub(super) fn apple_double(macos: bool) -> impl TypedValueParser<Value = AppleDoubleChoice> {
    words(vec![
        (
            word(AppleDoubleChoice::Apply.key())
                .help("Set it on the extracted item, and write no ._ file (default)")
                .hide(!macos),
            AppleDoubleChoice::Apply,
        ),
        (
            word(AppleDoubleChoice::Keep.key()).help("Write each ._ file as it is"),
            AppleDoubleChoice::Keep,
        ),
        (
            word(AppleDoubleChoice::Skip.key()).help(if macos {
                "Leave the metadata out"
            } else {
                "Leave the metadata out (default)"
            }),
            AppleDoubleChoice::Skip,
        ),
    ])
}

pub(super) fn update_mode() -> impl TypedValueParser<Value = UpdateMode> {
    words(
        UpdateMode::ALL
            .into_iter()
            .map(|mode| {
                let help = match mode {
                    UpdateMode::AddReplace => {
                        "Add new items and replace files that exist (default)"
                    }
                    UpdateMode::UpdateNewer => "Add new items and replace only older files",
                    UpdateMode::Freshen => "Replace only older files, and add nothing",
                    UpdateMode::Synchronize => {
                        "Make the archive folder match one disk folder, and delete what that lacks"
                    }
                };
                (word(mode.name()).help(help), mode)
            })
            .collect(),
    )
}

/// The formats `create` writes in this build: one list for the parser, the
/// help and completion.
pub(super) fn create_format() -> impl TypedValueParser<Value = PresetFormat> {
    words(
        PresetFormat::writable()
            .into_iter()
            .map(|format| (word(format.name()).help(format.label()), format))
            .collect(),
    )
}

pub(super) fn conversion_format() -> impl TypedValueParser<Value = ConversionFormat> {
    words(
        ["zip", "7z", "tar"]
            .into_iter()
            .filter_map(|name| Some((word(name), ConversionFormat::parse(name)?)))
            .collect(),
    )
}

pub(super) fn listing_format() -> impl TypedValueParser<Value = ListingFormat> {
    words(vec![
        (
            word("csv").help("UTF-8 CSV with a header row (default)"),
            ListingFormat::Csv,
        ),
        (
            word("text").help("Tab-separated, with control characters escaped"),
            ListingFormat::Text,
        ),
    ])
}

pub(super) fn compression() -> impl TypedValueParser<Value = Compression> {
    words(vec![
        (word("deflate").help("ZIP, default"), Compression::Deflate),
        (word("stored").help("Not compressed"), Compression::Stored),
        (
            word("bzip2").help("ZIP, levels 1 to 9, default 9"),
            Compression::Bzip2,
        ),
        (
            word("lzma").help("ZIP, levels 1 to 9, default 6"),
            Compression::Lzma,
        ),
        (word("xpress").help("WIM, faster"), Compression::Xpress),
        (word("lzx").help("WIM, default, smaller"), Compression::Lzx),
    ])
}

pub(super) fn zip_size() -> impl TypedValueParser<Value = ZipSizeMode> {
    words(vec![
        (
            word("auto").help("Use ZIP64 where the sizes need it (default)"),
            ZipSizeMode::AllowZip64,
        ),
        (
            word("classic").help("Fail instead of using ZIP64"),
            ZipSizeMode::Classic,
        ),
    ])
}

pub(super) fn volume_kind() -> impl TypedValueParser<Value = VolumeKind> {
    words(vec![
        (
            word(VolumeKind::Native.name()).help("name.z01, name.z02 and name.zip (default)"),
            VolumeKind::Native,
        ),
        (
            word(VolumeKind::Numbered.name()).help("name.zip.001, name.zip.002 and on"),
            VolumeKind::Numbered,
        ),
    ])
}

pub(super) fn tar_variant() -> impl TypedValueParser<Value = TarVariant> {
    words(vec![
        (word("pax").help("Default"), TarVariant::Pax),
        (word("ustar"), TarVariant::Ustar),
        (word("gnu"), TarVariant::Gnu),
    ])
}

pub(super) fn preset_kind() -> impl TypedValueParser<Value = PresetKind> {
    words(
        PresetKind::ALL
            .into_iter()
            .map(|kind| (word(kind.name()), kind))
            .collect(),
    )
}

pub(super) fn shell() -> impl TypedValueParser<Value = Dialect> {
    words(
        Dialect::ALL
            .into_iter()
            .map(|shell| (word(shell.name()), shell))
            .collect(),
    )
}

/// A value that is text, read by `read`.
fn text<T: Clone + Send + Sync + 'static>(
    read: fn(&str) -> Result<T, String>,
) -> impl TypedValueParser<Value = T> {
    native(move |value| read(value.to_str().ok_or("it must be UTF-8")?))
}

/// A value the file system may have given, read by `read`.
fn native<T: Clone + Send + Sync + 'static>(
    read: impl Fn(&OsStr) -> Result<T, String> + Clone + Send + Sync + 'static,
) -> impl TypedValueParser<Value = T> {
    OsStringValueParser::new().try_map(move |value: OsString| read(&value))
}

/// A path as it was written.
pub(super) fn path() -> impl TypedValueParser<Value = PathBuf> {
    native(|value| {
        if value.is_empty() {
            return Err("a path cannot be empty".into());
        }
        Ok(PathBuf::from(value))
    })
}

/// A path, made absolute now: an action after the work may run in another
/// folder.
pub(super) fn absolute_path() -> impl TypedValueParser<Value = PathBuf> {
    native(|value| {
        if value.is_empty() {
            return Err("a path cannot be empty".into());
        }
        std::path::absolute(value).map_err(|error| format!("the path cannot be used: {error}"))
    })
}

/// A path that must already be absolute.
pub(super) fn full_path() -> impl TypedValueParser<Value = PathBuf> {
    native(|value| {
        let path = PathBuf::from(value);
        if !path.is_absolute() {
            return Err("write the whole path, from the root".into());
        }
        Ok(path)
    })
}

pub(super) fn program() -> impl TypedValueParser<Value = OsString> {
    native(|value| {
        if value.is_empty() {
            return Err("write a name or a path".into());
        }
        Ok(value.to_owned())
    })
}

/// `NAME=PATH`, both as the system has them.
pub(super) fn sidecar() -> impl TypedValueParser<Value = (OsString, PathBuf)> {
    native(|value| {
        crate::split_sidecar(value)
            .ok_or_else(|| "write the name the archive needs, = and the file to use".into())
    })
}

pub(super) fn interpretation() -> impl TypedValueParser<Value = String> {
    text(|value| {
        if value.is_empty() {
            return Err("write an interpretation, such as zip@4096".into());
        }
        Ok(value.to_owned())
    })
}

fn entry_id(value: &str) -> Result<EntryId, String> {
    value
        .parse()
        .map_err(|_| "an entry ID is a whole number from 'afc list'".into())
}

pub(super) fn entry() -> impl TypedValueParser<Value = EntryId> {
    text(entry_id)
}

/// `ID[=INTERPRETATION]` of `--inner`.
pub(super) fn inner() -> impl TypedValueParser<Value = (EntryId, Option<String>)> {
    text(|value| {
        let (id, open_as) = match value.split_once('=') {
            Some((_, "")) => return Err("write an interpretation after =".into()),
            Some((id, choice)) => (id, Some(choice.to_owned())),
            None => (value, None),
        };
        Ok((entry_id(id)?, open_as))
    })
}

const POSITIVE: &str = "write a whole number above zero";

pub(super) fn positive() -> impl TypedValueParser<Value = u64> {
    text(|value| {
        value
            .parse()
            .ok()
            .filter(|number| *number > 0)
            .ok_or_else(|| POSITIVE.into())
    })
}

pub(super) fn positive_u32() -> impl TypedValueParser<Value = u32> {
    text(|value| {
        value
            .parse()
            .ok()
            .filter(|number| *number > 0)
            .ok_or_else(|| format!("write a whole number from 1 to {}", u32::MAX))
    })
}

/// `--max-bytes` of `preview`.
pub(super) fn preview_bytes() -> impl TypedValueParser<Value = u64> {
    text(|value| {
        value
            .parse()
            .ok()
            .filter(|bytes| (1..=1024 * 1024).contains(bytes))
            .ok_or_else(|| "write a number from 1 to 1048576".into())
    })
}

pub(super) fn size() -> impl TypedValueParser<Value = u64> {
    text(parse_size)
}

/// A byte count: a number alone, with k, m or g for 1,000, 1,000,000 and
/// 1,000,000,000 bytes as `rar -v` reads them, or with KiB, MiB or GiB for
/// powers of 1,024.
pub(crate) fn parse_size(text: &str) -> Result<u64, String> {
    let invalid = || "write a number of bytes above zero, with k, m, g, KiB, MiB or GiB if needed";
    let text = text.trim();
    let split = text
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(text.len());
    let (digits, unit) = text.split_at(split);
    let unit_size: u64 = match unit.to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "k" | "kb" => 1_000,
        "m" | "mb" => 1_000_000,
        "g" | "gb" => 1_000_000_000,
        "kib" => 1 << 10,
        "mib" => 1 << 20,
        "gib" => 1 << 30,
        _ => return Err(invalid().into()),
    };
    digits
        .parse::<u64>()
        .ok()
        .and_then(|count| count.checked_mul(unit_size))
        .filter(|&size| size > 0)
        .ok_or_else(|| invalid().into())
}

/// A number, or `smallest`. What a number means depends on the format, so
/// its range is checked when the format is known.
pub(super) fn level() -> impl TypedValueParser<Value = PresetLevel> {
    text(|value| {
        if value == "smallest" {
            return Ok(PresetLevel::Smallest);
        }
        value
            .parse()
            .map(PresetLevel::Number)
            .map_err(|_| "write a whole number, or smallest for RAR 5".into())
    })
}

/// A percent of the archive, 1 to 100, with or without `%`, as `rar -rr3%`
/// and `-rr3` give it.
pub(super) fn recovery_record() -> impl TypedValueParser<Value = u8> {
    text(|value| {
        value
            .strip_suffix('%')
            .unwrap_or(value)
            .parse()
            .ok()
            .filter(|percent| (1..=100).contains(percent))
            .ok_or_else(|| "write a percent from 1 to 100, such as 3%".into())
    })
}

/// A count, or a percent of the volumes with `%`, as `rar -rv2` and
/// `-rv10%` give it.
pub(super) fn recovery_volumes() -> impl TypedValueParser<Value = RarRecoveryVolumes> {
    text(|value| {
        match value.strip_suffix('%') {
            Some(percent) => percent
                .parse()
                .ok()
                .filter(|percent| (1..=100).contains(percent))
                .map(RarRecoveryVolumes::Percent),
            None => value
                .parse()
                .ok()
                .filter(|count| *count >= 1)
                .map(RarRecoveryVolumes::Count),
        }
        .ok_or_else(|| "write a count such as 2, or a percent of the volumes such as 10%".into())
    })
}

/// 64 hexadecimal digits, in lower case.
fn digest(value: &str, what: &str) -> Result<String, String> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("{what} is 64 hexadecimal digits"));
    }
    Ok(value.to_ascii_lowercase())
}

pub(super) fn revision() -> impl TypedValueParser<Value = String> {
    text(|value| digest(value, "a metadata revision from 'afc list' or 'afc info'"))
}

pub(super) fn sha256() -> impl TypedValueParser<Value = String> {
    text(|value| digest(value, "a SHA-256 digest"))
}

pub(super) fn review_id() -> impl TypedValueParser<Value = String> {
    text(|value| digest(value, "a review ID from --dry-run"))
}

pub(super) fn plan_id() -> impl TypedValueParser<Value = String> {
    text(|value| digest(value, "a plan ID from --dry-run"))
}

/// The revision `inventory` reports, which is compared as it is written.
pub(super) fn view_revision() -> impl TypedValueParser<Value = String> {
    text(|value| {
        if value.len() != 64
            || !value
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(
                "a view revision from 'afc inventory' is 64 lowercase hexadecimal digits".into(),
            );
        }
        Ok(value.to_owned())
    })
}

/// An encoding by its name or an alias. `auto` is ArcForge's own choice.
pub(super) fn encoding(auto: bool) -> impl TypedValueParser<Value = EncodingChoice> {
    let mut values = Vec::new();
    if auto {
        values.push(PossibleValue::new("auto").help("What ArcForge chooses (default)"));
    }
    values.extend(FilenameEncoding::ALL.iter().map(|encoding| {
        let codec = encoding.codec();
        PossibleValue::new(codec.canonical_name).aliases(codec.aliases.iter().copied())
    }));
    PossibleValuesParser::new(values).map(|word| {
        EncodingChoice((!word.eq_ignore_ascii_case("auto")).then(|| {
            FilenameEncoding::parse(&word).expect("the parser accepts only these encodings")
        }))
    })
}

pub(crate) fn encoding_choice(label: &str, auto: bool) -> Result<EncodingChoice, String> {
    if auto && label.eq_ignore_ascii_case("auto") {
        return Ok(EncodingChoice(None));
    }
    FilenameEncoding::parse(label)
        .map(|encoding| EncodingChoice(Some(encoding)))
        .ok_or_else(|| {
            let names: Vec<_> = auto
                .then_some("auto")
                .into_iter()
                .chain(
                    FilenameEncoding::ALL
                        .iter()
                        .map(|encoding| encoding.as_str()),
                )
                .collect();
            format!("the encoding is one of {}", names.join(", "))
        })
}

/// Whether `--filename-encoding` also applies to a name that declares an
/// encoding.
pub(super) fn encoding_mode() -> impl TypedValueParser<Value = bool> {
    words(vec![(word("fallback"), false), (word("force"), true)])
}

fn entry_pair(value: &str) -> Result<(EntryId, &str), String> {
    let (id, rest) = value
        .split_once('=')
        .ok_or("write an entry ID, = and the choice")?;
    Ok((entry_id(id)?, rest))
}

pub(super) fn entry_encoding(auto: bool) -> impl TypedValueParser<Value = EntryEncoding> {
    native(move |value| {
        let (entry, label) = entry_pair(value.to_str().ok_or("it must be UTF-8")?)?;
        Ok(EntryEncoding {
            entry,
            encoding: encoding_choice(label, auto)?,
        })
    })
}

pub(super) fn entry_name() -> impl TypedValueParser<Value = EntryName> {
    text(|value| {
        let (entry, candidate) = entry_pair(value)?;
        let candidate = NameCandidateId::parse(candidate)
            .ok_or("the choice is a candidate from 'afc list --json'")?;
        Ok(EntryName { entry, candidate })
    })
}
