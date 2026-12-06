//! Foreground extraction for the Midnight Commander user menu.

pub(super) mod extfs;
pub(super) mod installer;
mod report;

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, IsTerminal, Read, Write as _};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use arcforge_core::archive::{
    ArchiveError, ArchiveLimits, CancellationToken, DecoderMemory, ExtractionLimits,
    ExtractionSelection, ExtractionStatus, FilenamePolicy, MemoryLimit, escape_display,
    extract_archive, open_archive,
};

use super::{MAX_MEMORY_BYTES, Output, encoding, usage_error};
use report::BatchReport;

const MAX_REPLY_BYTES: u64 = 4096;
const CANCELED_EXIT: u8 = 130;
const MC_VERSION: &str = "GNU Midnight Commander 4.8.33";
const OTHER_PANEL: &[u8] = b"\n|other|\n";
const SELECTION: &[u8] = b"\n|selection|\n";
const ALWAYS_QUOTED: &[u8] = b"'\\\r\n\t\"; ?|[]{}<>`!$&*()";

enum Destination {
    Explicit(PathBuf),
    OtherPanel,
    Interactive,
}

struct Options {
    destination: Destination,
    policy: FilenamePolicy,
    prompt_encoding: bool,
    /// `--max-memory-bytes`, as the command line takes it.
    memory: Option<u64>,
}

/// How to let a decoder take the memory `error` says it needs, from
/// Midnight Commander: the user menu entry or the command line's extract
/// take `--max-memory-bytes`, as the command line's other commands do.
pub(super) fn memory_hint(error: &ArchiveError) -> Option<String> {
    let ArchiveError::MemoryNeeded { needed, limit } = error else {
        return None;
    };
    let amount = match limit {
        MemoryLimit::Available { .. } | MemoryLimit::Unmeasured { .. } => format!("{needed}"),
        MemoryLimit::Allowed { .. }
        | MemoryLimit::Background { .. }
        | MemoryLimit::Unasked { .. } => format!("{needed} or more"),
    };
    Some(format!(
        "To decode it anyway, extract it with arcforge-cli extract and {MAX_MEMORY_BYTES} {amount}."
    ))
}

impl Options {
    fn parse(args: &[OsString]) -> Result<Self, String> {
        let mut destination = None;
        let mut policy = FilenamePolicy::default();
        let mut encoding_given = false;
        let mut mode_given = false;
        let mut memory = None;
        let mut args = args.iter();
        while let Some(option) = args.next() {
            match option.to_str() {
                Some("--interactive") if destination.is_none() => {
                    destination = Some(Destination::Interactive);
                }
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
                Some(MAX_MEMORY_BYTES) if memory.is_none() => {
                    memory = Some(
                        args.next()
                            .and_then(|value| value.to_str())
                            .and_then(|text| text.parse::<u64>().ok())
                            .filter(|&number| number > 0)
                            .ok_or("--max-memory-bytes must be a positive integer")?,
                    );
                }
                _ => return Err("unrecognized or repeated Midnight Commander option".into()),
            }
        }
        let destination =
            destination.ok_or("choose --destination DIR, --other-panel, or --interactive")?;
        let prompt_encoding = matches!(destination, Destination::Interactive) && !encoding_given;
        if !prompt_encoding {
            policy.validate()?;
        }
        Ok(Self {
            destination,
            policy,
            prompt_encoding,
            memory,
        })
    }
}

struct Packet {
    source: PathBuf,
    other: Option<PathBuf>,
    selected: Vec<OsString>,
}

impl Packet {
    /// Read the menu's selection whole. The user marked every name in it,
    /// so it has no size or count limit; only framing and escapes that MC
    /// does not write are refused.
    fn read(mut input: impl Read) -> Result<Self, String> {
        let mut bytes = Vec::new();
        input
            .read_to_end(&mut bytes)
            .map_err(|error| format!("could not read the Midnight Commander selection: {error}"))?;
        let body = bytes
            .strip_suffix(b"\n")
            .ok_or("incomplete Midnight Commander selection")?;
        let (source, body) = split_field(body, OTHER_PANEL)?;
        let (other, selection) = split_field(body, SELECTION)?;
        let source = decode_path(source)?.ok_or("the current panel has no directory")?;
        let other = decode_path(other)?;
        let mut selected = decode_words(selection, None)?;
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
    Ok(decode_words(bytes, Some(1))?
        .pop()
        .map(|name| PathBuf::from(OsString::from_vec(name))))
}

// The quoted here-document carries MC's escaped bytes before the shell can
// turn backslash-LF into a continuation. Only unescaped spaces separate names.
// A field that holds one path takes at most one word; the selection takes
// as many as the user marked.
fn decode_words(bytes: &[u8], limit: Option<usize>) -> Result<Vec<Vec<u8>>, String> {
    let room = |words: &Vec<Vec<u8>>| limit.is_none_or(|limit| words.len() < limit);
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
            b' ' if !word.is_empty() && room(&words) => {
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
        if !room(&words) {
            return Err("too many Midnight Commander names".into());
        }
        words.push(word);
    }
    Ok(words)
}

fn local_panel(path: &Path) -> bool {
    path.is_absolute() && !vfs_path(path)
}

fn vfs_path(path: &Path) -> bool {
    path.as_os_str()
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
        if vfs_path(path) {
            return Err("choose a local OS directory".into());
        }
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

fn source_directory(packet: &Packet) -> Result<LocalDirectory, String> {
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
    Ok(source)
}

fn other_directory(packet: &Packet) -> Result<LocalDirectory, String> {
    let path = packet
        .other
        .as_deref()
        .filter(|path| local_panel(path))
        .ok_or("the opposite panel must be a local directory; choose an explicit destination")?;
    LocalDirectory::open(path)
}

fn prompt(terminal: &mut BufReader<File>, question: &str) -> Result<Option<Vec<u8>>, String> {
    let mut ask = || -> io::Result<_> {
        require_foreground(terminal.get_ref())?;
        terminal.get_mut().write_all(question.as_bytes())?;
        terminal.get_mut().flush()?;
        let mut reply = Vec::new();
        terminal
            .take(MAX_REPLY_BYTES + 1)
            .read_until(b'\n', &mut reply)?;
        Ok(reply)
    };
    let mut reply = ask().map_err(|error| format!("could not read the terminal reply: {error}"))?;
    if reply.is_empty() {
        return Ok(None);
    }
    if reply.pop() != Some(b'\n') || reply.contains(&0) {
        return Err("invalid or overlong terminal reply".into());
    }
    Ok(Some(reply))
}

fn require_foreground(terminal: impl std::os::fd::AsFd) -> io::Result<()> {
    if rustix::termios::tcgetpgrp(terminal)? != rustix::process::getpgrp() {
        return Err(io::Error::other(
            "bring the Midnight Commander action to the foreground",
        ));
    }
    Ok(())
}

fn interactive_destination(
    terminal: &mut BufReader<File>,
    packet: &Packet,
) -> Result<Option<LocalDirectory>, String> {
    let opposite = other_directory(packet).ok();
    let question = match &opposite {
        Some(dir) => format!(
            "Output folder [opposite panel, {}]: ",
            escape_display(&dir.path.to_string_lossy())
        ),
        None => "Enter an existing local output folder, or leave empty to cancel: ".into(),
    };
    let Some(reply) = prompt(terminal, &question)? else {
        return Ok(None);
    };
    if reply.is_empty() {
        return Ok(opposite);
    }
    let path = PathBuf::from(OsString::from_vec(reply));
    LocalDirectory::open(&path).map(Some)
}

struct Job {
    policy: FilenamePolicy,
    source: LocalDirectory,
    destination: LocalDirectory,
    selected: Vec<OsString>,
    memory: Option<u64>,
}

impl Job {
    fn prepare(args: &[OsString]) -> Result<Option<Self>, String> {
        let mut options = Options::parse(args)?;
        let mut terminal = if matches!(options.destination, Destination::Interactive) {
            if !io::stderr().is_terminal() {
                return Err("interactive extraction requires a foreground terminal".into());
            }
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .open("/dev/tty")
                .map_err(|error| format!("could not open a foreground terminal: {error}"))?;
            require_foreground(&file).map_err(|error| error.to_string())?;
            Some(BufReader::new(file))
        } else {
            None
        };
        let stdin = io::stdin();
        if stdin.is_terminal() {
            return Err("run this action from the Midnight Commander user menu".into());
        }
        let packet = Packet::read(stdin.lock())?;
        let source = source_directory(&packet)?;
        let destination = match options.destination {
            Destination::Explicit(path) => LocalDirectory::open(&path)?,
            Destination::OtherPanel => other_directory(&packet)?,
            Destination::Interactive => {
                let terminal = terminal.as_mut().expect("opened for interactive mode");
                let Some(destination) = interactive_destination(terminal, &packet)? else {
                    return Ok(None);
                };
                if options.prompt_encoding {
                    let Some(reply) = prompt(terminal, "Archive filename encoding [automatic]: ")?
                    else {
                        return Ok(None);
                    };
                    let label = std::str::from_utf8(&reply)
                        .map_err(|_| "the filename encoding label must be UTF-8")?
                        .trim();
                    options.policy.archive.encoding = if label.is_empty() {
                        None
                    } else {
                        encoding(label, true)?
                    };
                }
                options.policy.validate()?;
                destination
            }
        };
        Ok(Some(Self {
            policy: options.policy,
            source,
            destination,
            selected: packet.selected,
            memory: options.memory,
        }))
    }
}

pub(super) fn run(args: &[OsString]) -> Output {
    if args == ["--protocol"] {
        return Output {
            code: 0,
            text: format!("{}\n", installer::MENU_PROTOCOL),
        };
    }
    let job = match Job::prepare(args) {
        Ok(Some(job)) => job,
        Ok(None) => {
            return Output {
                code: CANCELED_EXIT,
                text: "Canceled.\n".into(),
            };
        }
        Err(error) => return usage_error(&error),
    };
    let flag = Arc::new(AtomicBool::new(false));
    let signal = match signal_hook::flag::register(signal_hook::consts::SIGINT, Arc::clone(&flag)) {
        Ok(signal) => signal,
        Err(error) => return setup_error(format!("could not register cancellation: {error}")),
    };
    let cancel = CancellationToken::from_shared_flag(flag);
    let output = match BatchReport::create() {
        Ok(report) => extract_batch(job, &cancel, report),
        Err(error) => setup_error(format!("could not create the batch report: {error}")),
    };
    signal_hook::low_level::unregister(signal);
    output
}

fn setup_error(message: String) -> Output {
    Output {
        code: 1,
        text: format!("arcforge-cli: {}\n", escape_display(&message)),
    }
}

fn extract_batch(job: Job, cancel: &CancellationToken, mut batch: BatchReport) -> Output {
    let Job {
        policy,
        source,
        destination,
        selected,
        memory,
    } = job;
    let mut succeeded = 0;
    let mut canceled = 0;
    let mut processed = 0;
    let mut interrupted = false;
    let mut changed = false;
    batch.append(&format!(
        "ArcForge extraction to {}\n",
        escape_display(&destination.path.to_string_lossy())
    ));
    // The user asked for the extraction and can stop it with Ctrl+C. A
    // decoder takes the memory available, or what --max-memory-bytes says.
    let decoder_memory = memory.map_or(DecoderMemory::Available, DecoderMemory::Allowed);
    let archive_limits = ArchiveLimits {
        decoder_memory,
        ..ArchiveLimits::user_started()
    };
    let mut extraction_limits = ExtractionLimits::default();
    extraction_limits.stream.decoder_memory = decoder_memory;
    for name in &selected {
        if batch.failed() {
            break;
        }
        if cancel.is_cancelled() {
            interrupted = true;
            break;
        }
        if !source.matches() || !destination.matches() {
            changed = true;
            break;
        }
        let input = source.path.join(name);
        let stem = Path::new(name)
            .file_stem()
            .filter(|stem| !matches!(stem.as_bytes(), b"." | b".."))
            .unwrap_or(name);
        let output = destination.path.join(stem);
        let label = escape_display(&name.to_string_lossy());
        let started = format!(
            "Extracting {} of {}. {label}\n",
            processed + 1,
            selected.len()
        );
        batch.save(&started);
        if batch.failed() {
            break;
        }
        if io::stderr().is_terminal() {
            let _ = io::stderr().write_all(started.as_bytes());
        }
        let opened = open_archive(&input, &policy, &archive_limits, cancel);
        if !cancel.is_cancelled() && (!source.matches() || !destination.matches()) {
            changed = true;
            break;
        }
        processed += 1;
        let mut text = String::new();
        match opened.and_then(|snapshot| {
            extract_archive(
                &snapshot,
                &ExtractionSelection::All,
                &output,
                &extraction_limits,
                cancel,
                &mut |_| {},
            )
        }) {
            Ok(report) => {
                if report.status == ExtractionStatus::Completed {
                    succeeded += 1;
                    let _ = writeln!(text, "{label}: extracted {} file(s)", report.files_written);
                } else {
                    if report.status == ExtractionStatus::Cancelled {
                        canceled += 1;
                        interrupted = true;
                    }
                    let hint = report.error.as_ref().and_then(memory_hint);
                    let detail = report.error.map_or_else(
                        || "extraction stopped".into(),
                        |error| escape_display(&error.to_string()),
                    );
                    let _ = writeln!(text, "{label}: {detail}");
                    if let Some(hint) = hint {
                        let _ = writeln!(text, "  {hint}");
                    }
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
            Err(ArchiveError::Cancelled) => {
                canceled += 1;
                interrupted = true;
                let _ = writeln!(text, "{label}: canceled");
            }
            Err(error) => {
                let _ = writeln!(text, "{label}: {}", escape_display(&error.to_string()));
                if let Some(hint) = memory_hint(&error) {
                    let _ = writeln!(text, "  {hint}");
                }
            }
        }
        batch.append(&text);
        if interrupted {
            break;
        }
    }
    let failed = processed - succeeded - canceled;
    let skipped = selected.len() - processed;
    let mut ending = String::new();
    if changed {
        ending.push_str("The source or destination directory changed during the batch.\n");
    }
    for name in &selected[processed..] {
        let _ = writeln!(
            ending,
            "{}: skipped",
            escape_display(&name.to_string_lossy())
        );
    }
    let _ = writeln!(
        ending,
        "{succeeded} succeeded, {failed} failed, {skipped} skipped"
    );
    if interrupted {
        let _ = writeln!(
            ending,
            "Batch canceled. {canceled} active archive(s) canceled."
        );
    }
    batch.append(&ending);
    batch.finish(if interrupted {
        CANCELED_EXIT
    } else if failed == 0 && skipped == 0 {
        0
    } else {
        4
    })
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
