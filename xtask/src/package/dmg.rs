//! The development disk image of a macOS bundle (#58).
//!
//! The image holds `ArcForge.app` and a link to `/Applications`, so
//! installing is one drag, in a Finder window laid out by a `.DS_Store`
//! this module writes itself: Finder is never scripted, and the build runs
//! headless on any Mac with only `hdiutil`. The image is HFS+, whose
//! catalog IDs the background picture's alias names, and is compressed
//! read-only. It is unsigned, and its volume name, file name and window
//! say so; the notarized image comes with Developer ID signing (#61), which
//! signs the extension, then the app, then the image.
//!
//! See docs/decisions/macos-dmg.md.

mod alias;
mod bplist;
mod ds_store;

use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::Command;

use sha2::{Digest, Sha256};

use crate::Result;

/// The volume name. Finder shows it as the window's title and in the
/// sidebar; the alias format limits it to 27 bytes.
pub(crate) const VOLUME_NAME: &str = "ArcForge Unsigned";
/// The compressed format: LZFSE, which every macOS ArcForge supports
/// reads, smaller than zlib and faster to open than LZMA.
pub(crate) const FORMAT: &str = "ULFO";
/// The window background: 1x and 2x in one TIFF, drawn by
/// `scripts/generate_dmg_background.swift` for the layout below.
pub(crate) const BACKGROUND: &str = "assets/brand/macos/dmg/background-unsigned.tiff";
/// The mounted volume's icon.
pub(crate) const VOLUME_ICON: &str = "assets/brand/ArcForge.icns";
pub(crate) const APP: &str = "ArcForge.app";
pub(crate) const APPLICATIONS: &str = "Applications";
const BACKGROUND_FOLDER: &str = ".background";
const BACKGROUND_FILE: &str = "background.tiff";
const VOLUME_ICON_FILE: &str = ".VolumeIcon.icns";
const STORE: &str = ".DS_Store";
/// fseventsd writes its event log onto a volume mounted read-write when the
/// volume is detached, unless the volume holds `.fseventsd/no_log` when it
/// is mounted. The image carries that empty marker and no log.
pub(crate) const FSEVENTS_FOLDER: &str = ".fseventsd";
pub(crate) const FSEVENTS_NO_LOG: &str = "no_log";

/// Every entry at the root of the volume, sorted. Nothing else ships.
pub(crate) const ROOT_ENTRIES: [&str; 6] = [
    STORE,
    VOLUME_ICON_FILE,
    BACKGROUND_FOLDER,
    FSEVENTS_FOLDER,
    APPLICATIONS,
    APP,
];

/// The window's content area in points, and where it opens on screen.
/// Finder measures the origin from the bottom left of the screen: 300
/// points up puts the window's top below the menu bar on a 768-point
/// display and near the middle of larger ones.
pub(crate) const WINDOW_SIZE: (u32, u32) = (640, 400);
const WINDOW_ORIGIN: (u32, u32) = (200, 300);
/// Finder's largest standard icon size, as the app's drag source.
pub(crate) const ICON_SIZE: u32 = 128;
const TEXT_SIZE: f64 = 13.0;
/// Icon centers from the content area's top left.
pub(crate) const APP_POSITION: (u32, u32) = (170, 185);
pub(crate) const APPLICATIONS_POSITION: (u32, u32) = (470, 185);

/// `com.apple.FinderInfo` of a folder with a custom icon: `kHasCustomIcon`
/// in the Finder flags at byte 8.
const CUSTOM_ICON_FINDER_INFO: &str =
    "0000000000000000040000000000000000000000000000000000000000000000";

/// What the `.DS_Store` needs from the built volume: the catalog IDs and
/// dates the background's alias names.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct VolumeFacts {
    /// Seconds since 1904.
    pub volume_created: u32,
    pub folder_id: u32,
    pub file_id: u32,
    /// Seconds since 1904.
    pub file_created: u32,
}

/// The `.DS_Store` of the volume's root folder.
pub(crate) fn store(facts: &VolumeFacts) -> Result<Vec<u8>> {
    use bplist::Value;
    use ds_store::{Data, Record};
    let alias = alias::Alias {
        volume_name: VOLUME_NAME.to_owned(),
        volume_created: facts.volume_created,
        mount_point: format!("/Volumes/{VOLUME_NAME}"),
        file_name: BACKGROUND_FILE.to_owned(),
        file_id: facts.file_id,
        file_created: facts.file_created,
        folder_name: BACKGROUND_FOLDER.to_owned(),
        folder_ids: vec![facts.folder_id],
        path: format!("/{BACKGROUND_FOLDER}/{BACKGROUND_FILE}"),
    }
    .encode()?;
    let browser = Value::Dictionary(vec![
        ("ContainerShowSidebar".into(), Value::Bool(false)),
        ("PreviewPaneVisibility".into(), Value::Bool(false)),
        ("ShowPathbar".into(), Value::Bool(false)),
        ("ShowSidebar".into(), Value::Bool(false)),
        ("ShowStatusBar".into(), Value::Bool(false)),
        ("ShowTabView".into(), Value::Bool(false)),
        ("ShowToolbar".into(), Value::Bool(false)),
        (
            "WindowBounds".into(),
            Value::String(format!(
                "{{{{{}, {}}}, {{{}, {}}}}}",
                WINDOW_ORIGIN.0, WINDOW_ORIGIN.1, WINDOW_SIZE.0, WINDOW_SIZE.1
            )),
        ),
    ]);
    let icons = Value::Dictionary(vec![
        ("arrangeBy".into(), Value::String("none".into())),
        ("backgroundColorBlue".into(), Value::Real(1.0)),
        ("backgroundColorGreen".into(), Value::Real(1.0)),
        ("backgroundColorRed".into(), Value::Real(1.0)),
        ("backgroundImageAlias".into(), Value::Data(alias)),
        // A picture background.
        ("backgroundType".into(), Value::Integer(2)),
        ("gridOffsetX".into(), Value::Real(0.0)),
        ("gridOffsetY".into(), Value::Real(0.0)),
        ("gridSpacing".into(), Value::Real(100.0)),
        ("iconSize".into(), Value::Real(f64::from(ICON_SIZE))),
        ("labelOnBottom".into(), Value::Bool(true)),
        ("showIconPreview".into(), Value::Bool(true)),
        ("showItemInfo".into(), Value::Bool(false)),
        ("textSize".into(), Value::Real(TEXT_SIZE)),
        ("viewOptionsVersion".into(), Value::Integer(1)),
    ]);
    ds_store::encode(&[
        Record::new(".", b"bwsp", Data::Blob(bplist::encode(&browser))),
        Record::new(".", b"icvp", Data::Blob(bplist::encode(&icons))),
        // Icon view, in the record of older and of current Finder.
        Record::new(".", b"icvl", Data::Type(*b"icnv")),
        Record::new(".", b"vstl", Data::Type(*b"icnv")),
        Record::new(".", b"vSrn", Data::Long(1)),
        Record::new(
            APP,
            b"Iloc",
            ds_store::icon_location(APP_POSITION.0, APP_POSITION.1),
        ),
        Record::new(
            APPLICATIONS,
            b"Iloc",
            ds_store::icon_location(APPLICATIONS_POSITION.0, APPLICATIONS_POSITION.1),
        ),
    ])
}

/// A digest of an application bundle's files: each one's path, mode and
/// SHA-256, in path order. It is the same for the app in the ZIP and the
/// app in the image exactly when they hold the same files, so the release
/// check can compare the two on any host.
pub(crate) fn tree_digest(app: &Path) -> Result<String> {
    let mut digest = Sha256::new();
    let mut count = 0;
    for path in crate::package::files(app)? {
        let relative = path
            .strip_prefix(app)?
            .iter()
            .map(|part| part.to_str().ok_or("non-UTF-8 name in the app"))
            .collect::<std::result::Result<Vec<_>, _>>()?
            .join("/");
        // HFS+ stores names decomposed, so a name outside ASCII would read
        // back from the image other than from the ZIP.
        if !relative.is_ascii() {
            return Err(format!("the app holds a name outside ASCII: {relative}").into());
        }
        #[cfg(unix)]
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            fs::metadata(&path)?.permissions().mode() & 0o777
        };
        #[cfg(not(unix))]
        let mode = crate::package::mode(&path);
        digest.update(format!(
            "{relative}\0{mode:o}\0{}\n",
            crate::package::hash_file(&path)?
        ));
        count += 1;
    }
    if count == 0 {
        return Err(format!("{} holds no files", app.display()).into());
    }
    Ok(format!("{:x}", digest.finalize()))
}

/// Build `image` from the signed app in `staging`, with its checksum file.
pub(crate) fn create(
    root: &Path,
    target_dir: &Path,
    staging: &Path,
    target: &crate::release::Target,
    image: &Path,
) -> Result<()> {
    if !cfg!(target_os = "macos") {
        return Err("a macOS disk image is built with hdiutil on a macOS host".into());
    }
    let work = target_dir.join("arcforge-dmg").join(target.stem());
    if work.exists() {
        fs::remove_dir_all(&work)?;
    }
    let source = work.join("source");
    fs::create_dir_all(&source)?;
    crate::package::copy_directory(&staging.join(APP), &source.join(APP))?;
    // The modes the ZIP records, so both deliveries carry the same app.
    normalize_modes(&source.join(APP))?;
    let background = source.join(BACKGROUND_FOLDER);
    fs::create_dir(&background)?;
    fs::copy(root.join(BACKGROUND), background.join(BACKGROUND_FILE))?;
    fs::copy(root.join(VOLUME_ICON), source.join(VOLUME_ICON_FILE))?;
    fs::create_dir(source.join(FSEVENTS_FOLDER))?;
    fs::write(source.join(FSEVENTS_FOLDER).join(FSEVENTS_NO_LOG), b"")?;
    // Build machines add extended attributes such as com.apple.provenance;
    // the image carries none. Before the Applications link exists, so
    // nothing here follows it.
    crate::run(Command::new("xattr").arg("-cr").arg(&source))?;
    // Room for the files, the HFS+ catalog and the .DS_Store.
    let bytes: u64 = crate::package::files(&source)?
        .iter()
        .map(|path| fs::metadata(path).map(|metadata| metadata.len()))
        .sum::<std::io::Result<u64>>()?;
    let megabytes = bytes / (1024 * 1024) * 5 / 4 + 16;
    #[cfg(unix)]
    std::os::unix::fs::symlink("/Applications", source.join(APPLICATIONS))?;
    let writable = work.join("writable.dmg");
    let mut create = Command::new("hdiutil");
    create
        .args(["create", "-volname", VOLUME_NAME])
        .args(["-fs", "HFS+", "-format", "UDRW", "-size"])
        .arg(format!("{megabytes}m"))
        .arg("-srcfolder")
        .arg(&source)
        .arg(&writable);
    run_when_free(&mut create, Some(&writable))?;
    {
        let mount = Mount::attach(&writable, false)?;
        let volume = &mount.point;
        crate::run(
            Command::new("xattr")
                .args(["-wx", "com.apple.FinderInfo", CUSTOM_ICON_FINDER_INFO])
                .arg(volume),
        )?;
        fs::write(volume.join(STORE), store(&volume_facts(volume)?)?)?;
        // Records the system writes on a mounted volume; none is part of
        // the image.
        for name in [".Spotlight-V100", ".Trashes", ".TemporaryItems"] {
            let path = volume.join(name);
            if fs::symlink_metadata(&path).is_ok() {
                fs::remove_dir_all(&path)?;
            }
        }
        mount.detach()?;
    }
    // What a user's Mac will mount, read back before it is compressed:
    // fseventsd writes on detach, after anything above could look.
    {
        let mount = Mount::attach(&writable, true)?;
        let checked = check_root(&mount.point);
        mount.detach()?;
        checked?;
    }
    let filename = image
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("invalid disk image filename")?;
    // Converted beside the destination, so the final rename stays on one
    // file system, and renamed only once complete.
    let partial = image.with_file_name(format!(".{filename}.partial"));
    if partial.exists() {
        fs::remove_dir_all(&partial)?;
    }
    fs::create_dir(&partial)?;
    let compressed = partial.join(filename);
    let mut convert = Command::new("hdiutil");
    convert
        .args(["convert", "-format", FORMAT, "-o"])
        .arg(&compressed)
        .arg(&writable);
    run_when_free(&mut convert, Some(&compressed))?;
    fs::rename(&compressed, image)?;
    fs::remove_dir(&partial)?;
    fs::remove_dir_all(&work)?;
    let digest = crate::package::hash_file(image)?;
    fs::write(
        image.with_file_name(format!("{filename}.sha256")),
        format!("{digest}  {filename}\n"),
    )?;
    println!("Created {}\nSHA-256 {digest}", image.display());
    Ok(())
}

/// Give every file of the app the mode its ZIP entry records, and every
/// folder 0755.
fn normalize_modes(app: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fn visit(path: &Path) -> Result<()> {
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
            for entry in fs::read_dir(path)? {
                let entry = entry?;
                if entry.file_type()?.is_dir() {
                    visit(&entry.path())?;
                } else {
                    let mode = crate::package::mode(&entry.path());
                    fs::set_permissions(entry.path(), fs::Permissions::from_mode(mode))?;
                }
            }
            Ok(())
        }
        visit(app)?;
    }
    #[cfg(not(unix))]
    let _ = app;
    Ok(())
}

/// The catalog IDs and dates of a mounted image's background picture.
pub(crate) fn volume_facts(volume: &Path) -> Result<VolumeFacts> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let mac_seconds = |path: &Path| -> Result<u32> {
            let created = fs::metadata(path)?.created()?;
            let unix = created.duration_since(std::time::UNIX_EPOCH)?.as_secs();
            Ok(u32::try_from(unix + alias::MAC_EPOCH_OFFSET)?)
        };
        let folder = volume.join(BACKGROUND_FOLDER);
        let file = folder.join(BACKGROUND_FILE);
        Ok(VolumeFacts {
            volume_created: mac_seconds(volume)?,
            folder_id: u32::try_from(fs::metadata(&folder)?.ino())?,
            file_id: u32::try_from(fs::metadata(&file)?.ino())?,
            file_created: mac_seconds(&file)?,
        })
    }
    #[cfg(not(unix))]
    {
        let _ = volume;
        Err("HFS+ catalog IDs are read on macOS".into())
    }
}

/// The exact entries at the root of the volume, and `.fseventsd` holding
/// only its empty marker, not an event log.
pub(crate) fn check_root(volume: &Path) -> Result<()> {
    let mut entries = fs::read_dir(volume)?
        .map(|entry| {
            entry?
                .file_name()
                .into_string()
                .map_err(|_| "non-UTF-8 name on the volume".into())
        })
        .collect::<Result<Vec<String>>>()?;
    entries.sort_unstable();
    if entries != ROOT_ENTRIES {
        return Err(format!("the volume holds {entries:?}, not exactly {ROOT_ENTRIES:?}").into());
    }
    let events = volume.join(FSEVENTS_FOLDER);
    let markers = fs::read_dir(&events)?
        .map(|entry| Ok(entry?.file_name()))
        .collect::<Result<Vec<_>>>()?;
    let marker = events.join(FSEVENTS_NO_LOG);
    if markers != [FSEVENTS_NO_LOG]
        || !fs::symlink_metadata(&marker)?.is_file()
        || fs::metadata(&marker)?.len() != 0
    {
        return Err(format!(
            "{FSEVENTS_FOLDER} must hold only an empty {FSEVENTS_NO_LOG}, not an event log"
        )
        .into());
    }
    Ok(())
}

/// An image attached without Finder: hidden from it, never opened, at a
/// mount point in a private temporary folder (macOS refuses to mount on
/// some volumes that may hold the target directory). Dropping it detaches
/// the image.
pub(crate) struct Mount {
    pub point: std::path::PathBuf,
    /// Removed with the mount point once the image is detached, and kept
    /// when detaching fails, so nothing deletes files on a mounted volume.
    home: Option<crate::release::unpack::Directory>,
    attached: bool,
}

impl Mount {
    pub(crate) fn attach(image: &Path, read_only: bool) -> Result<Self> {
        let home = crate::release::unpack::Directory::new()?;
        let point = home.0.join("volume");
        fs::create_dir(&point)?;
        let mut command = Command::new("hdiutil");
        command
            .args(["attach", "-nobrowse", "-noautoopen", "-noverify"])
            .arg(if read_only { "-readonly" } else { "-readwrite" })
            .arg("-mountpoint")
            .arg(&point)
            .arg(image);
        run_when_free(&mut command, None)?;
        Ok(Self {
            point,
            home: Some(home),
            attached: true,
        })
    }

    /// Detach, retrying while the system still holds files open, such as
    /// Spotlight looking at a new volume.
    pub(crate) fn detach(mut self) -> Result<()> {
        self.attached = false;
        let detached = detach(&self.point);
        if detached.is_err() {
            std::mem::forget(self.home.take());
        }
        detached
    }
}

impl Drop for Mount {
    fn drop(&mut self) {
        if self.attached && detach(&self.point).is_err() {
            std::mem::forget(self.home.take());
        }
    }
}

/// Run an `hdiutil` command, again while the system still holds the image or
/// a volume. `hdiutil create` mounts the new image for a moment, and
/// Spotlight or an antivirus program may look at it then (#973). Remove what
/// the failed run left at `output` first. Any other failure ends the build.
fn run_when_free(command: &mut Command, output: Option<&Path>) -> Result<()> {
    let waits = [1, 2, 4, 8, 8].map(std::time::Duration::from_secs);
    let mut again = waits.iter();
    loop {
        eprintln!("$ {command:?}");
        let ran = command.output()?;
        std::io::stdout().write_all(&ran.stdout)?;
        std::io::stderr().write_all(&ran.stderr)?;
        if ran.status.success() {
            return Ok(());
        }
        let wait = again.next().filter(|_| is_busy(&ran.stderr));
        let Some(wait) = wait else {
            return Err(format!("command failed with {}: {command:?}", ran.status).into());
        };
        if let Some(output) = output
            && fs::symlink_metadata(output).is_ok()
        {
            fs::remove_file(output)?;
        }
        std::thread::sleep(*wait);
    }
}

/// The errors EBUSY and EAGAIN in the words of `hdiutil`.
fn is_busy(message: &[u8]) -> bool {
    let message = String::from_utf8_lossy(message);
    ["Resource busy", "Resource temporarily unavailable"]
        .iter()
        .any(|error| message.contains(error))
}

fn detach(point: &Path) -> Result<()> {
    for attempt in 0..6 {
        let mut command = Command::new("hdiutil");
        command.args(["detach", "-quiet"]);
        if attempt == 5 {
            command.arg("-force");
        }
        if command.arg(point).status()?.success() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_secs(1 << attempt.min(3)));
    }
    Err(format!("hdiutil could not detach {}", point.display()).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> VolumeFacts {
        VolumeFacts {
            volume_created: 3_850_000_000,
            folder_id: 18,
            file_id: 19,
            file_created: 3_850_000_001,
        }
    }

    #[test]
    fn only_a_busy_image_is_tried_again() {
        assert!(is_busy(b"hdiutil: create failed - Resource busy\n"));
        assert!(is_busy(
            b"hdiutil: attach failed - Resource temporarily unavailable\n"
        ));
        assert!(!is_busy(
            b"hdiutil: create failed - No space left on device\n"
        ));
        assert!(!is_busy(b""));
    }

    /// A stand-in for `hdiutil` that leaves a file behind and is busy once.
    #[cfg(unix)]
    #[test]
    fn a_busy_command_runs_again_without_what_it_left() -> Result<()> {
        let home = crate::release::unpack::Directory::new()?;
        let image = home.0.join("writable.dmg");
        let script = |second: &str| {
            let mut command = Command::new("sh");
            command
                .arg("-c")
                .arg(format!(
                    "test -e \"$1\" && exit 3; echo run >> \"$1.runs\"; echo part > \"$1\"; \
                     test $(wc -l < \"$1.runs\") -gt 1 && {second}; \
                     echo 'hdiutil: create failed - Resource busy' >&2; exit 1"
                ))
                .arg("sh")
                .arg(&image);
            command
        };
        run_when_free(&mut script("exit 0"), Some(&image))?;
        assert_eq!(fs::read_to_string(&image)?, "part\n");
        let runs = home.0.join("writable.dmg.runs");
        assert_eq!(fs::read_to_string(&runs)?.lines().count(), 2);

        // Another error is reported at once.
        fs::remove_file(&image)?;
        let failed = run_when_free(&mut script("exit 4"), Some(&image)).unwrap_err();
        assert!(failed.to_string().contains("4"), "{failed}");
        assert_eq!(fs::read_to_string(&runs)?.lines().count(), 3);
        Ok(())
    }

    #[test]
    fn the_layout_fits_the_window_and_the_alias_limits() {
        assert!(VOLUME_NAME.len() <= 27);
        let mut sorted = ROOT_ENTRIES;
        sorted.sort_unstable();
        assert_eq!(sorted, ROOT_ENTRIES, "kept sorted");
        for (x, y) in [APP_POSITION, APPLICATIONS_POSITION] {
            assert!(x >= ICON_SIZE / 2 && x + ICON_SIZE / 2 <= WINDOW_SIZE.0);
            // Room below the icon for its name.
            assert!(y >= ICON_SIZE / 2 && y + ICON_SIZE / 2 + 40 <= WINDOW_SIZE.1);
        }
        assert_eq!(APP_POSITION.1, APPLICATIONS_POSITION.1);
        assert_eq!(
            APP_POSITION.0 + APPLICATIONS_POSITION.0,
            WINDOW_SIZE.0,
            "centered"
        );
    }

    #[test]
    fn the_store_lays_out_the_window_and_points_at_the_background() -> Result<()> {
        let bytes = store(&facts())?;
        assert_eq!(bytes, store(&facts())?, "deterministic");
        assert!(bytes.starts_with(b"\0\0\0\x01Bud1"));
        let contains = |needle: &[u8]| bytes.windows(needle.len()).any(|window| window == needle);
        assert!(contains(b"{{200, 300}, {640, 400}}"));
        assert!(contains(b"backgroundImageAlias"));
        assert!(contains(b"/.background/background.tiff"));
        assert!(contains(b"/Volumes/ArcForge Unsigned"));
        let utf16 =
            |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_be_bytes).collect() };
        for name in [APP, APPLICATIONS] {
            let mut record = utf16(name);
            record.extend_from_slice(b"Ilocblob");
            assert!(contains(&record), "{name}");
        }
        // Another volume's IDs give another store.
        let mut other = facts();
        other.file_id = 20;
        assert_ne!(store(&other)?, bytes);
        Ok(())
    }

    #[test]
    fn the_tree_digest_covers_names_modes_and_bytes() -> Result<()> {
        let directory = crate::release::unpack::Directory::new()?;
        let app = directory.0.join("ArcForge.app");
        fs::create_dir_all(app.join("Contents/MacOS"))?;
        fs::write(app.join("Contents/Info.plist"), b"plist")?;
        fs::write(app.join("Contents/MacOS/arcforge"), b"binary")?;
        normalize_modes(&app)?;
        let first = tree_digest(&app)?;
        assert_eq!(first, tree_digest(&app)?);
        fs::write(app.join("Contents/Info.plist"), b"plist!")?;
        let changed = tree_digest(&app)?;
        assert_ne!(changed, first);
        fs::write(app.join("Contents/Info.plist"), b"plist")?;
        assert_eq!(tree_digest(&app)?, first);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&app.join("Contents/MacOS/arcforge")), 0o755);
            assert_eq!(mode(&app.join("Contents/Info.plist")), 0o644);
            fs::set_permissions(
                app.join("Contents/Info.plist"),
                fs::Permissions::from_mode(0o755),
            )?;
            assert_ne!(tree_digest(&app)?, first);
        }
        fs::rename(
            app.join("Contents/Info.plist"),
            app.join("Contents/Info2.plist"),
        )?;
        assert_ne!(tree_digest(&app)?, first);
        assert!(tree_digest(&directory.0.join("missing")).is_err());
        fs::write(app.join("Contents/Ärger.txt"), b"x")?;
        assert!(tree_digest(&app).is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn the_volume_root_holds_exactly_the_layout_and_no_event_log() -> Result<()> {
        let directory = crate::release::unpack::Directory::new()?;
        let volume = directory.0.join("volume");
        fs::create_dir_all(volume.join(APP))?;
        fs::create_dir_all(volume.join(BACKGROUND_FOLDER))?;
        fs::create_dir_all(volume.join(FSEVENTS_FOLDER))?;
        fs::write(volume.join(STORE), b"store")?;
        fs::write(volume.join(VOLUME_ICON_FILE), b"icon")?;
        std::os::unix::fs::symlink("/Applications", volume.join(APPLICATIONS))?;
        let marker = volume.join(FSEVENTS_FOLDER).join(FSEVENTS_NO_LOG);
        fs::write(&marker, b"")?;
        check_root(&volume)?;

        // An event log fseventsd wrote on detach.
        let log = volume.join(FSEVENTS_FOLDER).join("0000000000000001");
        fs::write(&log, b"log")?;
        assert!(check_root(&volume).is_err());
        fs::remove_file(&log)?;
        fs::write(&marker, b"x")?;
        assert!(check_root(&volume).is_err());
        fs::write(&marker, b"")?;

        let stray = volume.join(".Trashes");
        fs::create_dir(&stray)?;
        assert!(check_root(&volume).is_err());
        fs::remove_dir(&stray)?;
        check_root(&volume)
    }

    /// scripts/check_macos_dmg_install.py computes the same digest; its
    /// test holds the same fixture to the same value.
    #[cfg(unix)]
    #[test]
    fn the_tree_digest_matches_the_install_check() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let directory = crate::release::unpack::Directory::new()?;
        let app = directory.0.join("ArcForge.app");
        fs::create_dir_all(app.join("Contents/MacOS"))?;
        fs::create_dir_all(app.join("Contents/Resources/licenses"))?;
        for (path, content, mode) in [
            ("Contents/Info.plist", "plist", 0o644),
            ("Contents/MacOS/arcforge", "binary", 0o755),
            ("Contents/Resources/licenses/MIT.txt", "MIT", 0o644),
            ("Contents/Resources/LICENSE", "license", 0o644),
        ] {
            fs::write(app.join(path), content)?;
            fs::set_permissions(app.join(path), fs::Permissions::from_mode(mode))?;
        }
        assert_eq!(
            tree_digest(&app)?,
            "7e86f278328055daa7267b59458863fd36d2c026b8b7e01794da7df090813a12"
        );
        Ok(())
    }
}
