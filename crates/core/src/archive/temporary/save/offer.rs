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
                placed.push(place(source, name, expected, output, wanted)?);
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
struct Placed {
    name: OsString,
    identity: String,
    stamp: InputStamp,
}

impl Placed {
    fn present(&self, folder: &Dir) -> bool {
        holds(folder, &self.name, &self.identity)
            .is_some_and(|file| checked(&file, self.stamp).is_ok())
    }
}

fn place(
    source: &Dir,
    name: &OsStr,
    expected: &mut InputStamp,
    output: &Dir,
    wanted: &OsStr,
) -> io::Result<Placed> {
    let mut held = open_regular(source, name)?;
    checked(&held, *expected)?;
    let id = file_identity(&held)?;
    for attempt in 0..100 {
        let candidate = candidate_name(wanted, attempt, Naming::Recovered);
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
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        let mut file = match output.open_with(&candidate, &options) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            result => result?.into_std(),
        };
        let identity = file_identity(&file)?;
        let copied = io::copy(&mut held, &mut file)
            .and_then(|_| crate::durable::sync_all(&file))
            .and_then(|_| checked(&held, *expected));
        if let Err(error) = copied {
            if holds(output, &candidate, &identity).is_some() {
                let _ = output.remove_file(&candidate);
            }
            return Err(error);
        }
        return Ok(Placed {
            name: candidate,
            identity,
            stamp: stamp(&file)?,
        });
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "every free name for the archive is taken",
    ))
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
