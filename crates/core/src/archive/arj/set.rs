//! Archives in volumes (#1050): how the files of a set are named, which of
//! them belong together, and how the parts of a file are joined. Each volume
//! is an ARJ archive of its own, which says that another one follows and not
//! which: only a file that goes on from one volume to the next shows that
//! two belong together.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::listing::{File, Listed, Opening, plain};
use crate::archive::ArchiveError;
use crate::archive::source::{Beside, ReadSource, SidecarKind};

/// The names have no more than three digits.
const MAX_VOLUMES: u32 = 1000;

/// How the files of a set are named: `name.arj`, `name.a01` to `name.a99`,
/// then `name.100`. A set that starts with a program has `name.exe` and
/// `name.e01`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct SetName {
    stem: String,
    upper: bool,
    program: bool,
}

impl SetName {
    /// The names of the set that the file `name` is in, and the number of
    /// this file, which counts from 0.
    pub fn parse(name: &str) -> Option<(Self, u32)> {
        let (stem, extension) = name.rsplit_once('.')?;
        let lower = extension.to_ascii_lowercase();
        let number = |digits: &str, length: usize| {
            (digits.len() == length && digits.bytes().all(|byte| byte.is_ascii_digit()))
                .then(|| digits.parse::<u32>().ok())
                .flatten()
        };
        let (program, number) = match lower.as_str() {
            "arj" => (false, 0),
            "exe" => (true, 0),
            _ => {
                if let Some(number) = number(&lower, 3).filter(|&number| number > 99) {
                    // Nothing in the name is left to say what the first
                    // file is.
                    (false, number)
                } else {
                    let letter = lower.chars().next().filter(|c| matches!(c, 'a' | 'e'))?;
                    let number = number(&lower[1..], 2).filter(|&number| number > 0)?;
                    (letter == 'e', number)
                }
            }
        };
        let name = Self {
            stem: stem.to_owned(),
            upper: extension.starts_with(|c: char| c.is_ascii_uppercase()),
            program,
        };
        Some((name, number))
    }

    pub fn volume(&self, number: u32) -> String {
        let extension = match (number, self.program) {
            (0, false) => "arj".into(),
            (0, true) => "exe".into(),
            (1..=99, false) => format!("a{number:02}"),
            (1..=99, true) => format!("e{number:02}"),
            _ => number.to_string(),
        };
        let extension = if self.upper {
            extension.to_ascii_uppercase()
        } else {
            extension
        };
        format!("{}.{extension}", self.stem)
    }

    /// The numbers of the volumes that are there. The files beside a volume
    /// that is named by its number alone say how the set starts.
    fn found(
        &mut self,
        number: u32,
        beside: &mut Beside<'_>,
    ) -> Result<BTreeSet<u32>, ArchiveError> {
        let files: Vec<(bool, u32)> = beside
            .names_here()?
            .into_iter()
            .filter_map(Self::parse)
            .filter(|(name, _)| name.stem.eq_ignore_ascii_case(&self.stem))
            .map(|(name, number)| (name.program, number))
            .collect();
        if number > 99 {
            let programs = |program| {
                let numbered = files.iter().filter(|(_, number)| (1..=99).contains(number));
                numbered.filter(|(of, _)| *of == program).count()
            };
            self.program = programs(true) > programs(false);
        }
        Ok(files
            .into_iter()
            .filter(|&(program, number)| number > 99 || program == self.program)
            .map(|(_, number)| number)
            .collect())
    }
}

/// The set that the file `name` is a volume of, and its number. `None` for
/// an archive in one file.
pub(super) fn place(name: &str, listed: &Listed) -> Option<(SetName, u32)> {
    let written = plain(&listed.main.name);
    let written = SetName::parse(written.rsplit(['/', '\\']).next().unwrap_or_default());
    let named = SetName::parse(name);
    if listed.more()
        || listed
            .files
            .iter()
            .any(|file| file.goes_on() || file.continues())
    {
        return Some(named.or(written).unwrap_or_else(|| {
            let name = SetName {
                stem: name.to_owned(),
                upper: false,
                program: false,
            };
            (name, 0)
        }));
    }
    // The last volume says so only when it starts with the rest of a file.
    // Then its names tell: that of the file, and the one ARJ wrote in it.
    named.filter(|(_, number)| *number > 0 && written.is_some_and(|(_, number)| number > 0))
}

/// Why a volume is not read.
#[derive(Clone, Debug, Eq, PartialEq)]
enum Problem {
    Missing,
    /// It cannot be opened.
    Refused(String),
    /// It is not of this set.
    Wrong(String),
    /// No other file can be looked for.
    Alone,
}

/// The set a volume is in: its names, and which of its files are not read.
struct Names {
    set: SetName,
    /// The name of the file that was opened, and its number.
    selected: (String, u32),
    problems: BTreeMap<u32, Problem>,
}

impl Names {
    fn file(&self, number: u32) -> String {
        if number == self.selected.1 {
            self.selected.0.clone()
        } else {
            self.set.volume(number)
        }
    }

    /// Volume `number` for the reason why a file is not read.
    fn describe(&self, number: u32) -> String {
        let file = self.file(number);
        match self.problems.get(&number) {
            Some(Problem::Missing) => format!("“{file}”, which is missing"),
            Some(Problem::Refused(_)) => format!("“{file}”, which cannot be read"),
            Some(Problem::Wrong(_)) => format!("“{file}”, which is not of this set"),
            Some(Problem::Alone) => "another volume, which is not read here".into(),
            None => format!("“{file}”, which does not have it"),
        }
    }

    fn warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        let mut missing: Vec<(u32, u32)> = Vec::new();
        for (&number, problem) in &self.problems {
            let file = self.file(number);
            match problem {
                Problem::Missing => match missing.last_mut() {
                    Some((_, last)) if *last + 1 == number => *last = number,
                    _ => missing.push((number, number)),
                },
                Problem::Refused(reason) => {
                    warnings.push(format!("“{file}” is not read: {reason}."));
                }
                Problem::Wrong(reason) => {
                    warnings.push(format!("“{file}” is not a volume of this set: {reason}."));
                }
                Problem::Alone => {}
            }
        }
        for (first, last) in missing {
            let (from, to) = (self.file(first), self.file(last));
            warnings.push(match last - first {
                0 => format!("“{from}” is missing."),
                1 => format!("“{from}” and “{to}” are missing."),
                _ => format!("“{from}” to “{to}” are missing."),
            });
        }
        let alone = self.problems.values().any(|p| *p == Problem::Alone);
        if alone {
            warnings.push("This is one volume of a set, and the others are not read here.".into());
        }
        if !warnings.is_empty() {
            warnings.push(
                "Files in a volume that is not read are not listed, and a file that is split between it and another volume cannot be read."
                    .into(),
            );
        }
        warnings
    }
}

type Volume = (Listed, Arc<dyn ReadSource>);

/// The volumes of a set that were read, by their numbers.
pub(super) struct Set {
    names: Names,
    volumes: BTreeMap<u32, Volume>,
    /// The error that asks for the first volume that is missing.
    missing: Option<ArchiveError>,
}

/// Whether `next` can be the volume after `before`, or why not.
fn follows(before: &Listed, next: &Listed) -> Result<(), String> {
    let ends = before.files.last().filter(|file| file.goes_on());
    let starts = next.files.first().filter(|file| file.continues());
    match (ends, starts) {
        (None, None) => Ok(()),
        (Some(ends), Some(starts)) if ends.goes_on_in(starts) => Ok(()),
        // The rest of a damaged list is not known.
        (None, Some(_)) if before.damage.is_some() => Ok(()),
        (Some(_), None) if next.damage.is_some() && next.files.is_empty() => Ok(()),
        (Some(ends), _) => Err(format!("“{}” does not go on in it", ends.shown())),
        (None, Some(starts)) => Err(format!(
            "“{}” does not start in the volume before it",
            starts.shown()
        )),
    }
}

impl Set {
    /// Read the volumes before and after the file that was opened.
    pub fn read(
        (mut set, number): (SetName, u32),
        file: &str,
        listed: Listed,
        source: Arc<dyn ReadSource>,
        beside: &mut Beside<'_>,
        opening: &mut Opening<'_>,
    ) -> Result<Self, ArchiveError> {
        let found = set.found(number, beside)?;
        let mut set = Self {
            names: Names {
                set,
                selected: (file.to_owned(), number),
                problems: BTreeMap::new(),
            },
            volumes: BTreeMap::new(),
            missing: None,
        };
        let more = listed.more();
        set.volumes.insert(number, (listed, source));
        if matches!(beside, Beside::Alone) {
            let before = number.checked_sub(1);
            let after = more.then_some(number + 1);
            for other in before.into_iter().chain(after) {
                set.names.problems.insert(other, Problem::Alone);
            }
            return Ok(set);
        }
        opening.volumes = Some(found.len() as u64);
        for before in (0..number).rev() {
            set.load(before, &found, beside, opening)?;
        }
        let mut last = number;
        // A volume that was not read does not say whether it is the last.
        while last + 1 < MAX_VOLUMES
            && match set.volumes.get(&last) {
                Some((listed, _)) => listed.more(),
                None => found.range(last + 1..).next().is_some(),
            }
        {
            last += 1;
            set.load(last, &found, beside, opening)?;
        }
        Ok(set)
    }

    /// Read volume `number`, or record why it is not read.
    fn load(
        &mut self,
        number: u32,
        found: &BTreeSet<u32>,
        beside: &mut Beside<'_>,
        opening: &mut Opening<'_>,
    ) -> Result<(), ArchiveError> {
        opening.cancel.check()?;
        let problem = match self.try_load(number, found, beside, opening)? {
            Ok(volume) => {
                self.volumes.insert(number, volume);
                return Ok(());
            }
            Err(problem) => problem,
        };
        self.names.problems.insert(number, problem);
        Ok(())
    }

    fn try_load(
        &mut self,
        number: u32,
        found: &BTreeSet<u32>,
        beside: &mut Beside<'_>,
        opening: &mut Opening<'_>,
    ) -> Result<Result<Volume, Problem>, ArchiveError> {
        // Only the first missing volume is looked for by its name, to say
        // where it was not found.
        if !found.contains(&number) && self.missing.is_some() {
            return Ok(Err(Problem::Missing));
        }
        let kind = SidecarKind::Volume {
            index: number.into(),
        };
        let source = match beside.open(kind, &[self.names.set.volume(number)]) {
            Ok(source) => source,
            Err(error @ ArchiveError::MissingSidecar { .. }) => {
                self.missing.get_or_insert(error);
                return Ok(Err(Problem::Missing));
            }
            Err(ArchiveError::SidecarDenied { reason, .. }) => {
                return Ok(Err(Problem::Refused(reason)));
            }
            Err(error) => return Err(error),
        };
        let source = if number == 0 && self.names.set.program {
            opening.first(source)?
        } else {
            source
        };
        let listed = match opening.list(&source) {
            Ok(listed) => listed,
            Err(ArchiveError::InvalidArchive(problem) | ArchiveError::Unsupported(problem)) => {
                return Ok(Err(Problem::Wrong(problem)));
            }
            Err(error) => return Err(error),
        };
        let neighbor = |number: Option<u32>| Some(&self.volumes.get(&number?)?.0);
        let fits = match (neighbor(number.checked_sub(1)), neighbor(Some(number + 1))) {
            (_, Some(_)) if !listed.more() => Err("it says that it is the last volume".into()),
            (_, Some(next)) => follows(&listed, next),
            (Some(before), None) => follows(before, &listed),
            (None, None) => Ok(()),
        };
        Ok(match fits {
            Ok(()) => Ok((listed, source)),
            Err(problem) => Err(Problem::Wrong(problem)),
        })
    }

    /// Join the parts of split files, in the order of the volumes.
    pub fn join(self) -> Result<Joined, ArchiveError> {
        let Self {
            names,
            volumes,
            missing,
        } = self;
        let mut joined = Joined {
            files: Vec::new(),
            volumes: Vec::with_capacity(volumes.len()),
            sources: Vec::with_capacity(volumes.len()),
            warnings: names.warnings(),
            missing,
        };
        let mut start = 0_u64;
        // The file that the volume before did not end, if it did not.
        let mut open: Option<(u32, usize)> = None;
        for (number, (mut listed, source)) in volumes {
            let name = names.file(number);
            for (at, mut file) in std::mem::take(&mut listed.files).into_iter().enumerate() {
                file.move_to(start, &name);
                let goes_on = file.goes_on();
                let whole = open
                    .take()
                    .filter(|&(before, whole)| {
                        at == 0 && before + 1 == number && joined.files[whole].goes_on_in(&file)
                    })
                    .map(|(_, whole)| whole);
                let at = match whole {
                    Some(whole) => {
                        joined.files[whole].append(file);
                        whole
                    }
                    None => {
                        if file.continues() {
                            let before = number.checked_sub(1).map_or_else(
                                || "an earlier volume".into(),
                                |before| names.describe(before),
                            );
                            file.start_missing =
                                Some(format!("the start of the file is in {before}"));
                        }
                        joined.files.push(file);
                        joined.files.len() - 1
                    }
                };
                // The next part takes this back.
                if goes_on {
                    let next = names.describe(number + 1);
                    joined.files[at].end_missing = Some(format!("the file goes on in {next}"));
                    open = Some((number, at));
                }
            }
            start = start.checked_add(source.len()).ok_or_else(|| {
                ArchiveError::LimitExceeded("a set of more than 2^64 bytes".into())
            })?;
            joined.volumes.push((name, listed));
            joined.sources.push(source);
        }
        Ok(joined)
    }
}

/// The files of a set, and what its volumes say.
pub(super) struct Joined {
    pub files: Vec<File>,
    /// The name of each volume, and what it says without its files.
    pub volumes: Vec<(String, Listed)>,
    /// The volumes one after another, as the files count on.
    pub sources: Vec<Arc<dyn ReadSource>>,
    pub warnings: Vec<String>,
    pub missing: Option<ArchiveError>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_of_a_set_count_as_arj_does() {
        for (name, number, first, second) in [
            ("set.arj", 0, "set.arj", "set.a01"),
            ("set.a01", 1, "set.arj", "set.a01"),
            ("My set.v2.A99", 99, "My set.v2.ARJ", "My set.v2.A01"),
            ("set.100", 100, "set.arj", "set.a01"),
            ("set.exe", 0, "set.exe", "set.e01"),
            ("set.e02", 2, "set.exe", "set.e01"),
        ] {
            let (set, found) = SetName::parse(name).unwrap();
            assert_eq!(found, number, "{name}");
            assert_eq!(set.volume(0), first);
            assert_eq!(set.volume(1), second);
            assert_eq!(set.volume(number), name);
        }
        for name in [
            "set", "set.a00", "set.a1", "set.a001", "set.099", "set.zip", "set.b01", "set.aé1",
            "set.1000", "set.",
        ] {
            assert_eq!(SetName::parse(name), None, "{name}");
        }
        let (set, _) = SetName::parse("a.arj").unwrap();
        assert_eq!(set.volume(99), "a.a99");
        assert_eq!(set.volume(100), "a.100");
    }
}
