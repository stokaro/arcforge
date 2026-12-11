//! What the system does for a plan when there is no ArcForge window: the
//! Trash through the platform layer, the file manager and notifications
//! through the programs each system has for them. Every value is one
//! argument of its own, and every path is a full path.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use arcforge_core::archive::CancellationToken;
use arcforge_core::archive::post_action::{HostFeature, Notice, PostActionHost, Trashed};

pub(crate) struct SystemHost;

impl PostActionHost for SystemHost {
    fn unavailable(&self, feature: HostFeature) -> Option<String> {
        match feature {
            HostFeature::Trash => arcforge_platform_fs::trash_unavailable(),
            feature => unavailable(feature),
        }
    }

    fn reveal(&self, paths: &[PathBuf]) -> Result<(), String> {
        reveal(paths)
    }

    fn notify(&self, notice: &Notice, _: &CancellationToken) -> Result<(), String> {
        notify(notice)
    }

    fn trash(&self, path: &Path) -> Result<Trashed, String> {
        arcforge_platform_fs::move_to_trash(path).map(|location| Trashed { location })
    }
}

/// Run `command`, which has no input and whose output nobody reads.
#[cfg(not(windows))]
fn finish(command: &mut Command, name: &str) -> Result<(), String> {
    let output = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| format!("{name}: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let message = String::from_utf8_lossy(&output.stderr);
    Err(match message.lines().next().map(str::trim) {
        Some(line) if !line.is_empty() => arcforge_core::archive::escape_display(line).to_string(),
        _ => format!("{name} ended with {}", output.status),
    })
}

#[cfg(target_os = "macos")]
fn unavailable(_: HostFeature) -> Option<String> {
    None
}

#[cfg(target_os = "macos")]
fn reveal(paths: &[PathBuf]) -> Result<(), String> {
    finish(
        Command::new("/usr/bin/open").arg("-R").args(&paths[..1]),
        "open",
    )
}

/// The texts are arguments of the script, never part of it.
#[cfg(target_os = "macos")]
fn notify(notice: &Notice) -> Result<(), String> {
    finish(
        Command::new("/usr/bin/osascript")
            .args(["-e", "on run argv"])
            .args([
                "-e",
                "display notification (item 2 of argv) with title (item 1 of argv)",
            ])
            .args(["-e", "end run"])
            .args([&notice.title, &notice.body]),
        "osascript",
    )
}

#[cfg(windows)]
fn unavailable(feature: HostFeature) -> Option<String> {
    (feature == HostFeature::Notify)
        .then(|| "ArcForge shows notifications on Windows only from its window".into())
}

#[cfg(windows)]
fn reveal(paths: &[PathBuf]) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let explorer = PathBuf::from(std::env::var_os("SystemRoot").ok_or("Windows was not found")?)
        .join("explorer.exe");
    let mut select = std::ffi::OsString::from("/select,\"");
    // A path on Windows has no quotation mark.
    select.push(&paths[0]);
    select.push("\"");
    // Explorer's exit code says nothing about the window.
    Command::new(explorer)
        .raw_arg(select)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(drop)
        .map_err(|error| format!("File Explorer did not start: {error}"))
}

#[cfg(windows)]
fn notify(_: &Notice) -> Result<(), String> {
    Err("ArcForge shows notifications on Windows only from its window".into())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn unavailable(feature: HostFeature) -> Option<String> {
    let program = match feature {
        HostFeature::Trash => return None,
        HostFeature::Reveal => "gdbus",
        HostFeature::Notify => "notify-send",
    };
    let found = std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path)
            .any(|folder| folder.is_absolute() && folder.join(program).is_file())
    });
    if !found {
        return Some(format!("the program “{program}” is not installed"));
    }
    let session = std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
        || std::env::var_os("XDG_RUNTIME_DIR")
            .is_some_and(|folder| Path::new(&folder).join("bus").exists());
    (!session).then(|| "there is no desktop session here".to_owned())
}

/// The file manager of the desktop, through the interface they share.
#[cfg(not(any(target_os = "macos", windows)))]
fn reveal(paths: &[PathBuf]) -> Result<(), String> {
    let uris: Vec<String> = paths
        .iter()
        .map(|path| format!("'{}'", file_uri(path)))
        .collect();
    finish(
        Command::new("gdbus")
            .args(["call", "--session", "--timeout", "15"])
            .args(["--dest", "org.freedesktop.FileManager1"])
            .args(["--object-path", "/org/freedesktop/FileManager1"])
            .args(["--method", "org.freedesktop.FileManager1.ShowItems"])
            .arg(format!("[{}]", uris.join(", ")))
            .arg("''"),
        "gdbus",
    )
}

/// The URI of a full path. Every byte but letters, digits and `/-._~` is
/// written as `%XX`, so the text has no quote that could end it early.
#[cfg(not(any(target_os = "macos", windows)))]
fn file_uri(path: &Path) -> String {
    use std::fmt::Write as _;
    use std::os::unix::ffi::OsStrExt;
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri
}

#[cfg(not(any(target_os = "macos", windows)))]
fn notify(notice: &Notice) -> Result<(), String> {
    // The text of a notification is markup, and a file name is not.
    let body = notice
        .body
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    finish(
        Command::new("notify-send")
            .args(["--app-name=ArcForge", "--"])
            .args([&notice.title, &body]),
        "notify-send",
    )
}

#[cfg(all(test, not(any(target_os = "macos", windows))))]
mod tests {
    use super::*;

    #[test]
    fn a_uri_holds_no_character_that_could_end_its_text() {
        use std::os::unix::ffi::OsStrExt;
        let path = Path::new(std::ffi::OsStr::from_bytes(b"/a b/-x', '\n\xff.zip"));
        assert_eq!(file_uri(path), "file:///a%20b/-x%27%2C%20%27%0A%FF.zip");
    }
}
