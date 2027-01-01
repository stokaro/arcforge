//! The files of the Spotlight importer: the copy inside ArcForge and the one
//! the user installs in `~/Library/Spotlight`. No AppKit here.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The importer's bundle, in `Contents/PlugIns` and in `~/Library/Spotlight`.
pub(super) const NAME: &str = "ArcForgeSpotlight.mdimporter";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Problem {
    /// This copy of ArcForge carries no importer.
    NoImporter,
    /// What is installed is not ArcForge's importer.
    Conflict,
    Failed,
}

impl From<io::Error> for Problem {
    fn from(_: io::Error) -> Self {
        Self::Failed
    }
}

pub(super) struct Importer {
    pub(super) bundled: PathBuf,
    pub(super) installed: PathBuf,
}

impl Importer {
    pub(super) fn new(app: &Path, home: &Path) -> Self {
        Self {
            bundled: app.join("Contents/PlugIns").join(NAME),
            installed: home.join("Library/Spotlight").join(NAME),
        }
    }

    // Never follow a redirected Library or Spotlight folder when changing
    // this account's installation. An absent folder is safe to create.
    fn folder(&self) -> Result<&Path, Problem> {
        let folder = self.installed.parent().ok_or(Problem::Failed)?;
        for path in [folder.parent().ok_or(Problem::Failed)?, folder] {
            match fs::symlink_metadata(path) {
                Ok(metadata) if metadata.is_dir() => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => break,
                _ => return Err(Problem::Conflict),
            }
        }
        Ok(folder)
    }

    /// Keep a fingerprint of the installation while the confirmation
    /// sheet is open. An approval for one copy cannot remove its replacement.
    pub(super) fn installed_copy(&self) -> Result<Option<Reviewed>, Problem> {
        self.folder()?;
        match fs::symlink_metadata(&self.installed) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
            Ok(_) => Reviewed::read(&self.installed).map(Some),
        }
    }

    pub(super) fn install(&self) -> Result<bool, Problem> {
        self.install_if_needed(true)
    }

    /// Refresh can only replace an existing importer. An uninstall that
    /// wins the race must not cause another installation on startup.
    pub(super) fn refresh(&self) -> Result<bool, Problem> {
        self.install_if_needed(false)
    }

    fn install_if_needed(&self, allow_new: bool) -> Result<bool, Problem> {
        if !ours(&self.bundled) {
            return Err(Problem::NoImporter);
        }
        let existing = self.installed_copy()?;
        if existing.is_none() && !allow_new {
            return Ok(false);
        }
        if existing.is_some() && same_tree(&self.bundled, &self.installed)? {
            return Ok(false);
        }
        fs::create_dir_all(self.folder()?)?;
        let work = tempfile::Builder::new()
            .prefix(".arcforge-")
            .tempdir_in(self.folder()?)?;
        let staged = work.path().join(NAME);
        copy_tree(&self.bundled, &staged)?;
        if !same_tree(&self.bundled, &staged)? || existing != self.installed_copy()? {
            return Err(Problem::Conflict);
        }
        let Some(expected) = existing else {
            move_new(&staged, &self.installed)?;
            return Ok(true);
        };
        // Exchange the bundles atomically. Only delete the displaced
        // directory once we know it is the one we agreed to replace.
        let replacement = Reviewed::read(&staged)?;
        exchange(&staged, &self.installed)?;
        if Reviewed::read(&staged).as_ref() != Ok(&expected) {
            self.undo_exchange(work, &replacement);
            return Err(Problem::Conflict);
        }
        work.close()?;
        Ok(true)
    }

    fn undo_exchange(&self, work: tempfile::TempDir, replacement: &Reviewed) {
        let displaced = work.path().join(NAME);
        // A second update may have raced the rollback. Never let the
        // temporary directory delete a copy we did not put there.
        if !matches!(self.installed_copy(), Ok(Some(ref current)) if current == replacement)
            || exchange(&displaced, &self.installed).is_err()
            || Reviewed::read(&displaced).as_ref() != Ok(replacement)
        {
            let _ = work.keep();
        }
    }

    pub(super) fn remove_reviewed(&self, expected: &Reviewed) -> Result<(), Problem> {
        if self.installed_copy()?.as_ref() != Some(expected) {
            return Err(Problem::Conflict);
        }
        let work = tempfile::Builder::new()
            .prefix(".arcforge-")
            .tempdir_in(self.folder()?)?;
        let moved = work.path().join(NAME);
        move_new(&self.installed, &moved)?;
        if Reviewed::read(&moved).as_ref() != Ok(expected) {
            if move_new(&moved, &self.installed).is_err() {
                let _ = work.keep();
            }
            return Err(Problem::Conflict);
        }
        work.close()?;
        Ok(())
    }

    #[cfg(test)]
    fn remove(&self) -> Result<bool, Problem> {
        let Some(expected) = self.installed_copy()? else {
            return Ok(false);
        };
        self.remove_reviewed(&expected)?;
        Ok(true)
    }
}

fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?;
    Ok(())
}

fn exchange(left: &Path, right: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, left, CWD, right, RenameFlags::EXCHANGE)?;
    Ok(())
}

fn ours(bundle: &Path) -> bool {
    let contents = bundle.join("Contents");
    let program = contents.join("MacOS");
    let manifest = contents.join("Info.plist");
    [bundle, &contents, &program]
        .iter()
        .all(|dir| fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()))
        && fs::symlink_metadata(program.join("ArcForgeSpotlight")).is_ok_and(|m| m.is_file())
        && fs::symlink_metadata(&manifest).is_ok_and(|m| m.is_file() && m.len() <= 1024 * 1024)
        && importer_manifest(&manifest)
}

fn importer_manifest(manifest: &Path) -> bool {
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSDictionary, NSString, NSURL};

    objc2::rc::autoreleasepool(|_| {
        let Some(url) = NSURL::from_file_path(manifest) else {
            return false;
        };
        // SAFETY: The URL stays alive for the synchronous read. Property list
        // keys are strings. Check the class of each untyped value before use.
        let Ok(fields) = (unsafe {
            NSDictionary::<NSString, AnyObject>::dictionaryWithContentsOfURL_error(&url)
        }) else {
            return false;
        };
        let matches = |key: &str, expected: &str| {
            fields
                .objectForKey(&NSString::from_str(key))
                .is_some_and(|value| {
                    value
                        .downcast_ref::<NSString>()
                        .is_some_and(|s| s.to_string() == expected)
                })
        };
        matches("CFBundleIdentifier", "com.stokaro.arcforge.spotlight")
            && matches("CFBundleExecutable", "ArcForgeSpotlight")
    })
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Reviewed {
    root: (u64, u64),
    contents: BTreeMap<PathBuf, Item>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Item {
    identity: (u64, u64),
    changed: (i64, i64),
    size: u64,
}

impl Reviewed {
    fn read(path: &Path) -> Result<Self, Problem> {
        if !ours(path) {
            return Err(Problem::Conflict);
        }
        let root = fs::symlink_metadata(path)?;
        // Moving the bundle changes the root's ctime. Its contents must
        // still be exactly the reviewed set, including older resources.
        let mut reviewed = Self {
            root: (root.dev(), root.ino()),
            contents: BTreeMap::new(),
        };
        reviewed.collect(path, Path::new(""))?;
        Ok(reviewed)
    }

    fn collect(&mut self, root: &Path, relative: &Path) -> Result<(), Problem> {
        // A normal signed importer has just three files in three folders.
        if relative.components().count() > 12 {
            return Err(Problem::Conflict);
        }
        for entry in fs::read_dir(root.join(relative))? {
            let entry = entry?;
            let path = relative.join(entry.file_name());
            let item = fs::symlink_metadata(entry.path())?;
            if self.contents.len() >= 256 || !(item.is_dir() || item.is_file()) {
                return Err(Problem::Conflict);
            }
            self.contents.insert(
                path.clone(),
                Item {
                    identity: (item.dev(), item.ino()),
                    changed: (item.ctime(), item.ctime_nsec()),
                    size: item.len(),
                },
            );
            if item.is_dir() {
                self.collect(root, &path)?;
            }
        }
        Ok(())
    }
}

/// Copy a bundle of folders and regular files; a link or any other kind of
/// file is an error, since the importer has none.
pub(super) fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), &target)?;
        } else {
            return Err(io::Error::other("the importer holds a link"));
        }
    }
    Ok(())
}

/// Whether two folders hold the same names, kinds and bytes.
fn same_tree(left: &Path, right: &Path) -> io::Result<bool> {
    let names = |folder: &Path| -> io::Result<Vec<_>> {
        let mut names = fs::read_dir(folder)?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<io::Result<Vec<_>>>()?;
        names.sort();
        Ok(names)
    };
    let left_names = names(left)?;
    if left_names != names(right)? {
        return Ok(false);
    }
    for name in left_names {
        let (left, right) = (left.join(&name), right.join(&name));
        let (left_kind, right_kind) = (
            fs::symlink_metadata(&left)?.file_type(),
            fs::symlink_metadata(&right)?.file_type(),
        );
        let same = if left_kind.is_dir() && right_kind.is_dir() {
            same_tree(&left, &right)?
        } else if left_kind.is_file() && right_kind.is_file() {
            fs::metadata(&left)?.len() == fs::metadata(&right)?.len()
                && fs::read(&left)? == fs::read(&right)?
        } else {
            false
        };
        if !same {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTIFIER: &str =
        "<key>CFBundleIdentifier</key><string>com.stokaro.arcforge.spotlight</string>";

    fn bundle(at: &Path, library: &[u8], identifier: &str) {
        fs::create_dir_all(at.join("Contents/MacOS")).unwrap();
        fs::write(
            at.join("Contents/Info.plist"),
            format!(r#"<plist version="1.0"><dict>{identifier}<key>CFBundleExecutable</key><string>ArcForgeSpotlight</string></dict></plist>"#),
        )
        .unwrap();
        fs::write(at.join("Contents/MacOS/ArcForgeSpotlight"), library).unwrap();
    }

    fn setup() -> (tempfile::TempDir, Importer) {
        let root = tempfile::tempdir().unwrap();
        let importer = Importer::new(&root.path().join("ArcForge.app"), &root.path().join("home"));
        bundle(&importer.bundled, b"version 2", IDENTIFIER);
        (root, importer)
    }

    fn files(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn install_copies_the_importer_and_remove_deletes_only_it() {
        let (_root, importer) = setup();
        assert_eq!(importer.installed_copy(), Ok(None));
        assert_eq!(importer.remove(), Ok(false));
        assert_eq!(importer.install(), Ok(true));
        assert!(same_tree(&importer.bundled, &importer.installed).unwrap());
        assert_eq!(importer.install(), Ok(false));
        let folder = importer.installed.parent().unwrap();
        fs::write(folder.join("Other.mdimporter"), b"another app's").unwrap();
        assert_eq!(
            files(folder),
            ["ArcForgeSpotlight.mdimporter", "Other.mdimporter"]
        );

        assert_eq!(importer.remove(), Ok(true));
        assert_eq!(importer.installed_copy(), Ok(None));
        assert_eq!(files(folder), ["Other.mdimporter"]);
        assert!(
            importer
                .bundled
                .join("Contents/MacOS/ArcForgeSpotlight")
                .is_file()
        );
    }

    #[test]
    fn an_older_importer_is_replaced_and_a_foreign_one_is_kept() {
        let (_root, importer) = setup();
        bundle(&importer.installed, b"version 1", IDENTIFIER);
        fs::write(importer.installed.join("Contents/stale.txt"), b"old").unwrap();
        assert!(!same_tree(&importer.bundled, &importer.installed).unwrap());
        assert_eq!(importer.install(), Ok(true));
        assert!(same_tree(&importer.bundled, &importer.installed).unwrap());
        assert!(!importer.installed.join("Contents/stale.txt").exists());
        assert_eq!(
            files(importer.installed.parent().unwrap()),
            ["ArcForgeSpotlight.mdimporter"],
            "no partial or old copy is left"
        );

        fs::remove_dir_all(&importer.installed).unwrap();
        bundle(
            &importer.installed,
            b"theirs",
            "<key>CFBundleIdentifier</key><string>com.example.importer</string>",
        );
        assert_eq!(importer.installed_copy(), Err(Problem::Conflict));
        assert_eq!(importer.install(), Err(Problem::Conflict));
        assert_eq!(importer.remove(), Err(Problem::Conflict));
        assert_eq!(
            fs::read(importer.installed.join("Contents/MacOS/ArcForgeSpotlight")).unwrap(),
            b"theirs"
        );
    }

    #[test]
    fn a_foreign_manifests_comments_and_nested_keys_do_not_identify_our_bundle() {
        let (_root, importer) = setup();
        let foreign = "<key>CFBundleIdentifier</key><string>com.example.importer</string>";
        for extra in [
            format!("<!-- {IDENTIFIER} -->"),
            format!("<key>Nested</key><dict>{IDENTIFIER}</dict>"),
        ] {
            bundle(
                &importer.installed,
                b"private",
                &format!("{foreign}{extra}"),
            );
            assert_eq!(importer.refresh(), Err(Problem::Conflict));
            assert_eq!(importer.remove(), Err(Problem::Conflict));
            assert_eq!(
                fs::read(importer.installed.join("Contents/MacOS/ArcForgeSpotlight")).unwrap(),
                b"private"
            );
        }
    }

    #[test]
    fn a_matching_identifier_does_not_authorize_another_executable() {
        let (_root, importer) = setup();
        bundle(&importer.installed, b"private", IDENTIFIER);
        for value in ["<string>Another</string>", "<integer>1</integer>"] {
            fs::write(importer.installed.join("Contents/Info.plist"),
                format!(r#"<plist version="1.0"><dict>{IDENTIFIER}<key>CFBundleExecutable</key>{value}</dict></plist>"#)).unwrap();
            assert_eq!(importer.refresh(), Err(Problem::Conflict));
            assert_eq!(importer.remove(), Err(Problem::Conflict));
        }
    }

    #[test]
    fn installing_an_importer_never_claims_an_existing_work_folder() {
        let (_root, importer) = setup();
        let folder = importer.installed.parent().unwrap();
        fs::create_dir_all(folder).unwrap();
        let old = folder.join(format!(".{NAME}.{}.old", std::process::id()));
        let partial = folder.join(format!(".{NAME}.{}.partial", std::process::id()));
        fs::create_dir(&old).unwrap();
        fs::write(old.join("Notes"), b"keep").unwrap();
        fs::write(&partial, b"another task").unwrap();
        assert_eq!(importer.install(), Ok(true));
        assert_eq!(fs::read(old.join("Notes")).unwrap(), b"keep");
        assert_eq!(fs::read(partial).unwrap(), b"another task");
    }

    #[test]
    fn an_importer_in_a_redirected_spotlight_folder_is_not_ours_to_change() {
        let (root, importer) = setup();
        let other = root.path().join("another account");
        let foreign = other.join(NAME);
        bundle(&foreign, b"version 1", IDENTIFIER);
        let folder = importer.installed.parent().unwrap();
        fs::create_dir_all(folder.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&other, folder).unwrap();
        assert_eq!(importer.install(), Err(Problem::Conflict));
        assert_eq!(importer.remove(), Err(Problem::Conflict));
        assert_eq!(
            fs::read(foreign.join("Contents/MacOS/ArcForgeSpotlight")).unwrap(),
            b"version 1"
        );
    }

    #[test]
    fn a_link_to_an_importer_manifest_does_not_authorize_removal() {
        let (_root, importer) = setup();
        let contents = importer.installed.join("Contents");
        fs::create_dir_all(&contents).unwrap();
        std::os::unix::fs::symlink(
            importer.bundled.join("Contents/Info.plist"),
            contents.join("Info.plist"),
        )
        .unwrap();
        fs::write(contents.join("Notes"), b"keep").unwrap();
        assert_eq!(importer.installed_copy(), Err(Problem::Conflict));
        assert_eq!(importer.remove(), Err(Problem::Conflict));
        assert_eq!(fs::read(contents.join("Notes")).unwrap(), b"keep");
    }

    #[test]
    fn rolling_back_never_discards_a_later_installation() {
        let (_root, importer) = setup();
        importer.install().unwrap();
        let replacement = importer.installed_copy().unwrap().unwrap();
        let work = tempfile::tempdir_in(importer.folder().unwrap()).unwrap();
        let displaced = work.path().join(NAME);
        bundle(&displaced, b"intervening", IDENTIFIER);
        let binary = importer.installed.join("Contents/MacOS/ArcForgeSpotlight");
        fs::write(&binary, b"latest").unwrap();
        importer.undo_exchange(work, &replacement);
        assert_eq!(fs::read(binary).unwrap(), b"latest");
        assert_eq!(
            fs::read(displaced.join("Contents/MacOS/ArcForgeSpotlight")).unwrap(),
            b"intervening"
        );
    }

    #[test]
    fn additions_inside_a_reviewed_bundle_invalidate_the_removal() {
        let (_root, importer) = setup();
        assert_eq!(importer.install(), Ok(true));
        let reviewed = importer.installed_copy().unwrap().unwrap();
        let added = importer.installed.join("Contents/Notes.txt");
        fs::write(&added, b"private note").unwrap();
        assert_eq!(importer.remove_reviewed(&reviewed), Err(Problem::Conflict));
        assert_eq!(fs::read(added).unwrap(), b"private note");
    }

    #[test]
    fn a_replacement_between_the_removal_sheet_and_its_answer_stays_installed() {
        let (_root, importer) = setup();
        assert_eq!(importer.install(), Ok(true));
        let approved = importer.installed_copy().unwrap().unwrap();
        fs::rename(
            &importer.installed,
            importer.installed.with_extension("original"),
        )
        .unwrap();
        bundle(&importer.installed, b"other", IDENTIFIER);
        assert_eq!(importer.remove_reviewed(&approved), Err(Problem::Conflict));
        let binary = importer.installed.join("Contents/MacOS/ArcForgeSpotlight");
        assert_eq!(fs::read(&binary).unwrap(), b"other");
        let approved = importer.installed_copy().unwrap().unwrap();
        fs::rename(&binary, binary.with_extension("moved")).unwrap();
        fs::write(&binary, b"third").unwrap();
        assert_eq!(importer.remove_reviewed(&approved), Err(Problem::Conflict));
        assert_eq!(fs::read(binary).unwrap(), b"third");
    }

    #[test]
    fn refresh_updates_an_installed_copy_but_never_reinstalls_after_removal() {
        let (_root, importer) = setup();
        assert_eq!(importer.refresh(), Ok(false));
        assert!(!importer.installed.exists());
        bundle(&importer.installed, b"version 1", IDENTIFIER);
        assert_eq!(importer.refresh(), Ok(true));
        assert_eq!(importer.remove(), Ok(true));
        assert_eq!(importer.refresh(), Ok(false));
        assert!(!importer.installed.exists());
    }

    #[test]
    fn a_copy_of_arcforge_without_the_importer_installs_nothing() {
        let root = tempfile::tempdir().unwrap();
        let importer = Importer::new(&root.path().join("ArcForge.app"), &root.path().join("home"));
        assert_eq!(importer.install(), Err(Problem::NoImporter));
        assert!(!root.path().join("home/Library").exists());
    }
}
