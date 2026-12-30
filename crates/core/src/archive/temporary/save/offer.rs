//! A Mac recovery decision covers the exact set shown at startup. Keep
//! the original names until every new name has been placed and checked.
use super::*;
use std::collections::BTreeMap;

pub(super) fn changed() -> io::Error {
    io::Error::other(
        "the archive changed or became unavailable after ArcForge offered to recover it",
    )
}

pub(super) fn stamp(file: &File) -> io::Result<InputStamp> {
    InputStamp::from_file(
        file,
        &cap_std::fs::Metadata::from_just_metadata(file.metadata()?),
    )
}

fn checked(file: &File, expected: InputStamp) -> io::Result<()> {
    if !stamp(file)?.unwritten_since(&expected) {
        return Err(changed());
    }
    Ok(())
}

#[derive(Clone, Debug, Default)]
pub(super) struct SaveOffer {
    pub(super) staged: BTreeMap<OsString, InputStamp>,
    pub(super) published: BTreeMap<OsString, InputStamp>,
}

impl SaveOffer {
    pub(super) fn check_staged(&self, name: &OsStr, file: &File) -> io::Result<()> {
        checked(file, *self.staged.get(name).ok_or_else(changed)?)
    }

    pub(super) fn check(
        &self,
        stage: &StageRef,
        parent: &Dir,
        dir: &Dir,
        names: &[OsString],
    ) -> io::Result<()> {
        if names.len() != self.staged.len()
            || names.iter().any(|name| !self.staged.contains_key(name))
        {
            return Err(changed());
        }
        for part in &stage.files {
            if let Some(expected) = self.staged.get(&part.staged) {
                let held = holds(dir, &part.staged, &part.identity).ok_or_else(changed)?;
                checked(&held, *expected)?;
            } else if let Some(expected) = self.published.get(&part.published) {
                let held = holds(parent, &part.published, &part.identity).ok_or_else(changed)?;
                checked(&held, *expected)?;
            } else if published_length(parent, &part.published, &part.identity).is_some() {
                // A missing volume appeared after the incomplete set was offered.
                return Err(changed());
            }
        }
        Ok(())
    }
}

type Source<'a> = (&'a Dir, &'a OsString, bool, &'a OsString);

impl StageRef {
    pub(super) fn recover_offer(
        &self,
        parent: &Dir,
        dir: &Dir,
        limit: usize,
        (destination, folder): (&Dir, &Path),
        stem: &OsStr,
        sources: &[Source<'_>],
    ) -> io::Result<(PathBuf, Self)> {
        let mut stage = self.clone();
        let offer = stage.offer.as_mut().ok_or_else(changed)?;
        let names = Self::files_in(dir, limit.saturating_add(self.files.len()))?;
        offer.check(self, parent, dir, &names)?;
        if sources.is_empty() || sources.len() != offer.staged.len() + offer.published.len() {
            return Err(changed());
        }
        let set = (sources.len() > 1)
            .then(|| new_folder(destination, folder, stem))
            .transpose()?;
        let output = set.as_ref().map_or(destination, |(set, _)| set);
        let mut placed = Vec::new();
        let result = (|| {
            for &(source, name, owned, wanted) in sources {
                let parts = if owned {
                    &mut offer.staged
                } else {
                    &mut offer.published
                };
                let expected = parts.get_mut(name).ok_or_else(changed)?;
                // A file-only grant stages in a separate replacement directory.
                // Giving its inode another name can make the sandbox refuse
                // later opens or unlinks of the stage. Use the same checked
                // copy as a recovery across volumes in this case.
                placed.push(place(
                    source,
                    name,
                    open_regular(source, name)?,
                    expected,
                    output,
                    wanted,
                    self.home.is_none(),
                )?);
            }
            offer.check(self, parent, dir, &names)?;
            if placed.iter().any(|file| !file.present(output)) {
                return Err(changed());
            }
            Ok(())
        })();
        if let Err(error) = result {
            for file in placed {
                if file.present(output) {
                    let _ = output.remove_file(file.name);
                }
            }
            if let Some((set, path)) = &set
                && let Some(name) = path.file_name()
                && let Ok(current) = destination.open_dir_nofollow(name)
                && dir_identity(&current)
                    .is_ok_and(|id| dir_identity(set).is_ok_and(|ours| ours == id))
            {
                let _ = destination.remove_dir(name);
            }
            return Err(error);
        }
        let path = set.map_or_else(|| folder.join(&placed[0].name), |(_, path)| path);
        Ok((path, stage))
    }
}

/// Keep receipts, not one open descriptor per part of a large set.
pub(in crate::archive::temporary) struct Placed {
    pub(in crate::archive::temporary) name: OsString,
    identity: String,
    stamp: InputStamp,
}

impl Placed {
    /// An editor can still write through a link. Give the user a separate,
    /// verified file and leave the working name in place until the entire
    /// group has been checked again.
    pub(in crate::archive::temporary) fn editor_copy(
        source: &Dir,
        path: &Path,
        version: &super::super::copy::Written,
        output: &Dir,
    ) -> io::Result<Self> {
        let held = super::super::copy::open_regular_at(source, path)?;
        let mut expected = stamp(&held)?;
        super::super::copy::macos::check_version(source, path, version)?;
        let name = path.file_name().ok_or_else(changed)?;
        place(
            source,
            path.as_os_str(),
            held,
            &mut expected,
            output,
            name,
            false,
        )
    }

    pub(in crate::archive::temporary) fn present(&self, folder: &Dir) -> bool {
        holds(folder, &self.name, &self.identity)
            .is_some_and(|file| checked(&file, self.stamp).is_ok())
    }
}

#[cfg(test)]
thread_local! {
    static EDIT_OUTPUT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn place(
    source: &Dir,
    name: &OsStr,
    mut held: File,
    expected: &mut InputStamp,
    output: &Dir,
    wanted: &OsStr,
    allow_link: bool,
) -> io::Result<Placed> {
    checked(&held, *expected)?;
    let id = file_identity(&held)?;
    for attempt in 0..100 {
        let candidate = candidate_name(wanted, attempt, Naming::Recovered);
        if allow_link {
            match source.hard_link(name, output, &candidate) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Ok(()) => {
                    // A link itself updates ctime. Verify that both names still
                    // address this open file and keep its new stamp for cleanup.
                    let linked = holds(output, &candidate, &id).ok_or_else(changed)?;
                    let after = stamp(&linked)?;
                    if after != *expected || after.written != expected.written {
                        return Err(changed());
                    }
                    *expected = after;
                    return Ok(Placed {
                        name: candidate,
                        identity: id,
                        stamp: after,
                    });
                }
                Err(_) => {}
            }
        }
        use cap_std::fs::OpenOptionsExt as _;
        use std::io::Read as _;
        let length = held.metadata()?.len();
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true).mode(0o600);
        let mut file = match output.open_with(&candidate, &options) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            result => result?.into_std(),
        };
        crate::archive::provider::copy_download_mark(
            &held,
            Path::new(name),
            &file,
            Path::new(&candidate),
        )?;
        let bytes = io::copy(&mut (&mut held).take(length), &mut file)?;
        crate::durable::sync_all(&file)?;
        #[cfg(test)]
        if EDIT_OUTPUT.take() {
            output.write(&candidate, b"another app")?;
        }
        // Once visible, even the same inode can contain a user's edits.
        // Without a verified receipt we cannot safely unlink this name.
        let receipt = verify_copy(&mut held, *expected, &mut file, bytes)?;
        let identity = file_identity(&file)?;
        return Ok(Placed {
            name: candidate,
            identity,
            stamp: receipt,
        });
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "every free name for the archive is taken",
    ))
}

/// A free destination is visible while we write it. Read it back before
/// accepting its stamp as evidence that the checked stage can be removed.
fn verify_copy(
    source: &mut File,
    expected: InputStamp,
    output: &mut File,
    bytes: u64,
) -> io::Result<InputStamp> {
    use std::io::{Read as _, Seek as _};
    checked(source, expected)?;
    let receipt = stamp(output)?;
    if source.metadata()?.len() != bytes || output.metadata()?.len() != bytes {
        return Err(changed());
    }
    source.rewind()?;
    output.rewind()?;
    let mut original = vec![0_u8; 64 * 1024];
    let mut copy = vec![0_u8; original.len()];
    let mut remaining = bytes;
    while remaining != 0 {
        let chunk = remaining.min(original.len() as u64) as usize;
        source.read_exact(&mut original[..chunk])?;
        output.read_exact(&mut copy[..chunk])?;
        if original[..chunk] != copy[..chunk] {
            return Err(changed());
        }
        remaining -= chunk as u64;
    }
    checked(source, expected)?;
    checked(output, receipt)?;
    Ok(receipt)
}

#[test]
fn a_visible_file_edited_before_recovery_readback_is_kept() {
    let root = std::env::temp_dir().join(format!("arcforge-output-check-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let dir = Dir::open_ambient_dir(&root, ambient_authority()).unwrap();
    let name = OsStr::new("source");
    dir.write(name, b"archive").unwrap();
    let held = open_regular(&dir, name).unwrap();
    let mut expected = stamp(&held).unwrap();
    EDIT_OUTPUT.set(true);
    let result = place(
        &dir,
        name,
        held,
        &mut expected,
        &dir,
        OsStr::new("output"),
        false,
    );
    let bytes = dir.read("output");
    assert_eq!(dir.read(name).unwrap(), b"archive");
    std::fs::remove_dir_all(root).unwrap();
    assert!(result.is_err());
    assert_eq!(bytes.unwrap(), b"another app");
}

#[test]
fn a_short_or_modified_recovered_file_cannot_authorize_stage_cleanup() {
    let path = std::env::temp_dir().join(format!("arcforge-grant-check-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let source = path.join("stage");
    let output = path.join("copy");
    std::fs::write(&source, b"reviewed").unwrap();
    let mut held = File::open(&source).unwrap();
    let expected = stamp(&held).unwrap();
    let mut accepted = Vec::new();
    for (bytes, count) in [
        (b"review".as_slice(), 8),
        (b"reviewED", 8),
        (b"reviewed", 4),
        (b"reviewed", 8),
    ] {
        std::fs::write(&output, bytes).unwrap();
        let mut file = File::open(&output).unwrap();
        accepted.push(verify_copy(&mut held, expected, &mut file, count).is_ok());
    }
    assert_eq!(std::fs::read(&source).unwrap(), b"reviewed");
    std::fs::remove_dir_all(path).unwrap();
    assert_eq!(accepted, [false, false, false, true]);
}

#[test]
fn a_file_grant_recovery_is_independent_of_the_private_stage() {
    let path = std::env::temp_dir().join(format!("arcforge-grant-offer-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let root = Dir::open_ambient_dir(&path, ambient_authority()).unwrap();
    root.create_dir_all("private/stage").unwrap();
    root.create_dir("output").unwrap();
    let source = root.open_dir("private/stage").unwrap();
    let output = root.open_dir("output").unwrap();
    let name = OsString::from("archive.zip");
    source.write(&name, b"reviewed").unwrap();
    let mark = "com.apple.quarantine";
    let value = b"0081;00000000;ArcForge test;";
    rustix::fs::setxattr(
        path.join("private/stage").join(&name),
        mark,
        value,
        rustix::fs::XattrFlags::empty(),
    )
    .unwrap();
    let held = open_regular(&source, &name).unwrap();
    let identity = file_identity(&held).unwrap();
    let mut offer = SaveOffer::default();
    offer.staged.insert(name.clone(), stamp(&held).unwrap());
    let stage = StageRef {
        folder: path.clone(),
        home: Some(path.join("private")),
        name: "stage".into(),
        identity: dir_identity(&source).unwrap(),
        files: vec![StagedFile {
            staged: name.clone(),
            published: name.clone(),
            identity: identity.clone(),
        }],
        offer: Some(Box::new(offer)),
    };
    let (recovered, _) = stage
        .recover_offer(
            &root,
            &source,
            4,
            (&output, &path.join("output")),
            OsStr::new("archive"),
            &[(&source, &name, true, &name)],
        )
        .unwrap();
    assert_eq!(std::fs::read(&recovered).unwrap(), b"reviewed");
    let mut buffer = [0; 64];
    let length = rustix::fs::getxattr(&recovered, mark, &mut buffer[..]).unwrap();
    assert_eq!(&buffer[..length], value);
    let rescued = std::fs::File::open(&recovered).unwrap();
    let recovered_id = file_identity(&rescued).unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    let mode = rescued.metadata().unwrap().permissions().mode();
    std::fs::remove_dir_all(path).unwrap();
    assert_eq!(mode & 0o077, 0);
    assert_ne!(recovered_id, identity);
}

#[test]
fn a_different_second_volume_rolls_back_the_first_without_unlinking_the_stage() {
    let path = std::env::temp_dir().join(format!("arcforge-offer-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let root = Dir::open_ambient_dir(&path, ambient_authority()).unwrap();
    for dir in ["original", "other", "output"] {
        root.create_dir(dir).unwrap();
    }
    let source = root.open_dir("original").unwrap();
    let other = root.open_dir("other").unwrap();
    let output = root.open_dir("output").unwrap();
    let mut offer = SaveOffer::default();
    let mut files = Vec::new();
    for name in ["one", "two"] {
        source.write(name, b"reviewed").unwrap();
        let held = open_regular(&source, name.as_ref()).unwrap();
        offer.staged.insert(name.into(), stamp(&held).unwrap());
        files.push(StagedFile {
            staged: name.into(),
            published: name.into(),
            identity: file_identity(&held).unwrap(),
        });
    }
    let stage = StageRef {
        folder: path.clone(),
        home: None,
        name: "original".into(),
        identity: dir_identity(&source).unwrap(),
        files,
        offer: Some(Box::new(offer)),
    };
    other.write("two", b"unrelated").unwrap();
    let one = OsString::from("one");
    let two = OsString::from("two");
    // Supply the view a worker would see if the second name were
    // replaced while it copied the first, without a timing dependency.
    let result = stage.recover_offer(
        &root,
        &source,
        4,
        (&output, &path.join("output")),
        OsStr::new("set"),
        &[(&source, &one, true, &one), (&other, &two, true, &two)],
    );
    assert!(result.is_err());
    assert!(output.entries().unwrap().next().is_none());
    assert_eq!(source.read("one").unwrap(), b"reviewed");
    assert_eq!(source.read("two").unwrap(), b"reviewed");
    assert_eq!(other.read("two").unwrap(), b"unrelated");
    std::fs::remove_dir_all(path).unwrap();
}
