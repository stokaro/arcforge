//! Foreground extraction for the Midnight Commander user menu.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, IsTerminal, Read};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use arcforge_core::archive::{
    ArchiveLimits, CancellationToken, ExtractionLimits, ExtractionSelection, ExtractionStatus,
    FilenamePolicy, escape_display, extract_archive, open_archive,
};

use super::{Output, encoding, usage_error};

const MAX_PACKET_BYTES: usize = 1024 * 1024;
const MAX_SELECTED: usize = 4096;
const OTHER_PANEL: &[u8] = b"\n|other|\n";
const SELECTION: &[u8] = b"\n|selection|\n";
const ALWAYS_QUOTED: &[u8] = b"'\\\r\n\t\"; ?|[]{}<>`!$&*()";

enum Destination {
    Explicit(PathBuf),
    OtherPanel,
}

struct Options {
    destination: Destination,
    policy: FilenamePolicy,
}

impl Options {
    fn parse(args: &[OsString]) -> Result<Self, String> {
        let mut destination = None;
        let mut policy = FilenamePolicy::default();
        let mut encoding_given = false;
        let mut mode_given = false;
        let mut args = args.iter();
        while let Some(option) = args.next() {
            match option.to_str() {
                Some("--other-panel") if destination.is_none() => {
                    destination = Some(Destination::OtherPanel);
                }
                Some("--destination") if destination.is_none() => {
                    let path = args
                        .next()
                        .filter(|value| !value.is_empty())
                        .ok_or("--destination requires a local directory path")?;
                    destination = Some(Destination::Explicit(PathBuf::from(path)));
                }
                Some("--filename-encoding") if !encoding_given => {
                    let label = args
                        .next()
                        .and_then(|value| value.to_str())
                        .ok_or("--filename-encoding requires a name")?;
                    policy.archive.encoding = encoding(label, true)?;
                    encoding_given = true;
                }
                Some("--filename-encoding-mode") if !mode_given => {
                    policy.archive.recovery = match args.next().and_then(|value| value.to_str()) {
                        Some("fallback") => false,
                        Some("force") => true,
                        _ => {
                            return Err(
                                "--filename-encoding-mode requires fallback or force".into()
                            );
                        }
                    };
                    mode_given = true;
                }
                _ => return Err("unrecognized or repeated Midnight Commander option".into()),
            }
        }
        policy.validate()?;
        Ok(Self {
            destination: destination.ok_or("choose --destination DIR or --other-panel")?,
            policy,
        })
    }
}

struct Packet {
    source: PathBuf,
    other: Option<PathBuf>,
    selected: Vec<OsString>,
}

impl Packet {
    fn read(input: impl Read) -> Result<Self, String> {
        let mut bytes = Vec::new();
        input
            .take((MAX_PACKET_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|error| format!("could not read the Midnight Commander selection: {error}"))?;
        if bytes.len() > MAX_PACKET_BYTES {
            return Err("Midnight Commander selection is too large".into());
        }
        let body = bytes
            .strip_suffix(b"\n")
            .ok_or("incomplete Midnight Commander selection")?;
        let (source, body) = split_field(body, OTHER_PANEL)?;
        let (other, selection) = split_field(body, SELECTION)?;
        let source = decode_path(source)?.ok_or("the current panel has no directory")?;
        let other = decode_path(other)?;
        let mut selected = decode_words(selection, MAX_SELECTED)?;
        if selected.is_empty() {
            return Err("select an archive or mark a batch in Midnight Commander".into());
        }
        for name in &mut selected {
            // MC prefixes a basename beginning with '-' with './'.
            if name.starts_with(b"./-") {
                name.drain(..2);
            }
            if matches!(name.as_slice(), b"." | b"..") || name.contains(&b'/') {
                return Err("the selection contains an invalid archive name".into());
            }
        }
        Ok(Self {
            source,
            other,
            selected: selected.into_iter().map(OsString::from_vec).collect(),
        })
    }
}

fn split_field<'a>(input: &'a [u8], marker: &[u8]) -> Result<(&'a [u8], &'a [u8]), String> {
    let boundary = input
        .windows(marker.len())
        .position(|window| window == marker)
        .ok_or("invalid Midnight Commander selection framing")?;
    Ok((&input[..boundary], &input[boundary + marker.len()..]))
}

fn decode_path(bytes: &[u8]) -> Result<Option<PathBuf>, String> {
    Ok(decode_words(bytes, 1)?
        .pop()
        .map(|name| PathBuf::from(OsString::from_vec(name))))
}

// The quoted here-document carries MC's escaped bytes before the shell can
// turn backslash-LF into a continuation. Only unescaped spaces separate names.
fn decode_words(bytes: &[u8], limit: usize) -> Result<Vec<Vec<u8>>, String> {
    fn needs_quote(byte: u8, first: bool) -> bool {
        ALWAYS_QUOTED.contains(&byte) || (first && matches!(byte, b'#' | b'~'))
    }

    let mut words = Vec::new();
    let mut word = Vec::new();
    let mut bytes = bytes.iter().copied();
    while let Some(byte) = bytes.next() {
        match byte {
            b'\\' => {
                let literal = bytes
                    .next()
                    .filter(|&literal| needs_quote(literal, word.is_empty()))
                    .ok_or("invalid Midnight Commander filename escape")?;
                word.push(literal);
            }
            b' ' if !word.is_empty() && words.len() < limit => {
                words.push(std::mem::take(&mut word));
            }
            b' ' | b'\0' => return Err("invalid or too many Midnight Commander names".into()),
            literal if needs_quote(literal, word.is_empty()) => {
                return Err("unescaped byte in Midnight Commander selection".into());
            }
            literal => word.push(literal),
        }
    }
    if !word.is_empty() {
        if words.len() == limit {
            return Err("too many Midnight Commander names".into());
        }
        words.push(word);
    }
    Ok(words)
}

fn local_panel(path: &Path) -> bool {
    path.is_absolute()
        && !path
            .as_os_str()
            .as_bytes()
            .windows(3)
            .any(|bytes| bytes == b"://")
}

#[derive(Debug)]
struct LocalDirectory {
    path: PathBuf,
    identity: (u64, u64),
}

impl LocalDirectory {
    fn open(path: &Path) -> Result<Self, String> {
        let path = fs::canonicalize(path)
            .map_err(|error| format!("could not open a local directory: {error}"))?;
        let identity = Self::identity(&path)
            .map_err(|error| format!("could not verify a local directory: {error}"))?;
        Ok(Self { path, identity })
    }

    fn identity(path: &Path) -> io::Result<(u64, u64)> {
        let info = fs::symlink_metadata(path)?;
        if !info.is_dir() {
            return Err(io::Error::other("expected a local directory"));
        }
        Ok((info.dev(), info.ino()))
    }

    fn matches(&self) -> bool {
        Self::identity(&self.path).is_ok_and(|identity| identity == self.identity)
    }
}

fn directories(
    packet: &Packet,
    destination: Destination,
) -> Result<(LocalDirectory, LocalDirectory), String> {
    if !local_panel(&packet.source) {
        return Err("the current panel must be a local directory".into());
    }
    let cwd = std::env::current_dir()
        .and_then(fs::canonicalize)
        .map_err(|error| format!("could not verify the current directory: {error}"))?;
    let source = LocalDirectory::open(&packet.source)?;
    if source.path != cwd {
        return Err("the current panel does not match the command's working directory".into());
    }
    let destination = match destination {
        Destination::Explicit(path) => LocalDirectory::open(&path)?,
        Destination::OtherPanel => {
            let path = packet
                .other
                .as_deref()
                .filter(|path| local_panel(path))
                .ok_or(
                    "the opposite panel must be a local directory; choose an explicit destination",
                )?;
            LocalDirectory::open(path)?
        }
    };
    Ok((source, destination))
}

pub(super) fn run(args: &[OsString]) -> Output {
    let prepare = || {
        let options = Options::parse(args)?;
        let stdin = io::stdin();
        if stdin.is_terminal() {
            return Err("run this action from the Midnight Commander user menu".to_owned());
        }
        let packet = Packet::read(stdin.lock())?;
        let (source, destination) = directories(&packet, options.destination)?;
        Ok((options.policy, source, destination, packet.selected))
    };
    let (policy, source, destination, selected) = match prepare() {
        Ok(selection) => selection,
        Err(error) => return usage_error(&error),
    };

    let mut text = String::new();
    let mut succeeded = 0;
    let mut processed = 0;
    let cancel = CancellationToken::new();
    let archive_limits = ArchiveLimits::default();
    let extraction_limits = ExtractionLimits::default();
    for name in &selected {
        if !source.matches() || !destination.matches() {
            break;
        }
        let input = source.path.join(name);
        let stem = Path::new(name)
            .file_stem()
            .filter(|stem| !matches!(stem.as_bytes(), b"." | b".."))
            .unwrap_or(name);
        let output = destination.path.join(stem);
        let label = escape_display(&name.to_string_lossy());
        let opened = open_archive(&input, &policy, &archive_limits, &cancel);
        if !source.matches() || !destination.matches() {
            break;
        }
        processed += 1;
        match opened.and_then(|snapshot| {
            extract_archive(
                &snapshot,
                &ExtractionSelection::All,
                &output,
                &extraction_limits,
                &cancel,
                &mut |_| {},
            )
        }) {
            Ok(report) => {
                if report.status == ExtractionStatus::Completed {
                    succeeded += 1;
                    let _ = writeln!(text, "{label}: extracted {} file(s)", report.files_written);
                } else {
                    let detail = report.error.map_or_else(
                        || "extraction stopped".into(),
                        |error| escape_display(&error.to_string()),
                    );
                    let _ = writeln!(text, "{label}: {detail}");
                    if report.destination_created {
                        let _ = writeln!(
                            text,
                            "  Retained output at {}",
                            escape_display(&report.destination)
                        );
                    }
                }
                for warning in report.warnings {
                    let _ = writeln!(text, "  Warning: {}", escape_display(&warning));
                }
            }
            Err(error) => {
                let _ = writeln!(text, "{label}: {}", escape_display(&error.to_string()));
            }
        }
    }
    let failed = processed - succeeded;
    let skipped = selected.len() - processed;
    if skipped > 0 {
        text.push_str("The source or destination directory changed during the batch.\n");
    }
    let _ = writeln!(
        text,
        "{succeeded} succeeded, {failed} failed, {skipped} skipped"
    );
    Output {
        code: if failed == 0 && skipped == 0 { 0 } else { 4 },
        text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replacement_directory_does_not_match_the_batch_directory() {
        let root = std::env::temp_dir().join(format!("arcforge-mc-parent-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("destination");
        fs::create_dir(&path).unwrap();
        let directory = LocalDirectory::open(&path).unwrap();
        assert!(directory.matches());
        fs::rename(&path, root.join("original")).unwrap();
        fs::create_dir(&path).unwrap();
        let matches = directory.matches();
        fs::remove_dir_all(&root).unwrap();
        assert!(!matches);
    }
}
