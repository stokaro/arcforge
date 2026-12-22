//! Attach and eject a disk image with `diskutil`, as an ordinary user.

use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

const DISKUTIL: &str = "/usr/sbin/diskutil";
const POLL: Duration = Duration::from_millis(20);

/// macOS 13 spells the options with one hyphen.
fn dashes() -> &'static str {
    let version = Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .stdin(Stdio::null())
        .output();
    let old = version.is_ok_and(|output| output.stdout.starts_with(b"13."));
    if old { "-" } else { "--" }
}

fn diskutil(args: &[&str]) -> io::Result<Child> {
    Command::new(DISKUTIL)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

/// What the tool printed, or its complaint.
fn finish(mut child: Child, canceled: &dyn Fn() -> bool) -> io::Result<String> {
    while child.try_wait()?.is_none() {
        if canceled() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::ErrorKind::Interrupted.into());
        }
        thread::sleep(POLL);
    }
    // Both fit into their pipes.
    let output = child.wait_with_output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    if output.status.success() {
        return Ok(text.into_owned());
    }
    let complaint = String::from_utf8_lossy(&output.stderr);
    let complaint = complaint.lines().chain(text.lines());
    let complaint = complaint.map(str::trim).find(|line| !line.is_empty());
    Err(io::Error::other(
        complaint.unwrap_or("diskutil failed.").to_owned(),
    ))
}

pub(super) fn is_mounted(point: &Path) -> bool {
    let device = |path: &Path| std::fs::metadata(path).map(|data| data.dev());
    match (device(point), point.parent().map(device)) {
        (Ok(own), Some(Ok(parent))) => own != parent,
        _ => false,
    }
}

/// Attach the image and mount its volume at `point`. `started` gets the
/// process that looks at the image first.
pub(super) fn attach(
    url: &str,
    point: &Path,
    started: &dyn Fn(u32),
    canceled: &dyn Fn() -> bool,
) -> io::Result<()> {
    let dashes = dashes();
    let read_only = format!("{dashes}readOnly");
    let mount_point = format!("{dashes}mountPoint");
    let point_name = point
        .to_str()
        .ok_or_else(|| io::Error::other("Invalid mount point."))?;
    let args = ["image", "attach", &read_only, &mount_point, point_name, url];
    let child = diskutil(&args)?;
    started(child.id());
    let done = finish(child, canceled);
    // The system can go on after its tool has ended.
    if let Err(error) = done {
        let _ = eject(point, true);
        return Err(error);
    }
    if !is_mounted(point) {
        return Err(io::Error::other("macOS did not mount the archive."));
    }
    Ok(())
}

/// The device below a mount point, from a list with rows like
/// `/dev/disk4 on /Volumes/Name (hfs, local)`.
fn device<'a>(mounts: &'a str, point: &str) -> Option<&'a str> {
    let mut rows = mounts.lines().filter_map(|row| row.split_once(" on "));
    rows.find_map(|(device, rest)| {
        let rest = rest.strip_prefix(point)?;
        rest.starts_with(" (").then_some(device)
    })
}

/// Unmount the volume and detach its image. Without `force` this fails while
/// a program uses the volume.
pub(super) fn eject(point: &Path, force: bool) -> io::Result<()> {
    if !is_mounted(point) {
        return Ok(());
    }
    let name = point
        .to_str()
        .ok_or_else(|| io::Error::other("Invalid mount point."))?;
    let run = |args: &[&str]| finish(diskutil(args)?, &|| false).map(drop);
    if !force {
        return run(&["eject", name]);
    }
    // macOS 13 cannot force an eject, only an unmount.
    let mounts = Command::new("/sbin/mount").stdin(Stdio::null()).output()?;
    let mounts = String::from_utf8_lossy(&mounts.stdout);
    run(&["unmount", "force", name])?;
    match device(&mounts, name) {
        Some(device) => run(&["eject", device]),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_device_of_a_mount_point_is_found_by_its_whole_name() {
        let mounts = "\
/dev/disk3s1 on / (apfs, sealed, local, read-only)
/dev/disk5 on /private/tmp/a on b.zip (2) (hfs, local, read-only)
/dev/disk4 on /private/tmp/a on b.zip (hfs, local, read-only)
";
        let find = |point| device(mounts, point);
        assert_eq!(find("/private/tmp/a on b.zip (2)"), Some("/dev/disk5"));
        assert_eq!(find("/private/tmp/a"), None);
        assert_eq!(find("/"), Some("/dev/disk3s1"));
    }

    #[test]
    fn an_ordinary_folder_is_not_mounted() {
        assert!(!is_mounted(&std::env::temp_dir()));
        assert!(!is_mounted(Path::new("/missing")));
        assert!(is_mounted(Path::new("/dev")));
    }
}
