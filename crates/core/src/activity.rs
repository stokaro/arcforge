//! The log of archive operations the desktop ran (#147).
//!
//! The log is a file of JSON lines, one entry on each, so adding an entry is
//! one append. Several ArcForge windows may write it, so every change takes
//! the lock of a file beside it. A reader takes what it can: a line that is
//! not an entry sets the whole file aside under another name, and the
//! entries that do read are kept. Clearing the log removes those files too.
//!
//! The log holds no secret. An entry has no field for a password, and the
//! caller leaves out the names of an archive that encrypts them.

use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

use crate::settings::{decode_native_path, encode_native_path};

/// The log's name in the folder of the settings file.
pub const FILE_NAME: &str = "activity.jsonl";
/// Highest activity version this ArcForge understands.
const VERSION: u64 = 2;
/// Most bytes of the log file. The oldest entries go first.
const MAX_LOG_BYTES: usize = 16 * 1024 * 1024;
/// Most bytes that are read: one entry more, which `append` may have left.
const MAX_READ_BYTES: usize = MAX_LOG_BYTES + 1024 * 1024;
/// Most damaged logs that are kept.
const MAX_SET_ASIDE: u32 = 3;
/// Most bytes of one entry's report, and of each of its warnings.
const MAX_REPORT_BYTES: usize = 64 * 1024;
const MAX_WARNING_BYTES: usize = 2 * 1024;
const MAX_WARNINGS: usize = 100;

/// What an operation did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivityKind {
    Extract,
    Create,
    Convert,
    Save,
    Test,
    ExportListing,
    /// Messages of an Outlook file, written as mail files (#1043).
    ExportMessages,
    Repair,
    RebuildVolumes,
    /// What ran after one of the others, because the user asked for it.
    PostActions,
}

impl ActivityKind {
    const ALL: [Self; 10] = [
        Self::Extract,
        Self::Create,
        Self::Convert,
        Self::Save,
        Self::Test,
        Self::ExportListing,
        Self::ExportMessages,
        Self::Repair,
        Self::RebuildVolumes,
        Self::PostActions,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Extract => "extract",
            Self::Create => "create",
            Self::Convert => "convert",
            Self::Save => "save",
            Self::Test => "test",
            Self::ExportListing => "export_listing",
            Self::ExportMessages => "export_messages",
            Self::Repair => "repair",
            Self::RebuildVolumes => "rebuild_volumes",
            Self::PostActions => "post_actions",
        }
    }

    /// The operation as a list names it, in the case of the platform's menus:
    /// Windows writes commands in sentence case.
    pub fn label(self) -> &'static str {
        match self {
            Self::Extract => "Extract",
            Self::Create if cfg!(windows) => "New archive",
            Self::Create => "New Archive",
            Self::Convert if cfg!(windows) => "Convert archive",
            Self::Convert => "Convert Archive",
            Self::Save => "Save",
            Self::Test => "Test",
            Self::ExportListing if cfg!(windows) => "Export listing",
            Self::ExportListing => "Export Listing",
            Self::ExportMessages => "Export as EML",
            Self::Repair => "Repair",
            Self::RebuildVolumes if cfg!(windows) => "Rebuild volumes",
            Self::RebuildVolumes => "Rebuild Volumes",
            Self::PostActions => "Afterward",
        }
    }
}

/// How an operation ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivityOutcome {
    Completed,
    /// It ran to the end and says what it could not do or found wrong.
    Warnings,
    Canceled,
    Failed,
}

impl ActivityOutcome {
    const ALL: [Self; 4] = [
        Self::Completed,
        Self::Warnings,
        Self::Canceled,
        Self::Failed,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Warnings => "warnings",
            Self::Canceled => "canceled",
            Self::Failed => "failed",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Completed => "Completed",
            Self::Warnings => "Completed with warnings",
            Self::Canceled => "Canceled",
            Self::Failed => "Failed",
        }
    }
}

/// One finished operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActivityEntry {
    pub kind: ActivityKind,
    pub outcome: ActivityOutcome,
    /// The archive that was read or changed.
    pub source: Option<PathBuf>,
    /// What was written: a folder, an archive or a listing.
    pub destination: Option<PathBuf>,
    /// Physical names of a bounded extraction selection, for Finder only.
    #[cfg(target_os = "macos")]
    pub retained: Option<crate::archive::RetainedOutputs>,
    /// Milliseconds since 1970, in UTC.
    pub started: u64,
    pub finished: u64,
    /// One sentence, as the status bar had it.
    pub summary: String,
    pub warnings: Vec<String>,
    /// The full report, as its dialog had it.
    pub report: String,
}

impl ActivityEntry {
    /// The entry as text for a bug report. `when` is the start in words the
    /// caller chose, because the time zone is the caller's, and `show`
    /// writes a path.
    pub fn text(&self, when: &str, show: impl Fn(&Path) -> String) -> String {
        let mut text = format!("{} · {}\n", self.kind.label(), self.outcome.label());
        let mut line = |name: &str, value: &str| {
            text.push_str(name);
            text.push_str(": ");
            text.push_str(value);
            text.push('\n');
        };
        line("Started", when);
        line("Duration", &self.duration());
        for (name, path) in [("Source", &self.source), ("Destination", &self.destination)] {
            if let Some(path) = path {
                line(name, &show(path));
            }
        }
        line("Result", &self.summary);
        for warning in &self.warnings {
            line("Warning", warning);
        }
        if !self.report.is_empty() {
            text.push('\n');
            text.push_str(self.report.trim_end());
            text.push('\n');
        }
        text
    }

    /// How long the operation ran, as "0.4 s" or "3 min 20 s".
    pub fn duration(&self) -> String {
        let milliseconds = self.finished.saturating_sub(self.started);
        let seconds = milliseconds / 1000;
        if seconds < 10 {
            format!("{}.{} s", seconds, milliseconds % 1000 / 100)
        } else if seconds < 60 {
            format!("{seconds} s")
        } else if seconds < 3600 {
            format!("{} min {} s", seconds / 60, seconds % 60)
        } else {
            format!("{} h {} min", seconds / 3600, seconds % 3600 / 60)
        }
    }

    /// Cut what is too long, so that one entry cannot fill the log.
    pub fn bounded(mut self) -> Self {
        cut(&mut self.summary, MAX_WARNING_BYTES);
        if self.warnings.len() > MAX_WARNINGS {
            let more = self.warnings.len() - MAX_WARNINGS;
            self.warnings.truncate(MAX_WARNINGS);
            self.warnings
                .push(format!("{more} more warnings are not in the log."));
        }
        for warning in &mut self.warnings {
            cut(warning, MAX_WARNING_BYTES);
        }
        cut(&mut self.report, MAX_REPORT_BYTES);
        self
    }

    fn to_line(&self) -> String {
        let mut values = Map::new();
        // Older readers keep an unknown kind only if it announces a newer
        // version. Existing kinds retain their original version.
        let version = if self.kind == ActivityKind::Convert {
            2_u64
        } else {
            1
        };
        values.insert("version".into(), version.into());
        values.insert("kind".into(), self.kind.key().into());
        values.insert("outcome".into(), self.outcome.key().into());
        for (key, path) in [("source", &self.source), ("destination", &self.destination)] {
            if let Some(path) = path {
                values.insert(key.into(), encode_native_path(path));
            }
        }
        values.insert("started".into(), self.started.into());
        values.insert("finished".into(), self.finished.into());
        values.insert("summary".into(), self.summary.as_str().into());
        #[cfg(target_os = "macos")]
        if self.kind == ActivityKind::Extract
            && let Some(outputs) = self.retained.as_ref().and_then(|set| set.saved())
        {
            values.insert("extracted".into(), outputs);
        }
        if !self.warnings.is_empty() {
            values.insert("warnings".into(), self.warnings.clone().into());
        }
        if !self.report.is_empty() {
            values.insert("report".into(), self.report.as_str().into());
        }
        let mut line = Value::Object(values).to_string();
        line.push('\n');
        line
    }

    fn from_line(values: &Map<String, Value>) -> Option<Self> {
        let text = |key: &str| values.get(key).and_then(Value::as_str);
        Some(Self {
            kind: {
                let key = text("kind")?;
                *ActivityKind::ALL.iter().find(|kind| kind.key() == key)?
            },
            outcome: {
                let key = text("outcome")?;
                *ActivityOutcome::ALL
                    .iter()
                    .find(|outcome| outcome.key() == key)?
            },
            source: values.get("source").and_then(decode_native_path),
            destination: values.get("destination").and_then(decode_native_path),
            #[cfg(target_os = "macos")]
            retained: values
                .get("extracted")
                .and_then(crate::archive::RetainedOutputs::from_log),
            started: values.get("started")?.as_u64()?,
            finished: values.get("finished")?.as_u64()?,
            summary: text("summary")?.to_owned(),
            warnings: values
                .get("warnings")
                .and_then(Value::as_array)
                .map(|warnings| {
                    warnings
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            report: text("report").unwrap_or_default().to_owned(),
        })
    }
}

/// How many finished operations the log keeps. The choices Settings offers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ActivityRetention {
    /// The log lives in memory until ArcForge quits, and the file is removed.
    Session,
    Last100,
    #[default]
    Last1000,
}

impl ActivityRetention {
    pub const ALL: [Self; 3] = [Self::Session, Self::Last100, Self::Last1000];

    pub fn entries(self) -> usize {
        match self {
            Self::Session => 0,
            Self::Last100 => 100,
            Self::Last1000 => 1000,
        }
    }
}

/// What the log file held.
#[derive(Debug, Default)]
pub struct LoadedActivity {
    /// The entries this version reads, the oldest first.
    pub entries: Vec<ActivityEntry>,
    /// Where a damaged log went. The readable entries stay in the log.
    /// `None` also when there was no room to write them again: the damaged
    /// log is then where it was.
    pub set_aside: Option<PathBuf>,
}

/// Now, as [`ActivityEntry::started`] counts.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}

/// Read the log at `path`. A missing file is an empty log.
pub fn load(path: &Path) -> io::Result<LoadedActivity> {
    if !path.try_exists()? {
        return Ok(LoadedActivity::default());
    }
    let _lock = Lock::take(path)?;
    let log = LogFile::read(path)?;
    let set_aside = if log.damaged {
        log.replace_damaged(path).ok()
    } else {
        None
    };
    Ok(LoadedActivity {
        entries: log
            .lines
            .into_iter()
            .filter_map(|(_, entry)| entry)
            .collect(),
        set_aside,
    })
}

/// Add `entry` to the log at `path` and keep the last `retention` entries.
pub fn append(path: &Path, entry: ActivityEntry, retention: ActivityRetention) -> io::Result<()> {
    append_all(path, [entry], retention)
}

/// Add `entries`, the oldest first, as [`append`] does with one.
pub fn append_all(
    path: &Path,
    entries: impl IntoIterator<Item = ActivityEntry>,
    retention: ActivityRetention,
) -> io::Result<()> {
    let lines: String = entries
        .into_iter()
        .map(|entry| entry.bounded().to_line())
        .collect();
    if retention == ActivityRetention::Session || lines.is_empty() {
        return Ok(());
    }
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::other("the log path has no folder"))?;
    fs::create_dir_all(folder)?;
    let _lock = Lock::take(path)?;
    let mut file =
        private_file(fs::OpenOptions::new().append(true).create(true).read(true)).open(path)?;
    // A crash may have left the last line without its end.
    let length = file.metadata()?.len();
    if length > 0 {
        let mut last = [0];
        file.seek(SeekFrom::End(-1))?;
        file.read_exact(&mut last)?;
        if last != *b"\n" {
            file.write_all(b"\n")?;
        }
    }
    file.write_all(lines.as_bytes())?;
    drop(file);
    trim_locked(path, retention)
}

/// Keep the last `retention` entries of the log at `path`.
pub fn trim(path: &Path, retention: ActivityRetention) -> io::Result<()> {
    if retention == ActivityRetention::Session {
        return clear(path);
    }
    if !path.try_exists()? {
        return Ok(());
    }
    let _lock = Lock::take(path)?;
    trim_locked(path, retention)
}

/// Whether even a log with no readable entries has files to clear. Check
/// this on the log writer thread. A permission error must allow a retry.
#[cfg(target_os = "macos")]
pub fn has_saved_history(path: &Path) -> bool {
    history_files(path).next().is_some()
}

fn history_files(path: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    std::iter::once(path.to_owned())
        .chain((1..=MAX_SET_ASIDE).map(|number| set_aside_name(path, number)))
        .filter(|file| file.try_exists().unwrap_or(true))
}

/// Remove the log at `path` and the damaged logs that were set aside, which
/// hold older entries. Archives and outputs are not touched.
pub fn clear(path: &Path) -> io::Result<()> {
    clear_with(path, Lock::take)
}

fn clear_with(path: &Path, lock: impl FnOnce(&Path) -> io::Result<Lock>) -> io::Result<()> {
    // A Mac window can be setting a damaged log aside while this one
    // waits. A preliminary check can skip creating a lock file, but only
    // the names found after acquiring the lock identify what to delete.
    let files: Vec<_> = history_files(path).collect();
    if files.is_empty() {
        return Ok(());
    }
    let _lock = lock(path)?;
    #[cfg(target_os = "macos")]
    let files: Vec<_> = history_files(path).collect();
    files
        .iter()
        .map(|file| remove(file))
        .fold(Ok(()), io::Result::and)
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn trim_locked(path: &Path, retention: ActivityRetention) -> io::Result<()> {
    let mut log = LogFile::read(path)?;
    let mut bytes: usize = log.lines.iter().map(|(line, _)| line.len() + 1).sum();
    let mut drop = log.lines.len().saturating_sub(retention.entries());
    bytes -= log.lines[..drop]
        .iter()
        .map(|(line, _)| line.len() + 1)
        .sum::<usize>();
    while bytes > MAX_LOG_BYTES && drop < log.lines.len() {
        bytes -= log.lines[drop].0.len() + 1;
        drop += 1;
    }
    // A damaged log waits for the next start, which sets it aside.
    if (drop == 0 && !log.cut) || log.damaged {
        return Ok(());
    }
    log.lines.drain(..drop);
    log.write(path)
}

/// The lines of the log. A line from a newer version has no entry here and
/// stays in the file as it is.
#[derive(Default)]
struct LogFile {
    lines: Vec<(String, Option<ActivityEntry>)>,
    damaged: bool,
    /// The file is larger than a log gets, and only its end was read.
    cut: bool,
}

impl LogFile {
    fn read(path: &Path) -> io::Result<Self> {
        let mut file = fs::File::open(path)?;
        let extra = file.metadata()?.len().saturating_sub(MAX_READ_BYTES as u64);
        file.seek(SeekFrom::Start(extra))?;
        let mut bytes = Vec::new();
        file.take(MAX_READ_BYTES as u64).read_to_end(&mut bytes)?;
        let mut log = Self {
            cut: extra != 0,
            ..Self::default()
        };
        // The newest entries are at the end, and the first line of a part
        // of the file is usually half of one.
        let start = if log.cut {
            let end = bytes.iter().position(|&byte| byte == b'\n');
            end.unwrap_or(bytes.len())
        } else {
            0
        };
        for line in bytes[start..].split(|&byte| byte == b'\n') {
            if line.is_empty() {
                continue;
            }
            let values = match serde_json::from_slice(line) {
                Ok(Value::Object(values)) => values,
                _ => {
                    log.damaged = true;
                    continue;
                }
            };
            let newer = values.get("version").and_then(Value::as_u64) > Some(VERSION);
            let entry = ActivityEntry::from_line(&values);
            if entry.is_none() && !newer {
                log.damaged = true;
                continue;
            }
            // JSON is UTF-8, so the line is too.
            if let Ok(line) = std::str::from_utf8(line) {
                log.lines.push((line.to_owned(), entry));
            }
        }
        Ok(log)
    }

    /// Replace the log in one rename, so a reader never sees half of it.
    fn write(&self, path: &Path) -> io::Result<()> {
        self.staged(path, |staged| fs::rename(staged, path))
    }

    /// Give the damaged log at `path` another name and put the entries that
    /// read in its place. Only the last few damaged logs stay, so a disk
    /// that keeps damaging the log does not fill. Nothing is renamed before
    /// the new log is written.
    fn replace_damaged(&self, path: &Path) -> io::Result<PathBuf> {
        let aside = (1..=MAX_SET_ASIDE)
            .map(|number| set_aside_name(path, number))
            .find(|candidate| !candidate.exists())
            .unwrap_or_else(|| set_aside_name(path, MAX_SET_ASIDE));
        self.staged(path, |staged| {
            fs::rename(path, &aside)?;
            fs::rename(staged, path)
        })?;
        Ok(aside)
    }

    /// Write the lines to a file beside `path` and `place` it.
    fn staged(&self, path: &Path, place: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
        let staged = path.with_extension(format!("{}.tmp", std::process::id()));
        let result = (|| {
            let mut file = private_file(
                fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true),
            )
            .open(&staged)?;
            for (line, _) in &self.lines {
                file.write_all(line.as_bytes())?;
                file.write_all(b"\n")?;
            }
            // Without this a power loss can leave the new name on an empty
            // file.
            file.sync_all()?;
            drop(file);
            place(&staged)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&staged);
        }
        result
    }
}

fn set_aside_name(path: &Path, number: u32) -> PathBuf {
    path.with_extension(format!("damaged-{number}.jsonl"))
}

/// Only the user reads the log: it names the files of archives.
fn private_file(options: &mut fs::OpenOptions) -> &mut fs::OpenOptions {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600)
    }
    #[cfg(not(unix))]
    options
}

/// The lock of the log or of the settings, held while it lives. It is a
/// file beside `path`. A file system without locks leaves it unlocked:
/// losing an entry is better than losing the log.
pub(crate) struct Lock(Option<fs::File>);

impl Lock {
    pub(crate) fn take(path: &Path) -> io::Result<Self> {
        let file = private_file(
            fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false),
        )
        .open(path.with_extension("lock"))?;
        Ok(Self(file.lock().is_ok().then_some(file)))
    }

    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn held(&self) -> bool {
        self.0.is_some()
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if let Some(file) = &self.0 {
            let _ = file.unlock();
        }
    }
}

/// Cut `text` to at most `limit` bytes at a character and say so.
fn cut(text: &mut String, limit: usize) {
    if text.len() <= limit {
        return;
    }
    text.truncate(text.floor_char_boundary(limit));
    text.push_str("…\n[cut]");
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let mut random = [0; 8];
            getrandom::fill(&mut random).unwrap();
            let path = std::env::temp_dir()
                .join(format!("arcforge-activity-{}", u64::from_ne_bytes(random)));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn log(&self) -> PathBuf {
            self.0.join("activity.jsonl")
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn entry(number: u64) -> ActivityEntry {
        ActivityEntry {
            kind: ActivityKind::Extract,
            outcome: ActivityOutcome::Completed,
            source: Some(PathBuf::from("/archives/Trip Photos.zip")),
            destination: Some(PathBuf::from("/out")),
            #[cfg(target_os = "macos")]
            retained: None,
            started: number,
            finished: number + 1500,
            summary: format!("Extracted {number} files"),
            warnings: Vec::new(),
            report: String::new(),
        }
    }

    fn summaries(path: &Path) -> Vec<String> {
        load(path)
            .unwrap()
            .entries
            .into_iter()
            .map(|entry| entry.summary)
            .collect()
    }

    #[test]
    fn entries_survive_a_restart_with_every_field() {
        let folder = Folder::new();
        let mut first = entry(1);
        first.outcome = ActivityOutcome::Warnings;
        first.warnings = vec!["The folder cannot store the download mark.".into()];
        first.report = "12 files\nline two".into();
        append(&folder.log(), first.clone(), ActivityRetention::Last100).unwrap();
        append(&folder.log(), entry(2), ActivityRetention::Last100).unwrap();
        let loaded = load(&folder.log()).unwrap();
        assert_eq!(loaded.entries, [first, entry(2)]);
        assert_eq!(loaded.set_aside, None);
    }

    #[cfg(unix)]
    #[test]
    fn a_path_that_is_not_text_survives_and_only_the_user_reads_the_log() {
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::PermissionsExt;

        let folder = Folder::new();
        let mut odd = entry(1);
        odd.source = Some(PathBuf::from(std::ffi::OsStr::from_bytes(b"/a/\xff.zip")));
        append(&folder.log(), odd.clone(), ActivityRetention::Last100).unwrap();
        assert_eq!(load(&folder.log()).unwrap().entries, [odd]);
        let mode = fs::metadata(folder.log()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn the_log_keeps_the_newest_entries_up_to_the_limit() {
        let folder = Folder::new();
        for number in 0..105 {
            append(&folder.log(), entry(number), ActivityRetention::Last100).unwrap();
        }
        let kept = summaries(&folder.log());
        assert_eq!(kept.len(), 100);
        assert_eq!(kept[0], "Extracted 5 files");
        assert_eq!(kept[99], "Extracted 104 files");
        trim(&folder.log(), ActivityRetention::Session).unwrap();
        assert!(!folder.log().exists(), "no log is kept between sessions");
        append(&folder.log(), entry(1), ActivityRetention::Session).unwrap();
        assert!(!folder.log().exists());
    }

    #[test]
    fn a_damaged_log_is_set_aside_and_its_good_entries_stay() {
        let folder = Folder::new();
        append(&folder.log(), entry(1), ActivityRetention::Last100).unwrap();
        let mut bytes = fs::read(folder.log()).unwrap();
        bytes.extend_from_slice(b"{\"version\":1,\"kind\":\"ext");
        fs::write(folder.log(), &bytes).unwrap();
        // The next entry does not join the broken line.
        append(&folder.log(), entry(2), ActivityRetention::Last100).unwrap();

        let loaded = load(&folder.log()).unwrap();
        assert_eq!(loaded.entries, [entry(1), entry(2)]);
        let aside = loaded.set_aside.expect("the damaged file is kept");
        assert!(fs::read(aside).unwrap().starts_with(&bytes));
        let again = load(&folder.log()).unwrap();
        assert_eq!(again.entries.len(), 2, "the new log reads");
        assert_eq!(again.set_aside, None);
    }

    #[test]
    fn damaged_logs_do_not_pile_up() {
        let folder = Folder::new();
        for _ in 0..6 {
            fs::write(folder.log(), b"not a log").unwrap();
            assert!(load(&folder.log()).unwrap().set_aside.is_some());
        }
        assert_eq!(
            folder.names(),
            [
                "activity.damaged-1.jsonl",
                "activity.damaged-2.jsonl",
                "activity.damaged-3.jsonl",
                "activity.jsonl",
                "activity.lock"
            ]
        );
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn clearing_sees_a_log_another_window_set_aside_while_we_waited_for_the_lock() {
        let folder = Folder::new();
        fs::write(folder.log(), b"broken report").unwrap();
        clear_with(&folder.log(), |path| {
            assert!(load(path)?.set_aside.is_some());
            Lock::take(path)
        })
        .unwrap();
        assert_eq!(folder.names(), ["activity.lock"]);
    }

    #[test]
    fn clearing_the_log_and_keeping_none_remove_the_damaged_logs_too() {
        let removals: [fn(&Path) -> io::Result<()>; 2] =
            [clear, |path| trim(path, ActivityRetention::Session)];
        for remove_all in removals {
            for log_is_there in [true, false] {
                let folder = Folder::new();
                fs::write(folder.log(), b"{\"source\":\"/secret.zip\"").unwrap();
                assert!(load(&folder.log()).unwrap().set_aside.is_some());
                if !log_is_there {
                    fs::remove_file(folder.log()).unwrap();
                }
                remove_all(&folder.log()).unwrap();
                assert_eq!(folder.names(), ["activity.lock"]);
            }
        }
    }

    /// A folder takes the place of the staged file, as a full disk would.
    #[test]
    fn a_damaged_log_stays_when_the_good_entries_cannot_be_written() {
        let folder = Folder::new();
        append(&folder.log(), entry(1), ActivityRetention::Last100).unwrap();
        let mut bytes = fs::read(folder.log()).unwrap();
        bytes.extend_from_slice(b"half a line");
        fs::write(folder.log(), &bytes).unwrap();
        let staged = format!("activity.{}.tmp", std::process::id());
        fs::create_dir(folder.0.join(staged)).unwrap();

        let loaded = load(&folder.log()).unwrap();
        assert_eq!(loaded.entries, [entry(1)]);
        assert_eq!(loaded.set_aside, None);
        assert_eq!(fs::read(folder.log()).unwrap(), bytes);
    }

    #[test]
    fn the_newest_entries_of_a_log_that_is_too_large_stay() {
        let folder = Folder::new();
        let mut large = entry(0);
        large.report = "r".repeat(MAX_REPORT_BYTES);
        let line = large.to_line();
        let mut bytes = line.repeat(MAX_READ_BYTES / line.len() + 2);
        bytes.push_str(&entry(7).to_line());
        fs::write(folder.log(), bytes).unwrap();
        let loaded = load(&folder.log()).unwrap();
        assert_eq!(loaded.set_aside, None, "a long log is not a damaged one");
        assert_eq!(loaded.entries.last(), Some(&entry(7)));
        append(&folder.log(), entry(8), ActivityRetention::Last1000).unwrap();
        assert!(fs::metadata(folder.log()).unwrap().len() <= MAX_LOG_BYTES as u64);
        assert_eq!(
            summaries(&folder.log()).last().unwrap(),
            "Extracted 8 files"
        );
    }

    #[test]
    fn many_entries_go_into_the_log_at_once() {
        let folder = Folder::new();
        append(&folder.log(), entry(0), ActivityRetention::Last100).unwrap();
        append_all(
            &folder.log(),
            (1..105).map(entry),
            ActivityRetention::Last100,
        )
        .unwrap();
        let kept = summaries(&folder.log());
        assert_eq!(kept.len(), 100);
        assert_eq!(kept[99], "Extracted 104 files");
    }

    #[test]
    fn an_entry_of_a_newer_version_stays_in_the_file() {
        let folder = Folder::new();
        fs::write(folder.log(), "{\"version\":3,\"kind\":\"teleport\"}\n").unwrap();
        append(&folder.log(), entry(1), ActivityRetention::Last100).unwrap();
        let loaded = load(&folder.log()).unwrap();
        assert_eq!(loaded.entries, [entry(1)]);
        assert_eq!(loaded.set_aside, None);
        assert!(
            fs::read_to_string(folder.log())
                .unwrap()
                .contains("teleport")
        );
    }

    #[test]
    fn conversion_entries_use_a_version_an_older_reader_can_preserve() {
        let folder = Folder::new();
        let mut conversion = entry(1);
        conversion.kind = ActivityKind::Convert;
        append(
            &folder.log(),
            conversion.clone(),
            ActivityRetention::Last100,
        )
        .unwrap();
        let line = fs::read_to_string(folder.log()).unwrap();
        let json: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(json["version"], 2);
        assert_eq!(load(&folder.log()).unwrap().entries, [conversion]);
    }

    #[test]
    fn one_entry_cannot_fill_the_log() {
        let folder = Folder::new();
        let mut large = entry(1);
        large.report = "é".repeat(MAX_REPORT_BYTES);
        large.warnings = vec!["w".repeat(MAX_WARNING_BYTES + 1); MAX_WARNINGS + 7];
        append(&folder.log(), large, ActivityRetention::Last100).unwrap();
        let loaded = load(&folder.log()).unwrap().entries.remove(0);
        assert!(loaded.report.len() < MAX_REPORT_BYTES + 16);
        assert!(loaded.report.ends_with("[cut]"));
        assert_eq!(loaded.warnings.len(), MAX_WARNINGS + 1);
        assert!(loaded.warnings[MAX_WARNINGS].starts_with("7 more"));
    }

    #[test]
    fn clearing_removes_the_log_alone() {
        let folder = Folder::new();
        let other = folder.0.join("settings.json");
        fs::write(&other, "{}").unwrap();
        append(&folder.log(), entry(1), ActivityRetention::Last100).unwrap();
        clear(&folder.log()).unwrap();
        clear(&folder.log()).unwrap();
        assert!(load(&folder.log()).unwrap().entries.is_empty());
        assert!(other.exists());
    }

    #[test]
    fn an_entry_reads_as_text() {
        let mut entry = entry(0);
        entry.outcome = ActivityOutcome::Warnings;
        entry.warnings = vec!["One name was changed.".into()];
        entry.report = "Details\n".into();
        assert_eq!(
            entry.text("2026-12-11 08:00:00", |path| path.display().to_string()),
            "Extract · Completed with warnings\n\
             Started: 2026-12-11 08:00:00\n\
             Duration: 1.5 s\n\
             Source: /archives/Trip Photos.zip\n\
             Destination: /out\n\
             Result: Extracted 0 files\n\
             Warning: One name was changed.\n\
             \n\
             Details\n"
        );
        for (milliseconds, text) in [
            (0, "0.0 s"),
            (59_999, "59 s"),
            (200_000, "3 min 20 s"),
            (7_260_000, "2 h 1 min"),
        ] {
            entry.finished = milliseconds;
            assert_eq!(entry.duration(), text);
        }
    }

    #[test]
    fn windows_that_write_at_once_lose_no_entry() {
        let folder = Folder::new();
        let path = folder.log();
        std::thread::scope(|scope| {
            for thread in 0..4 {
                let path = &path;
                scope.spawn(move || {
                    for number in 0..20 {
                        append(
                            path,
                            entry(thread * 100 + number),
                            ActivityRetention::Last1000,
                        )
                        .unwrap();
                    }
                });
            }
        });
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.entries.len(), 80);
        assert_eq!(loaded.set_aside, None);
    }
}
