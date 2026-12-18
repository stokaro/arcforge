//! Which libarchive program ArcForge runs, and the checks it passes before
//! it reads a user's archive.
//!
//! The program is found at fixed places, never through `PATH`, or named by
//! [`PROGRAM_VARIABLE`] with a full path. It must report a libarchive at
//! least as new as [`OLDEST`], and it must turn a small LHA archive that
//! ArcForge makes into the PAX stream ArcForge expects: a build without the
//! LHA reader, without the PAX writer or with other arguments fails here,
//! with a reason a user can act on, and not on the user's archive. The
//! result is kept for the process while the program's file stays the same.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use super::run::{Budget, Input, run};
use super::tar_data::TarData;
use super::{CONVERT_ARGUMENTS, VERIFY_ARGUMENTS, lha};
use crate::BuildVariant;
use crate::archive::{ArchiveError, CancellationToken};

/// Names the program with a full path, in place of the usual places.
pub const PROGRAM_VARIABLE: &str = "ARCFORGE_BSDTAR";

/// The oldest libarchive ArcForge runs: Windows Server 2022 and Windows 10
/// ship 3.5.2 as `tar.exe`, and CI reads the reference archives with it.
pub(crate) const OLDEST: Version = Version(3, 5, 2);

/// How long `--version` and the probe may take each.
const PROBE_TIME: Duration = Duration::from_secs(10);

/// A libarchive version.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct Version(pub u32, pub u32, pub u32);

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// A program that passed the checks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Program {
    pub path: PathBuf,
    /// The first line of its `--version`.
    pub banner: String,
    pub(crate) libarchive: Version,
}

/// The program to run, checked, or why there is none, as a
/// `ProviderUnavailable` error.
pub(crate) fn program() -> Result<Arc<Program>, ArchiveError> {
    let path = chosen_path(
        std::env::var_os(PROGRAM_VARIABLE),
        BuildVariant::CURRENT.is_sandboxed(),
    )
    .map_err(unavailable)?;
    checked(&path).map_err(unavailable)
}

pub(crate) fn unavailable(reason: String) -> ArchiveError {
    ArchiveError::ProviderUnavailable {
        provider: super::PROVIDER.into(),
        reason,
    }
}

/// Why the program is missing, as far as is known without running it: the
/// edition, or an earlier check that failed. For callers that must not
/// wait, such as a list of files being drawn; opening checks for real.
pub(crate) fn known_missing_reason() -> Option<String> {
    match CHECKED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
    {
        Some((_, Err(reason))) => Some(reason.clone()),
        _ => None,
    }
}

/// Why the program is missing here, or `None` when it passed its checks.
pub(crate) fn missing_reason() -> Option<String> {
    match program() {
        Ok(_) => None,
        Err(ArchiveError::ProviderUnavailable { reason, .. }) => Some(reason),
        Err(error) => Some(error.to_string()),
    }
}

/// The path named by the variable, or the first usual place that holds a
/// file, or the first usual place when none does. A sandboxed edition runs
/// only the system's own bsdtar and ignores the variable: App Review
/// accepts what macOS provides, not a program the user put elsewhere.
pub(crate) fn chosen_path(named: Option<OsString>, sandboxed: bool) -> Result<PathBuf, String> {
    if let Some(named) = named.filter(|_| !sandboxed) {
        let path = PathBuf::from(&named);
        if !path.is_absolute() {
            return Err(format!(
                "{PROGRAM_VARIABLE} must name bsdtar with a full path, not {}",
                path.display()
            ));
        }
        return Ok(path);
    }
    let places = usual_places();
    Ok(places
        .iter()
        .find(|place| place.is_file())
        .or_else(|| places.first())
        .cloned()
        .unwrap_or_default())
}

/// Where the system keeps bsdtar.
fn usual_places() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot")
            .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        vec![root.join("System32").join("tar.exe")]
    }
    #[cfg(target_os = "macos")]
    {
        vec![PathBuf::from("/usr/bin/bsdtar")]
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        ["/usr/bin/bsdtar", "/usr/local/bin/bsdtar", "/bin/bsdtar"]
            .into_iter()
            .map(PathBuf::from)
            .collect()
    }
}

/// What to do when the program is not there, for this system.
fn install_hint() -> String {
    let named = format!("set {PROGRAM_VARIABLE} to the full path of a bsdtar");
    if BuildVariant::CURRENT.is_sandboxed() {
        "macOS includes it at /usr/bin/bsdtar; this edition runs no other copy.".into()
    } else if cfg!(windows) {
        format!("Windows 10 1803 and later include it as tar.exe. To use another, {named}.")
    } else if cfg!(target_os = "macos") {
        format!("macOS includes it. To use another, {named}.")
    } else {
        format!(
            "Install it (Debian and Ubuntu: libarchive-tools; Fedora: bsdtar; Arch Linux: libarchive), or {named}."
        )
    }
}

/// The file a check was made for: its path, length and time.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Seen {
    path: PathBuf,
    length: u64,
    modified: Option<SystemTime>,
}

type Checked = (Seen, Result<Arc<Program>, String>);

static CHECKED: Mutex<Option<Checked>> = Mutex::new(None);

fn checked(path: &Path) -> Result<Arc<Program>, String> {
    let Ok(metadata) = std::fs::metadata(path) else {
        return Err(format!(
            "libarchive's bsdtar was not found at {}. {}",
            path.display(),
            install_hint()
        ));
    };
    if !metadata.is_file() {
        return Err(format!("{} is not a file", path.display()));
    }
    let seen = Seen {
        path: path.to_owned(),
        length: metadata.len(),
        modified: metadata.modified().ok(),
    };
    if let Some((known, result)) = CHECKED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        && *known == seen
    {
        return result.clone();
    }
    // The lock is not held while the program runs: a caller that must not
    // wait, such as the list of files being drawn, reads the cache while a
    // first open checks. Two opens at once may both check; the later result
    // stays.
    let result = check(path).map(Arc::new);
    *CHECKED.lock().unwrap_or_else(PoisonError::into_inner) = Some((seen, result.clone()));
    result
}

/// Run the version and format checks on the program at `path`.
pub(crate) fn check(path: &Path) -> Result<Program, String> {
    let cancel = CancellationToken::new();
    let deadline = Instant::now().checked_add(PROBE_TIME);
    let budget = |output| Budget {
        cancel: &cancel,
        deadline,
        time_limit: "helper check time",
        max_input: lha::PROBE_LIMIT,
        input_limit: "helper check input",
        max_output: output,
        output_limit: "helper check output",
    };
    let shown = path.display();
    let mut version = Vec::new();
    let ended = run(
        path,
        &[OsStr::new("--version")],
        Input::Stream(std::io::empty()),
        &mut version,
        &budget(4096),
    )
    .map_err(|error| reason(&error))?;
    if !ended.status.success() {
        return Err(format!(
            "{shown} is not libarchive's bsdtar: --version failed ({}): {}",
            ended.status,
            first_line(&ended.errors)
        ));
    }
    let banner = String::from_utf8_lossy(&version)
        .lines()
        .next()
        .unwrap_or_default()
        .trim()
        .to_owned();
    let libarchive = parse_version(&banner)
        .ok_or_else(|| format!("{shown} is not libarchive's bsdtar: it reports \"{banner}\""))?;
    if libarchive < OLDEST {
        return Err(format!(
            "{shown} uses libarchive {libarchive}, and ArcForge needs {OLDEST} or later. {}",
            install_hint()
        ));
    }
    let probe = lha::probe_archive();
    let mut data = TarData::keeping(Vec::new());
    let ended = run(
        path,
        &CONVERT_ARGUMENTS.map(OsStr::new),
        probe_input(&probe)?,
        &mut data,
        &budget(lha::PROBE_LIMIT),
    )
    .map_err(|error| reason(&error))?;
    let unreadable =
        |why: String| format!("{shown} could not turn a small LHA archive into a PAX TAR: {why}");
    if !ended.status.success() {
        return Err(unreadable(format!(
            "{} ({})",
            first_line(&ended.errors),
            ended.status
        )));
    }
    let (written, listed) = data
        .finish()
        .map_err(|error| unreadable(error.to_string()))?;
    if listed.files
        != [(
            lha::PROBE_NAME.as_bytes().to_vec(),
            lha::PROBE_DATA.to_vec(),
        )]
    {
        return Err(unreadable(format!(
            "it wrote {} bytes with other contents",
            written.len()
        )));
    }
    // The check of every open extracts to standard output, which must
    // carry the bytes unchanged, as on Windows it would not in text mode.
    let mut extracted = Vec::new();
    let ended = run(
        path,
        &VERIFY_ARGUMENTS.map(OsStr::new),
        probe_input(&probe)?,
        &mut extracted,
        &budget(lha::PROBE_LIMIT),
    )
    .map_err(|error| reason(&error))?;
    if !ended.status.success() || extracted != lha::PROBE_DATA {
        return Err(format!(
            "{shown} could not extract a small LHA archive to its output unchanged: {} bytes ({}) {}",
            extracted.len(),
            ended.status,
            first_line(&ended.errors)
        ));
    }
    Ok(Program {
        path: path.to_owned(),
        banner,
        libarchive,
    })
}

/// The probe as the program gets an archive here.
#[cfg(not(windows))]
#[expect(clippy::unnecessary_wraps)]
fn probe_input(probe: &[u8]) -> Result<Input<&[u8]>, String> {
    Ok(Input::Stream(probe))
}

/// The probe as the program gets an archive here: a file, which Windows
/// removes once the last handle, the program's, is closed.
#[cfg(windows)]
fn probe_input(probe: &[u8]) -> Result<Input<&'static [u8]>, String> {
    use std::io::{Seek, Write};
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::atomic::{AtomicU32, Ordering};
    const DELETE_ON_CLOSE: u32 = 0x0400_0000;
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let path = std::env::temp_dir().join(format!(
        "arcforge-lha-check-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let file = || {
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .custom_flags(DELETE_ON_CLOSE)
            .open(&path)?;
        file.write_all(probe)?;
        file.rewind()?;
        Ok(file)
    };
    file().map(Input::File).map_err(|error: std::io::Error| {
        format!(
            "a small LHA archive to check it with could not be written to {}: {error}",
            path.display()
        )
    })
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}

fn reason(error: &ArchiveError) -> String {
    match error {
        ArchiveError::ProviderUnavailable { reason, .. } => reason.clone(),
        other => other.to_string(),
    }
}

/// The libarchive version in a `--version` line such as
/// `bsdtar 3.5.3 - libarchive 3.7.4 zlib/1.2.12 liblzma/5.4.3`.
pub(crate) fn parse_version(banner: &str) -> Option<Version> {
    if !banner.starts_with("bsdtar ") {
        return None;
    }
    let after = banner.split_once(" libarchive ")?.1;
    let digits = after.split_whitespace().next()?;
    let mut parts = digits.split('.').map(|part| {
        let end = part
            .find(|character: char| !character.is_ascii_digit())
            .unwrap_or(part.len());
        part[..end].parse::<u32>().ok()
    });
    Some(Version(
        parts.next()??,
        parts.next()??,
        parts.next().flatten().unwrap_or(0),
    ))
}
