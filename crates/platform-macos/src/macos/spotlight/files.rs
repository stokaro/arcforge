//! The files of the Spotlight importer: the copy inside ArcForge and the one
//! the user installs in `~/Library/Spotlight`. No AppKit here.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The importer's bundle, in `Contents/PlugIns` and in `~/Library/Spotlight`.
pub(super) const NAME: &str = "ArcForgeSpotlight.mdimporter";
/// The line of its Info.plist that makes a bundle ArcForge's importer, as
/// `xtask/src/package/spotlight.rs` writes it.
const IDENTIFIER: &str =
    "<key>CFBundleIdentifier</key><string>com.stokaro.arcforge.spotlight</string>";

#[derive(Debug, PartialEq, Eq)]
pub(super) enum State {
    Missing,
    /// The same files as the importer inside this copy of ArcForge.
    Current,
    /// ArcForge's importer, from another version.
    Outdated,
    /// Something else with the importer's name.
    Other,
}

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

    pub(super) fn state(&self) -> Result<State, Problem> {
        match fs::symlink_metadata(&self.installed) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(State::Missing),
            Err(error) => return Err(error.into()),
            Ok(metadata) if !metadata.is_dir() => return Ok(State::Other),
            Ok(_) => {}
        }
        if !ours(&self.installed) {
            return Ok(State::Other);
        }
        Ok(if same_tree(&self.bundled, &self.installed)? {
            State::Current
        } else {
            State::Outdated
        })
    }

    /// Copy the importer into `~/Library/Spotlight`, replacing an older
    /// one of ArcForge's. Returns whether anything changed.
    pub(super) fn install(&self) -> Result<bool, Problem> {
        if !ours(&self.bundled) {
            return Err(Problem::NoImporter);
        }
        let state = self.state()?;
        match state {
            State::Current => return Ok(false),
            State::Other => return Err(Problem::Conflict),
            State::Missing | State::Outdated => {}
        }
        let folder = self.installed.parent().ok_or(Problem::Failed)?;
        fs::create_dir_all(folder)?;
        let partial = folder.join(format!(".{NAME}.{}.partial", std::process::id()));
        let replaced = folder.join(format!(".{NAME}.{}.old", std::process::id()));
        remove_if_present(&partial)?;
        remove_if_present(&replaced)?;
        let copied = copy_tree(&self.bundled, &partial).and_then(|()| {
            if state == State::Outdated {
                fs::rename(&self.installed, &replaced)?;
            }
            fs::rename(&partial, &self.installed)
        });
        if let Err(error) = copied {
            let _ = remove_if_present(&partial);
            if state == State::Outdated && !self.installed.exists() {
                // Put the old importer back, so that a failed update leaves
                // what was there.
                let _ = fs::rename(&replaced, &self.installed);
            }
            return Err(error.into());
        }
        remove_if_present(&replaced)?;
        Ok(true)
    }

    /// Remove ArcForge's importer. Returns whether one was there.
    pub(super) fn remove(&self) -> Result<bool, Problem> {
        match self.state()? {
            State::Missing => Ok(false),
            State::Other => Err(Problem::Conflict),
            State::Current | State::Outdated => {
                fs::remove_dir_all(&self.installed)?;
                Ok(true)
            }
        }
    }
}

fn ours(bundle: &Path) -> bool {
    fs::read_to_string(bundle.join("Contents/Info.plist"))
        .is_ok_and(|plist| plist.contains(IDENTIFIER))
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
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

    fn bundle(at: &Path, library: &[u8], identifier: &str) {
        fs::create_dir_all(at.join("Contents/MacOS")).unwrap();
        fs::write(
            at.join("Contents/Info.plist"),
            format!("<plist><dict>{identifier}</dict></plist>"),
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
        assert_eq!(importer.state(), Ok(State::Missing));
        assert_eq!(importer.remove(), Ok(false));
        assert_eq!(importer.install(), Ok(true));
        assert_eq!(importer.state(), Ok(State::Current));
        assert_eq!(importer.install(), Ok(false));
        let folder = importer.installed.parent().unwrap();
        fs::write(folder.join("Other.mdimporter"), b"another app's").unwrap();
        assert_eq!(
            files(folder),
            ["ArcForgeSpotlight.mdimporter", "Other.mdimporter"]
        );

        assert_eq!(importer.remove(), Ok(true));
        assert_eq!(importer.state(), Ok(State::Missing));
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
        assert_eq!(importer.state(), Ok(State::Outdated));
        assert_eq!(importer.install(), Ok(true));
        assert_eq!(importer.state(), Ok(State::Current));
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
        assert_eq!(importer.state(), Ok(State::Other));
        assert_eq!(importer.install(), Err(Problem::Conflict));
        assert_eq!(importer.remove(), Err(Problem::Conflict));
        assert_eq!(
            fs::read(importer.installed.join("Contents/MacOS/ArcForgeSpotlight")).unwrap(),
            b"theirs"
        );
    }

    #[test]
    fn a_copy_of_arcforge_without_the_importer_installs_nothing() {
        let root = tempfile::tempdir().unwrap();
        let importer = Importer::new(&root.path().join("ArcForge.app"), &root.path().join("home"));
        assert_eq!(importer.install(), Err(Problem::NoImporter));
        assert!(!root.path().join("home/Library").exists());
    }
}
