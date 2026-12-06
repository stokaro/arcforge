//! Checksum lists of entry contents (#45), in the format of GNU
//! `sha256sum`: one line per file, the SHA-256 of its uncompressed bytes in
//! lowercase hexadecimal, two spaces and its path in the archive. A path
//! with a backslash, a line feed or a carriage return is escaped as
//! `sha256sum` does: the line starts with a backslash and those characters
//! are written as `\\`, `\n` and `\r`. `sha256sum --check` can read the
//! list against an extracted copy, and ArcForge can check it against the
//! archive without extracting it.
//!
//! A digest says the bytes are the ones listed. It says nothing about who
//! made the archive.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write as _};

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::free_space::SpaceChecked;
use super::integrity::{EntryVerdict, IntegrityMode, TestOutcome, TestProgress, test_archive};
use super::source::ListedFolder;
use super::{
    ArchiveError, ArchiveSnapshot, CancellationToken, EntryId, EntryKind, StreamLimits, TestReport,
};

/// How many lines, blank ones included, a pass over a list reads between
/// checks for cancellation.
const CANCEL_INTERVAL: u64 = 4096;

/// The longest line a list may have: longer than any path in an archive
/// ArcForge opens, escaped. The longest name a format holds is a 7z one,
/// at most half of the 128 MiB header in UTF-16, so at most 192 MiB in
/// UTF-8. A line is read whole, so this also bounds the memory of a file
/// that is not a list at all, such as a disk image given by mistake.
const MAX_LINE_BYTES: u64 = 256 << 20;

/// One line of a checksum list.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ListedChecksum {
    pub path: String,
    pub sha256: String,
}

/// Why a checksum list cannot be used, with its 1-based line, or 0 for the
/// list as a whole.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChecksumListError {
    pub line: u64,
    pub reason: String,
}

impl ChecksumListError {
    fn whole(reason: impl Into<String>) -> Self {
        Self {
            line: 0,
            reason: reason.into(),
        }
    }
}

impl std::fmt::Display for ChecksumListError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.line == 0 {
            write!(formatter, "{}", self.reason)
        } else {
            write!(formatter, "line {}: {}", self.line, self.reason)
        }
    }
}

/// Why checking a list against an archive failed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ChecksumCheckError {
    /// The archive could not be checked, or the check was canceled.
    Archive(ArchiveError),
    /// The list could not be read again, or it is no longer the list that
    /// was checked when it was read first.
    List(ChecksumListError),
}

impl From<ArchiveError> for ChecksumCheckError {
    fn from(error: ArchiveError) -> Self {
        Self::Archive(error)
    }
}

impl std::fmt::Display for ChecksumCheckError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Archive(error) => error.fmt(formatter),
            Self::List(error) => error.fmt(formatter),
        }
    }
}

/// The checksum list for the files a Sha256 test of `snapshot` read, in
/// directory order, and the paths left out, each with the reason: more than
/// one file of the archive has the path (whether or not the test read the
/// others), so a line could not say which it means, or the path is one that
/// `parse_checksum_list` refuses (absolute, with an empty, `.` or `..`
/// part, or with a NUL), so the list could not be checked. Files without a
/// digest (damaged, encrypted, not read) are left out too; the test report
/// names them.
pub fn checksum_list(
    snapshot: &ArchiveSnapshot,
    report: &TestReport,
) -> (String, Vec<(String, String)>) {
    let mut count: HashMap<&str, usize> = HashMap::new();
    for entry in &snapshot.entries {
        if entry.kind == EntryKind::File {
            *count.entry(entry.name.display.as_str()).or_default() += 1;
        }
    }
    let mut text = String::new();
    let mut left_out: Vec<(String, String)> = Vec::new();
    for entry in &report.entries {
        let reason = if count
            .get(entry.name.as_str())
            .is_some_and(|&files| files > 1)
        {
            Some("more than one file has this path".to_owned())
        } else {
            check_path(&entry.name).err()
        };
        if let Some(reason) = reason {
            if !left_out.iter().any(|(path, _)| *path == entry.name) {
                left_out.push((entry.name.clone(), reason));
            }
        } else if let Some(digest) = &entry.sha256 {
            text.push_str(&list_line(&entry.name, digest));
        }
    }
    (text, left_out)
}

/// One line, escaped as `sha256sum` escapes it.
pub fn list_line(path: &str, sha256: &str) -> String {
    if path.contains(['\\', '\n', '\r']) {
        let escaped = path
            .replace('\\', "\\\\")
            .replace('\n', "\\n")
            .replace('\r', "\\r");
        format!("\\{sha256}  {escaped}\n")
    } else {
        format!("{sha256}  {path}\n")
    }
}

/// A checksum list in a file or another source that can be read again.
///
/// [`ChecksumList::read`] checks every line as `parse_checksum_list` does,
/// one line at a time, so a list of any length is read without holding
/// it: memory holds the line being read and a 16-byte fingerprint of each
/// path, to refuse a path listed twice. Checking the list against an
/// archive ([`check_checksums`]) reads it twice more, to find the files it
/// names and then to report each line, and fails when the bytes are no
/// longer the ones read first.
pub struct ChecksumList<R> {
    source: R,
    lines: u64,
    digest: [u8; 32],
}

impl<R: Read + Seek> ChecksumList<R> {
    /// Read and check every line of `source` from its start. Each path must
    /// be relative and plain: no empty, `.` or `..` part, no leading slash
    /// or drive, no NUL, and no path listed twice, so a line can only name
    /// one entry and never a place outside the archive. Blank lines are
    /// skipped, and a trailing carriage return is taken as a Windows line
    /// end: an escaped line writes a carriage return in a path as `\r`. A
    /// leading `./`, as `find . -exec sha256sum` writes it, is dropped: it
    /// names the same place. A list without a checksum line is refused, as
    /// `sha256sum --check` refuses it, so an empty file never passes.
    /// Cancellation is checked as the lines are read.
    pub fn read(mut source: R, cancel: &CancellationToken) -> Result<Self, ChecksumCheckError> {
        let list = |error: ChecksumListError| ChecksumCheckError::List(error);
        source.seek(SeekFrom::Start(0)).map_err(|error| {
            list(ChecksumListError::whole(format!(
                "could not read it: {error}"
            )))
        })?;
        let mut seen: HashSet<u128> = HashSet::new();
        let mut lines = 0u64;
        let mut reader = ListReader::new(&mut source);
        while let Some((line, listed)) = reader.next(cancel).map_err(LineError::first)? {
            if !seen.insert(fingerprint(&listed.path)) {
                return Err(list(ChecksumListError {
                    line,
                    reason: format!("“{}” is listed twice", listed.path),
                }));
            }
            lines += 1;
        }
        let digest = reader.digest();
        if lines == 0 {
            return Err(list(ChecksumListError::whole(
                "the list has no checksum lines",
            )));
        }
        Ok(Self {
            source,
            lines,
            digest,
        })
    }

    /// The checksum lines, blank lines not counted.
    pub fn lines(&self) -> u64 {
        self.lines
    }

    /// A reader of the list from its start, for another pass.
    fn again(&mut self) -> Result<ListReader<&mut R>, ChecksumCheckError> {
        self.source
            .seek(SeekFrom::Start(0))
            .map_err(|error| LineError::Read(error).again())?;
        Ok(ListReader::new(&mut self.source))
    }
}

/// A checksum list file, or the private copy of one that cannot be read
/// again, such as a pipe.
#[derive(Debug)]
pub struct ChecksumListFile {
    // Declared before the folder, so the file closes before the folder is
    // removed: Windows refuses to remove an open file.
    file: File,
    _copy: Option<ListedFolder>,
}

impl Read for ChecksumListFile {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.file.read(buffer)
    }
}

impl Seek for ChecksumListFile {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.file.seek(position)
    }
}

impl ChecksumList<ChecksumListFile> {
    /// Read and check the list in `file`, as [`ChecksumList::read`] does.
    /// A list that is not a regular file, such as a pipe from a shell's
    /// process substitution, is copied first to a private file of the
    /// process's session that keeps the volume's free-space reserve, so it
    /// can be read again; the copy goes when the list is dropped.
    pub fn from_file(file: File, cancel: &CancellationToken) -> Result<Self, ChecksumCheckError> {
        let regular = file.metadata().is_ok_and(|metadata| metadata.is_file());
        let source = if regular {
            ChecksumListFile { file, _copy: None }
        } else {
            copy_list(file, cancel)?
        };
        Self::read(source, cancel)
    }
}

/// A private copy of the list `source` gives, read to its end.
fn copy_list(
    mut source: File,
    cancel: &CancellationToken,
) -> Result<ChecksumListFile, ChecksumCheckError> {
    let (folder, file) = super::tar::spill_file("checksum-list")?;
    let mut copy = SpaceChecked::new(file);
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        cancel.check()?;
        let read = match source.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(LineError::Read(error).first()),
        };
        // A shortage of free space keeps its own error.
        copy.write_all(&buffer[..read])
            .map_err(ArchiveError::from)?;
    }
    Ok(ChecksumListFile {
        file: copy.finish()?,
        _copy: Some(folder),
    })
}

/// Read a checksum list held in memory, as [`ChecksumList::read`] reads one
/// from a file, and return its lines.
pub fn parse_checksum_list(text: &str) -> Result<Vec<ListedChecksum>, ChecksumListError> {
    let text = || io::Cursor::new(text.as_bytes());
    if let Err(error) = ChecksumList::read(text(), &CancellationToken::new()) {
        return Err(match error {
            ChecksumCheckError::List(error) => error,
            ChecksumCheckError::Archive(error) => ChecksumListError::whole(error.to_string()),
        });
    }
    let mut reader = ListReader::new(text());
    let mut listed = Vec::new();
    let cancel = CancellationToken::new();
    while let Some((_, line)) = reader.next(&cancel).map_err(|error| match error {
        LineError::Invalid(error) => error,
        other => ChecksumListError::whole(other.first().to_string()),
    })? {
        listed.push(line);
    }
    Ok(listed)
}

/// A 128-bit fingerprint of a path, to find a path listed twice without
/// keeping the paths.
fn fingerprint(path: &str) -> u128 {
    let digest = Sha256::digest(path.as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    u128::from_le_bytes(bytes)
}

/// Why a pass over a list stopped.
enum LineError {
    Read(io::Error),
    Invalid(ChecksumListError),
    Cancelled,
}

impl LineError {
    /// The error of the first pass, which checks the list.
    fn first(self) -> ChecksumCheckError {
        ChecksumCheckError::List(match self {
            Self::Read(error) => ChecksumListError::whole(format!("could not read it: {error}")),
            Self::Invalid(error) => error,
            Self::Cancelled => return ChecksumCheckError::Archive(ArchiveError::Cancelled),
        })
    }

    /// The error of a later pass: the list was valid when it was read
    /// first, so an invalid line means it changed.
    fn again(self) -> ChecksumCheckError {
        ChecksumCheckError::List(match self {
            Self::Read(error) => {
                ChecksumListError::whole(format!("could not read it again: {error}"))
            }
            Self::Invalid(error) => ChecksumListError {
                line: error.line,
                reason: format!("{LIST_CHANGED} ({})", error.reason),
            },
            Self::Cancelled => return ChecksumCheckError::Archive(ArchiveError::Cancelled),
        })
    }
}

const LIST_CHANGED: &str = "the list changed while it was being checked";

/// The lines of a list, one at a time, with a SHA-256 of every byte read.
struct ListReader<R> {
    reader: BufReader<R>,
    line: Vec<u8>,
    number: u64,
    hasher: Sha256,
}

impl<R: Read> ListReader<R> {
    fn new(source: R) -> Self {
        Self {
            reader: BufReader::with_capacity(1 << 16, source),
            line: Vec::new(),
            number: 0,
            hasher: Sha256::new(),
        }
    }

    /// The next checksum line and its 1-based number, past blank lines,
    /// checking `cancel` every [`CANCEL_INTERVAL`] lines read.
    fn next(
        &mut self,
        cancel: &CancellationToken,
    ) -> Result<Option<(u64, ListedChecksum)>, LineError> {
        loop {
            self.line.clear();
            let read = (&mut self.reader)
                .take(MAX_LINE_BYTES + 1)
                .read_until(b'\n', &mut self.line)
                .map_err(LineError::Read)?;
            if read == 0 {
                return Ok(None);
            }
            self.number += 1;
            if self.number.is_multiple_of(CANCEL_INTERVAL) && cancel.check().is_err() {
                return Err(LineError::Cancelled);
            }
            if self.line.len() as u64 > MAX_LINE_BYTES && self.line.last() != Some(&b'\n') {
                return Err(LineError::Invalid(ChecksumListError {
                    line: self.number,
                    reason: format!(
                        "the line is longer than {} MiB, longer than any path in an archive",
                        MAX_LINE_BYTES >> 20
                    ),
                }));
            }
            self.hasher.update(&self.line);
            if self.line.last() == Some(&b'\n') {
                self.line.pop();
            }
            if let Some(listed) = parse_line(&self.line, self.number).map_err(LineError::Invalid)? {
                return Ok(Some((self.number, listed)));
            }
        }
    }

    /// The SHA-256 of the bytes read so far.
    fn digest(self) -> [u8; 32] {
        self.hasher.finalize().into()
    }
}

/// One line without its line feed: a checksum, or `None` for a blank line.
fn parse_line(raw: &[u8], line: u64) -> Result<Option<ListedChecksum>, ChecksumListError> {
    let error = |reason: String| ChecksumListError { line, reason };
    let raw = std::str::from_utf8(raw).map_err(|_| error("the line is not UTF-8 text".into()))?;
    let raw = raw.strip_suffix('\r').unwrap_or(raw);
    let (escaped, body) = match raw.strip_prefix('\\') {
        Some(body) => (true, body),
        None => (false, raw),
    };
    if body.trim().is_empty() {
        return Ok(None);
    }
    let (digest, rest) = body
        .split_at_checked(64)
        .ok_or_else(|| error("a line must start with a 64-digit SHA-256".into()))?;
    if !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(error("a line must start with a 64-digit SHA-256".into()));
    }
    let path = rest
        .strip_prefix("  ")
        .or_else(|| rest.strip_prefix(" *"))
        .ok_or_else(|| error("the digest must be followed by two spaces and a path".into()))?;
    let path = if escaped {
        unescape(path).map_err(error)?
    } else {
        path.to_owned()
    };
    let path = relative_to_here(&path).to_owned();
    check_path(&path).map_err(error)?;
    Ok(Some(ListedChecksum {
        path,
        sha256: digest.to_ascii_lowercase(),
    }))
}

fn unescape(path: &str) -> Result<String, String> {
    let mut text = String::with_capacity(path.len());
    let mut characters = path.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            text.push(character);
            continue;
        }
        match characters.next() {
            Some('\\') => text.push('\\'),
            Some('n') => text.push('\n'),
            Some('r') => text.push('\r'),
            _ => return Err("an escaped path may contain only \\\\, \\n and \\r".into()),
        }
    }
    Ok(text)
}

/// The path without the leading `./` parts that only say "from here".
/// `./` alone stays as it is, and is refused as a path with a `.` part.
fn relative_to_here(mut path: &str) -> &str {
    while let Some(rest) = path.strip_prefix("./") {
        if rest.is_empty() {
            break;
        }
        path = rest;
    }
    path
}

fn check_path(path: &str) -> Result<(), String> {
    let refuse = |why: &str| Err(format!("“{}” {why}", path.escape_debug()));
    if path.contains('\0') {
        return refuse("contains a NUL character");
    }
    let drive = matches!(path.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic());
    if path.starts_with(['/', '\\']) || drive {
        return refuse("is not a relative path");
    }
    if path
        .split(['/', '\\'])
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return refuse("has an empty, . or .. part");
    }
    Ok(())
}

/// What checking one listed path found.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum ChecksumResult {
    Matches,
    Differs {
        actual_sha256: String,
    },
    /// No file of that path is in the archive.
    Missing,
    /// More than one file has that path, so the line names none.
    Ambiguous,
    /// The file is there but was not read to the end.
    NotRead {
        #[serde(flatten)]
        verdict: EntryVerdict,
    },
}

#[derive(Clone, Debug, Serialize)]
pub struct ChecksumCheck {
    pub path: String,
    pub expected_sha256: String,
    #[serde(flatten)]
    pub result: ChecksumResult,
}

/// What a check of a list against an archive found, without the result of
/// each line, which [`ChecksumRun::checks`] reads the list again for.
#[derive(Clone, Debug, Serialize)]
pub struct ChecksumSummary {
    pub outcome: TestOutcome,
    /// The archive is a listing from Scan for Entries, so it is never
    /// verified, however its files match.
    pub recovered: bool,
    pub matches: u64,
    pub differs: u64,
    pub missing: u64,
    pub not_read: u64,
    /// Files in the archive the list does not mention.
    pub not_listed: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
}

/// A whole check in memory, each line's result included: for a list small
/// enough to hold, as in tests. A command reads the results from
/// [`ChecksumRun::checks`] as it writes them.
#[derive(Clone, Debug, Serialize)]
pub struct ChecksumReport {
    pub outcome: TestOutcome,
    pub recovered: bool,
    pub matches: u64,
    pub differs: u64,
    pub missing: u64,
    pub not_read: u64,
    pub not_listed: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
    pub checks: Vec<ChecksumCheck>,
}

/// A list checked against an archive: the files the list names were read,
/// and the summary is known. The result of each line comes from
/// [`ChecksumRun::checks`], which reads the list once more.
pub struct ChecksumRun<'a> {
    /// The archive's files by path. Memory grows with the archive, which
    /// the opened snapshot already holds, never with the list.
    by_path: HashMap<&'a str, Vec<EntryId>>,
    /// The digest the list gives for each file it names alone.
    expected: HashMap<EntryId, [u8; 32]>,
    report: Option<TestReport>,
    summary: ChecksumSummary,
}

/// Find the files `list` names in `snapshot`, read each of them once, and
/// sum up what the check found. Only the files the list names are read.
/// The list is read again here, and must still be the bytes
/// [`ChecksumList::read`] checked; memory holds one line of it at a time.
pub fn check_checksums<'a, R: Read + Seek>(
    snapshot: &'a ArchiveSnapshot,
    list: &mut ChecksumList<R>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(TestProgress),
) -> Result<ChecksumRun<'a>, ChecksumCheckError> {
    let mut by_path: HashMap<&str, Vec<EntryId>> = HashMap::new();
    for entry in &snapshot.entries {
        if entry.kind == EntryKind::File {
            by_path
                .entry(entry.name.display.as_str())
                .or_default()
                .push(entry.id);
        }
    }
    let mut expected: HashMap<EntryId, [u8; 32]> = HashMap::new();
    let mut listed_paths: HashSet<&str> = HashSet::new();
    let mut missing = 0u64;
    let digest = list.digest;
    let mut reader = list.again()?;
    while let Some((_, listed)) = reader.next(cancel).map_err(LineError::again)? {
        match by_path.get_key_value(listed.path.as_str()) {
            Some((path, ids)) => {
                listed_paths.insert(path);
                match ids.as_slice() {
                    [id] => {
                        expected.insert(*id, digest_bytes(&listed.sha256));
                    }
                    _ => missing += 1,
                }
            }
            None => missing += 1,
        }
    }
    if reader.digest() != digest {
        return Err(changed(0));
    }
    let selected: BTreeSet<EntryId> = expected.keys().copied().collect();
    let report = if selected.is_empty() {
        // Nothing listed is in the archive: nothing is read, but the
        // archive must still be one that can be hashed.
        snapshot.require(super::ArchiveCapability::Hash)?;
        None
    } else {
        Some(test_archive(
            snapshot,
            &selected,
            IntegrityMode::Sha256,
            limits,
            cancel,
            progress,
        )?)
    };
    let (mut matches, mut differs, mut not_read, mut damaged) = (0u64, 0u64, 0u64, 0u64);
    {
        let tested = tested_entries(report.as_ref());
        for (id, digest) in &expected {
            match tested.get(id) {
                Some(entry) => match entry.sha256.as_deref() {
                    Some(actual) if digest_bytes(actual) == *digest => matches += 1,
                    Some(_) => differs += 1,
                    None => {
                        not_read += 1;
                        if entry.verdict.damaged() {
                            damaged += 1;
                        }
                    }
                },
                None => not_read += 1,
            }
        }
    }
    let not_listed = by_path
        .iter()
        .filter(|(path, _)| !listed_paths.contains(*path))
        .map(|(_, ids)| ids.len() as u64)
        .sum();
    let stopped = report.as_ref().and_then(|report| report.stopped.clone());
    let recovered = snapshot.capabilities().format.id == super::recovery::RECOVERED_FORMAT;
    let outcome = if differs > 0 || damaged > 0 {
        TestOutcome::Damaged
    } else if stopped.is_some() {
        TestOutcome::Incomplete
    } else if missing > 0 || not_read > 0 || recovered {
        // As in a test, no directory confirms a recovered listing.
        TestOutcome::Unverified
    } else {
        TestOutcome::Verified
    };
    Ok(ChecksumRun {
        by_path,
        expected,
        report,
        summary: ChecksumSummary {
            outcome,
            recovered,
            matches,
            differs,
            missing,
            not_read,
            not_listed,
            stopped,
        },
    })
}

fn tested_entries(report: Option<&TestReport>) -> HashMap<EntryId, &super::TestedEntry> {
    report
        .iter()
        .flat_map(|report| report.entries.iter())
        .map(|entry| (entry.entry_id, entry))
        .collect()
}

/// The bytes of a digest that [`parse_line`] checked: 64 hexadecimal
/// digits.
fn digest_bytes(hex: &str) -> [u8; 32] {
    let mut bytes = [0u8; 32];
    let (pairs, _) = hex.as_bytes().as_chunks::<2>();
    for (byte, [high, low]) in bytes.iter_mut().zip(pairs) {
        let digit = |value: u8| (value as char).to_digit(16).unwrap_or(0) as u8;
        *byte = digit(*high) << 4 | digit(*low);
    }
    bytes
}

fn changed(line: u64) -> ChecksumCheckError {
    ChecksumCheckError::List(ChecksumListError {
        line,
        reason: LIST_CHANGED.into(),
    })
}

impl<'a> ChecksumRun<'a> {
    pub fn summary(&self) -> &ChecksumSummary {
        &self.summary
    }

    /// The result of each line of `list`, in its order, read from the list
    /// once more. A line that names another file or digest than before, or
    /// a list whose bytes differ at its end, ends the results with an
    /// error: the list changed while it was being checked.
    pub fn checks<'r, R: Read + Seek>(
        &'r self,
        list: &'r mut ChecksumList<R>,
        cancel: &'r CancellationToken,
    ) -> Result<ChecksumChecks<'r, 'a, R>, ChecksumCheckError> {
        let digest = list.digest;
        let reader = list.again()?;
        Ok(ChecksumChecks {
            run: self,
            tested: tested_entries(self.report.as_ref()),
            reader: Some(reader),
            digest,
            cancel,
        })
    }
}

/// The result of each line of a list, read as it is needed.
pub struct ChecksumChecks<'r, 'a, R> {
    run: &'r ChecksumRun<'a>,
    tested: HashMap<EntryId, &'r super::TestedEntry>,
    /// `None` once the results ended.
    reader: Option<ListReader<&'r mut R>>,
    digest: [u8; 32],
    cancel: &'r CancellationToken,
}

impl<R: Read> ChecksumChecks<'_, '_, R> {
    fn next_check(&mut self) -> Result<Option<ChecksumCheck>, ChecksumCheckError> {
        let Some(reader) = self.reader.as_mut() else {
            return Ok(None);
        };
        let Some((line, listed)) = reader.next(self.cancel).map_err(LineError::again)? else {
            let reader = self.reader.take().expect("the reader is there");
            return match reader.digest() == self.digest {
                true => Ok(None),
                false => Err(changed(0)),
            };
        };
        let result = match self
            .run
            .by_path
            .get(listed.path.as_str())
            .map(Vec::as_slice)
        {
            None | Some([]) => ChecksumResult::Missing,
            Some([id]) => {
                if self.run.expected.get(id) != Some(&digest_bytes(&listed.sha256)) {
                    return Err(changed(line));
                }
                match self.tested.get(id) {
                    Some(entry) => match &entry.sha256 {
                        Some(actual) if *actual == listed.sha256 => ChecksumResult::Matches,
                        Some(actual) => ChecksumResult::Differs {
                            actual_sha256: actual.clone(),
                        },
                        None => ChecksumResult::NotRead {
                            verdict: entry.verdict.clone(),
                        },
                    },
                    None => ChecksumResult::NotRead {
                        verdict: EntryVerdict::NotTested,
                    },
                }
            }
            Some(_) => ChecksumResult::Ambiguous,
        };
        Ok(Some(ChecksumCheck {
            path: listed.path,
            expected_sha256: listed.sha256,
            result,
        }))
    }
}

impl<R: Read> Iterator for ChecksumChecks<'_, '_, R> {
    type Item = Result<ChecksumCheck, ChecksumCheckError>;

    fn next(&mut self) -> Option<Self::Item> {
        match self.next_check() {
            Ok(check) => check.map(Ok),
            Err(error) => {
                self.reader = None;
                Some(Err(error))
            }
        }
    }
}

/// Check `listed` against the archive and keep every line's result in
/// memory: [`check_checksums`] for a list held in memory, as in tests.
pub fn verify_checksums(
    snapshot: &ArchiveSnapshot,
    listed: &[ListedChecksum],
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(TestProgress),
) -> Result<ChecksumReport, ChecksumCheckError> {
    let text: String = listed
        .iter()
        .map(|line| list_line(&line.path, &line.sha256))
        .collect();
    let mut list = ChecksumList::read(io::Cursor::new(text.into_bytes()), cancel)?;
    let run = check_checksums(snapshot, &mut list, limits, cancel, progress)?;
    let checks = run
        .checks(&mut list, cancel)?
        .collect::<Result<Vec<_>, _>>()?;
    let summary = run.summary().clone();
    Ok(ChecksumReport {
        outcome: summary.outcome,
        recovered: summary.recovered,
        matches: summary.matches,
        differs: summary.differs,
        missing: summary.missing,
        not_read: summary.not_read,
        not_listed: summary.not_listed,
        stopped: summary.stopped,
        checks,
    })
}
