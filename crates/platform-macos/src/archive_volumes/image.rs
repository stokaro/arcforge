//! Attach and eject a disk image with `diskutil`, as an ordinary user.

use std::ffi::OsStr;
use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const DISKUTIL: &str = "/usr/sbin/diskutil";
const POLL: Duration = Duration::from_millis(20);
/// Attaching takes less than a second. Nothing in it waits for a decoder.
const PATIENCE: Duration = Duration::from_secs(10);

/// The user waits for the names of the programs that use a volume.
pub(super) const LOOK_UP: Duration = Duration::from_secs(5);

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
fn finish(child: Child) -> io::Result<()> {
    let output = child.wait_with_output()?;
    if output.status.success() {
        return Ok(());
    }
    let (text, complaint) = (
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let mut complaint = complaint.lines().chain(text.lines()).map(str::trim);
    let complaint = complaint.find(|line| !line.is_empty());
    Err(io::Error::other(
        complaint.unwrap_or("diskutil failed.").to_owned(),
    ))
}

pub(super) fn is_mounted(point: &Path) -> bool {
    let device = |path: &Path| fs::metadata(path).map(|data| data.dev());
    match (device(point), point.parent().map(device)) {
        (Ok(own), Some(Ok(parent))) => own != parent,
        _ => false,
    }
}

/// An attached disk image. It outlives the process that serves it.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct Image {
    pub url: String,
    /// Such as `/dev/disk4`.
    pub device: String,
}

impl Image {
    /// Whether this account attached it.
    pub fn is_own(&self) -> bool {
        let own = fs::metadata(std::env::temp_dir()).map(|data| data.uid());
        let device = fs::metadata(&self.device).map(|data| data.uid());
        matches!((own, device), (Ok(own), Ok(device)) if own == device)
    }

    /// On macOS 13 every account of the Mac can read a new device.
    fn keep_private(&self) -> io::Result<()> {
        let raw = self.device.replace("/dev/", "/dev/r");
        for device in [&self.device, &raw] {
            fs::set_permissions(device, Permissions::from_mode(0o400))?;
        }
        Ok(())
    }

    /// Take the volume away from all programs and detach the image, unless
    /// that has happened already.
    pub fn detach(&self) -> io::Result<()> {
        // The next disk gets the number of one that is gone.
        if !attached()?.contains(self) {
            return Ok(());
        }
        // It fails if no volume is mounted. The next step tells.
        let _ = finish(diskutil(&["unmountDisk", "force", &self.device])?);
        finish(diskutil(&["eject", &self.device])?)
    }
}

/// The images that come from a server on this Mac.
pub(super) fn attached() -> io::Result<Vec<Image>> {
    let output = Command::new("/usr/bin/hdiutil")
        .arg("info")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other("macOS did not list its disk images."));
    }
    Ok(images(&String::from_utf8_lossy(&output.stdout)))
}

fn images(info: &str) -> Vec<Image> {
    // A line of `=` starts each image. Its devices come last, the whole disk
    // first.
    let sections = info.split("\n====").filter_map(|section| {
        let mut lines = section.lines();
        let url = lines.find_map(|line| line.strip_prefix("image-path"))?;
        let url = url.trim_start().strip_prefix(':')?.trim();
        let device = lines.find(|line| line.starts_with("/dev/disk"))?;
        Some(Image {
            url: url.to_owned(),
            device: device.split_whitespace().next()?.to_owned(),
        })
    });
    sections
        .filter(|image| image.url.starts_with("http://127.0.0.1:"))
        .collect()
}

/// Attach the image and mount its volume at `point`. `started` gets the
/// process that looks at the image first. No image stays after an error.
pub(super) fn attach(
    url: &str,
    point: &Path,
    started: &dyn Fn(u32),
    canceled: &dyn Fn() -> bool,
) -> io::Result<Image> {
    let own = || attached().map(|all| all.into_iter().find(|image| image.url == url));
    let mounted = mount(url, point, started, canceled);
    let mut image = own().inspect_err(|_| {
        if is_mounted(point) {
            let _ = eject(point);
        }
    })?;
    if mounted.as_ref().is_err_and(interrupted) {
        // The system goes on without the tool.
        let end = Instant::now() + Duration::from_secs(2);
        while image.is_none() && Instant::now() < end {
            thread::sleep(POLL * 5);
            image = own()?;
        }
    }
    let ready = mounted.and_then(|()| match &image {
        _ if canceled() => Err(io::ErrorKind::Interrupted.into()),
        Some(image) => image.keep_private(),
        None => Err(io::Error::other("macOS did not keep the disk image.")),
    });
    match (ready, image) {
        (Ok(()), Some(image)) => Ok(image),
        (ready, image) => {
            if let Some(image) = image {
                image.detach()?;
            }
            Err(ready.err().unwrap_or(io::ErrorKind::NotFound.into()))
        }
    }
}

fn interrupted(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::Interrupted
}

/// Run the tool to its end, because an early one leaves an image behind.
fn mount(
    url: &str,
    point: &Path,
    started: &dyn Fn(u32),
    canceled: &dyn Fn() -> bool,
) -> io::Result<()> {
    let dashes = dashes();
    let read_only = format!("{dashes}readOnly");
    let mount_point = format!("{dashes}mountPoint");
    let point = point
        .to_str()
        .ok_or_else(|| io::Error::other("Invalid mount point."))?;
    let mut child = diskutil(&["image", "attach", &read_only, &mount_point, point, url])?;
    started(child.id());
    let mut since = None;
    while child.try_wait()?.is_none() {
        if canceled() && since.get_or_insert_with(Instant::now).elapsed() > PATIENCE {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::ErrorKind::Interrupted.into());
        }
        thread::sleep(POLL);
    }
    finish(child)
}

/// Eject the volume and its image. This fails while a program uses it.
pub(super) fn eject(point: &Path) -> io::Result<()> {
    let name = point
        .to_str()
        .ok_or_else(|| io::Error::other("Invalid mount point."))?;
    finish(diskutil(&["eject", name])?)
}

/// Who has something of a volume open.
#[derive(Debug, Eq, PartialEq)]
pub(super) enum Use {
    Nobody,
    /// Only the system, which reads a file for its thumbnail or its index.
    /// The user knows nothing about it and loses nothing.
    Service,
    Program(String),
}

/// Another program of this account that has something of the volume open, as
/// far as it would prevent an eject. An error says that this is not known.
pub(super) fn user(point: &Path, end: Instant) -> io::Result<Use> {
    let mut child = Command::new("/usr/sbin/lsof")
        .args(["-n", "-P", "-w", "+c", "0", "-F", "pcfa", "+f", "--"])
        .arg(point)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    // Another volume can make it wait.
    while child.try_wait()?.is_none() {
        if Instant::now() > end {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::ErrorKind::TimedOut.into());
        }
        thread::sleep(POLL);
    }
    let output = child.wait_with_output()?;
    let list = String::from_utf8_lossy(&output.stdout);
    let users = using(&list, std::process::id());
    if users.is_empty() {
        return Ok(Use::Nobody);
    }
    for (process, name) in users {
        if !program(process).is_some_and(|path| is_service(&path)) {
            return Ok(Use::Program(match name {
                "QuickLookUIService" => "Quick Look".into(),
                name => name.into(),
            }));
        }
    }
    Ok(Use::Service)
}

/// The processes in a list of `lsof`, except `own`. Finder watches a folder
/// with a descriptor that has no access mode. macOS ejects the volume all the
/// same.
fn using(list: &str, own: u32) -> Vec<(&str, &str)> {
    let own = own.to_string();
    let mut process = "";
    let mut name = "";
    let mut open = "";
    let mut found = Vec::new();
    for line in list.lines() {
        let used = match line.split_at_checked(1) {
            Some(("p", id)) => {
                process = id;
                false
            }
            Some(("c", command)) => {
                name = command;
                false
            }
            Some(("f", file)) => {
                open = file;
                matches!(file, "cwd" | "rtd" | "txt" | "mem")
            }
            Some(("a", access)) => matches!(access, "r" | "w" | "u") && !open.is_empty(),
            _ => false,
        };
        if used && process != own && !found.contains(&(process, name)) {
            found.push((process, name));
        }
    }
    found
}

/// The executable of a process of this account.
fn program(process: &str) -> Option<PathBuf> {
    let output = Command::new("/bin/ps")
        .args(["-ww", "-o", "comm=", "-p", process])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let path = String::from_utf8(output.stdout).ok()?;
    Some(path.trim_end().into())
}

/// Whether macOS runs this program by itself, for thumbnails or for the index.
/// Other applications can bring extensions for thumbnails, as ArcForge does.
fn is_service(program: &Path) -> bool {
    let index = Path::new("/System/Library/Frameworks/CoreServices.framework");
    let thumbnails = Path::new("/System/Library/Frameworks/QuickLookThumbnailing.framework");
    let services = ["mds", "mds_stores", "mdworker", "mdworker_shared"];
    // Older systems make their thumbnails with these.
    let old = ["quicklookd", "QuickLookSatellite"];
    let name = program.file_name().and_then(OsStr::to_str).unwrap_or("");
    if program.starts_with(thumbnails)
        || program.starts_with(index) && services.contains(&name)
        || program.starts_with("/System/Library/Frameworks") && old.contains(&name)
    {
        return true;
    }
    let extension = program
        .ancestors()
        .find(|folder| folder.extension() == Some(OsStr::new("appex")));
    let kind = b"com.apple.quicklook.thumbnail";
    extension.is_some_and(|folder| {
        // Text of this kind is the same in both formats of the file.
        fs::read(folder.join("Contents/Info.plist"))
            .is_ok_and(|info| info.windows(kind.len()).any(|part| part == kind))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_images_from_this_mac_are_listed_with_their_whole_disk() {
        let info = "\
framework       : 710.60.3
driver          : 710.60.3
================================================
image-path      : /Users/one/Disk image.dmg
image-type      : read-only disk image
/dev/disk3\tGUID_partition_scheme
/dev/disk3s1\t48465300-0000-11AA\t/Volumes/Other
================================================
image-path      : http://127.0.0.1:49152/arcforge-volumes-1/2.img
image-type      : read/write disk image
mounting user   : admin
process ID      : 734
framework name  : DiskImages2
/dev/disk4\t\t/private/var/folders/v2/T/arcforge-volumes-1/C.zip
================================================
image-path      : http://127.0.0.1:49153/arcforge-volumes-1/3.img
framework name  : DiskImages2
/dev/disk12
/dev/disk12s1\t\t/Volumes/image-path : x
";
        let image = |url: &str, device: &str| Image {
            url: format!("http://127.0.0.1:{url}"),
            device: device.into(),
        };
        let expected = [
            image("49152/arcforge-volumes-1/2.img", "/dev/disk4"),
            image("49153/arcforge-volumes-1/3.img", "/dev/disk12"),
        ];
        assert_eq!(images(info), expected);
        assert_eq!(images("framework : 1\ndriver : 2\n"), []);
    }

    #[test]
    fn a_program_with_an_open_file_uses_the_volume_and_a_watcher_does_not() {
        let watcher = "p1\ncFinder\nf12\na \nf13\na \n";
        assert_eq!(using(watcher, 9), []);
        assert_eq!(using("", 9), []);
        for (row, name) in [
            ("p2\nccp\nf3\nar\n", "cp"),
            ("p2\ncMy App\nfcwd\na \n", "My App"),
            ("p2\ncTool\nftxt\na \n", "Tool"),
            ("p2\ncTwice\nf3\nar\nf4\nar\n", "Twice"),
        ] {
            let list = format!("{watcher}{row}p4\ncmds\nf5\nar\n");
            assert_eq!(using(&list, 9), [("2", name), ("4", "mds")]);
            // This program does not wait for itself.
            assert_eq!(using(&list, 2), [("4", "mds")]);
        }
    }

    #[test]
    fn only_thumbnails_and_the_index_are_work_of_the_system() {
        let temporary = tempfile::tempdir().unwrap();
        let extension = |name: &str, kind: &str| {
            let contents = temporary.path().join(name).join("Contents");
            fs::create_dir_all(&contents).unwrap();
            let info = format!("<key>EXExtensionPointIdentifier</key><string>{kind}</string>");
            fs::write(contents.join("Info.plist"), info).unwrap();
            contents.join("MacOS/Extension")
        };
        let frameworks = Path::new("/System/Library/Frameworks");
        for service in [
            frameworks.join("QuickLookThumbnailing.framework/Support/com.apple.quicklook.ThumbnailsAgent"),
            frameworks.join("CoreServices.framework/Versions/A/Frameworks/Metadata.framework/Versions/A/Support/mdworker_shared"),
            frameworks.join("QuickLook.framework/Versions/A/Resources/quicklookd.app/Contents/MacOS/quicklookd"),
            extension("Text.appex", "com.apple.quicklook.thumbnail.secure"),
            extension("Other.appex", "com.apple.quicklook.thumbnail"),
        ] {
            assert!(is_service(&service), "{service:?}");
        }
        for program in [
            // Finder copies files itself.
            "/System/Library/CoreServices/Finder.app/Contents/MacOS/Finder".into(),
            frameworks.join("QuickLookUI.framework/Versions/A/XPCServices/QuickLookUIService.xpc/Contents/MacOS/QuickLookUIService"),
            "/bin/cp".into(),
            "/Users/one/mdworker".into(),
            extension("Share.appex", "com.apple.share-services"),
            temporary.path().join("Missing.appex/Contents/MacOS/Extension"),
        ] {
            assert!(!is_service(&program), "{program:?}");
        }
    }

    #[test]
    fn a_process_has_a_path() {
        let own = program(&std::process::id().to_string()).unwrap();
        assert_eq!(
            own.file_name(),
            std::env::current_exe().unwrap().file_name()
        );
        assert_eq!(program("999999999"), None);
    }

    #[test]
    fn an_ordinary_folder_is_not_mounted() {
        assert!(!is_mounted(&std::env::temp_dir()));
        assert!(!is_mounted(Path::new("/missing")));
        assert!(is_mounted(Path::new("/dev")));
    }
}
