//! Hashing, directory snapshots and external tool runs.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// Hash a reader in 64 KiB chunks, as an extraction would copy it.
pub fn sha256_reader(reader: &mut dyn Read) -> io::Result<(u64, String)> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut total = 0u64;
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        total += read as u64;
    }
    Ok((total, hex(&hasher.finalize())))
}

pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    Ok(sha256_reader(&mut file)?.1)
}

/// One entry of an extracted tree, compared across readers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Entry {
    File {
        size: u64,
        sha256: String,
    },
    Dir,
    Link {
        target: String,
    },
    /// A FIFO, device or socket: recorded, never opened.
    Special,
}

/// Regular files, directories and links below `root`, keyed by their path
/// with `/` separators. Modification times are returned separately.
pub fn snapshot(root: &Path) -> io::Result<(BTreeMap<String, Entry>, BTreeMap<String, i64>)> {
    unlock(root)?;
    let mut entries = BTreeMap::new();
    let mut times = BTreeMap::new();
    walk(root, root, &mut entries, &mut times)?;
    Ok((entries, times))
}

fn walk(
    root: &Path,
    dir: &Path,
    entries: &mut BTreeMap<String, Entry>,
    times: &mut BTreeMap<String, i64>,
) -> io::Result<()> {
    let mut children: Vec<_> = fs::read_dir(dir)?.collect::<io::Result<_>>()?;
    children.sort_by_key(|child| child.file_name());
    for child in children {
        let path = child.path();
        let relative = relative_name(root, &path);
        let meta = fs::symlink_metadata(&path)?;
        if let Ok(modified) = meta.modified() {
            let seconds = match modified.duration_since(std::time::UNIX_EPOCH) {
                Ok(after) => after.as_secs() as i64,
                Err(before) => -(before.duration().as_secs() as i64),
            };
            times.insert(relative.clone(), seconds);
        }
        if meta.file_type().is_symlink() {
            let target = fs::read_link(&path)?;
            entries.insert(
                relative,
                Entry::Link {
                    target: target.to_string_lossy().replace('\\', "/"),
                },
            );
        } else if meta.is_dir() {
            entries.insert(relative, Entry::Dir);
            walk(root, &path, entries, times)?;
        } else if !meta.is_file() {
            entries.insert(relative, Entry::Special);
        } else {
            entries.insert(
                relative,
                Entry::File {
                    size: meta.len(),
                    sha256: sha256_file(&path)?,
                },
            );
        }
    }
    Ok(())
}

pub fn relative_name(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// A fresh, empty directory.
pub fn fresh_dir(path: &Path) -> io::Result<PathBuf> {
    if path.exists() {
        unlock(path)?;
        fs::remove_dir_all(path)?;
    }
    fs::create_dir_all(path)?;
    Ok(path.to_path_buf())
}

/// An external reader or writer: official RAR and UnRAR, libarchive's
/// bsdtar, 7-Zip.
#[derive(Clone, Debug, Serialize)]
pub struct Tool {
    pub name: &'static str,
    pub path: PathBuf,
    pub version: String,
}

impl Tool {
    /// Find a tool from its environment variable, then on `PATH`.
    pub fn find(name: &'static str, variable: &str, candidates: &[&str]) -> Option<Tool> {
        // An empty variable turns the tool off.
        let path = match std::env::var_os(variable) {
            Some(value) if value.is_empty() => return None,
            Some(value) => PathBuf::from(value),
            None => candidates.iter().find_map(|candidate| which(candidate))?,
        };
        let version = tool_version(name, &path);
        Some(Tool {
            name,
            path,
            version,
        })
    }

    pub fn run(&self, args: &[&std::ffi::OsStr], dir: Option<&Path>) -> io::Result<Run> {
        let mut command = Command::new(&self.path);
        command.args(args);
        if let Some(dir) = dir {
            command.current_dir(dir);
        }
        // Keep tools from waiting on a terminal or a prompt.
        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let started = Instant::now();
        let mut child = command.spawn()?;
        let mut stdout = child.stdout.take().expect("piped stdout");
        let mut stderr = child.stderr.take().expect("piped stderr");
        let out = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = stdout.read_to_end(&mut bytes);
            bytes
        });
        let err = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = stderr.read_to_end(&mut bytes);
            bytes
        });
        let mut timed_out = false;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if started.elapsed() > TOOL_TIMEOUT {
                timed_out = true;
                let _ = child.kill();
                break child.wait()?;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let output = Output {
            status,
            stdout: out.join().unwrap_or_default(),
            stderr: err.join().unwrap_or_default(),
        };
        let mut run = Run::new(output, started.elapsed());
        if timed_out {
            run.status = None;
            run.stderr
                .push_str(&format!("\ntimed out after {} s", TOOL_TIMEOUT.as_secs()));
        }
        Ok(run)
    }
}

/// How long an external tool may run on one archive of the compact corpus.
const TOOL_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Run {
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub elapsed: Duration,
}

impl Run {
    fn new(output: Output, elapsed: Duration) -> Self {
        Self {
            status: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            elapsed,
        }
    }

    pub fn ok(&self) -> bool {
        self.status == Some(0)
    }

    /// The last non-empty output lines, for a report.
    pub fn tail(&self) -> String {
        let text = format!("{}\n{}", self.stdout, self.stderr);
        let lines: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        lines[lines.len().saturating_sub(3)..].join(" | ")
    }
}

fn which(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        for candidate in [name.to_string(), format!("{name}.exe")] {
            let path = dir.join(&candidate);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

fn tool_version(name: &str, path: &Path) -> String {
    let args: &[&str] = match name {
        "bsdtar" => &["--version"],
        "7z" => &["i"],
        _ => &[],
    };
    let Ok(output) = Command::new(path)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
    else {
        return "unknown".into();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .map(str::trim)
        .find(|line| {
            line.starts_with("RAR ")
                || line.starts_with("UNRAR ")
                || line.starts_with("bsdtar ")
                || line.starts_with("7-Zip")
        })
        .unwrap_or("unknown")
        .to_string()
}

/// Give the owner read and write access to everything below `path`.
/// Archives carry DOS read-only and Unix mode bits, which extraction applies
/// and which would stop hashing and cleanup.
pub fn unlock(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    let mut permissions = meta.permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let extra = if meta.is_dir() { 0o700 } else { 0o600 };
        permissions.set_mode(permissions.mode() | extra);
    }
    #[cfg(not(unix))]
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(path, permissions)?;
    if meta.is_dir() {
        for child in fs::read_dir(path)? {
            unlock(&child?.path())?;
        }
    }
    Ok(())
}

/// `builder` at ArcForge's `level`: 1 to 5, or 6 for Smallest, which
/// records level 5 as ArcForge does. A RAR 5 or RAR 7 builder takes
/// ArcForge's settings for the level; another family takes the level.
pub fn arcforge_level(builder: rars::Builder, level: u8) -> rars::Result<rars::Builder> {
    let builder = builder.compression_level(Some(level.min(5)));
    if !matches!(
        builder.format(),
        rars::ArchiveVersion::Rar50 | rars::ArchiveVersion::Rar70
    ) {
        return Ok(builder);
    }
    Ok(match crate::levels::rar5_settings(level)? {
        Some(settings) => builder.rar50_settings(settings),
        None => builder,
    })
}
