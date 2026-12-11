//! The desktop's Trash, through GLib's `gio`.

/// Why nothing can be moved to the Trash here, or `None` when it can be
/// tried.
pub fn trash_unavailable() -> Option<String> {
    let found = std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path)
            .any(|folder| folder.is_absolute() && folder.join("gio").is_file())
    });
    (!found).then(|| "the program “gio” is not installed".into())
}

/// Move `path` to the desktop's Trash with `gio trash`, which follows the
/// freedesktop Trash specification. A volume without a Trash folder makes it
/// fail rather than delete the file.
pub fn trash(path: &std::path::Path) -> Result<(), String> {
    let output = std::process::Command::new("gio")
        .arg("trash")
        .arg("--")
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output()
        .map_err(|error| format!("gio: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let message = String::from_utf8_lossy(&output.stderr);
    match message.lines().next().map(str::trim) {
        Some(line) if !line.is_empty() => Err(line.to_owned()),
        _ => Err(format!("gio trash returned {}", output.status)),
    }
}
