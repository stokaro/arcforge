//! Archives in volumes (#1050): how the files of a set are named, which of
//! them belong together, and how the parts of a file are joined. Each volume
//! of ARJ and ACE is an archive of its own, which says that another one
//! follows and not which: only a file that goes on from one volume to the
//! next shows that two belong together.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::archive::source::{Beside, ReadSource, SidecarKind};
use crate::archive::{ArchiveError, CancellationToken};

/// How a format names the files of a set: the first by its extension, then
/// with a letter and two digits, and then with three digits. A set that
/// starts with a program has `name.exe` as its first file.
#[derive(Debug, Eq, PartialEq)]
pub(in crate::archive) struct Scheme {
    /// The extension of the first file.
    pub archive: &'static str,
    pub letter: char,
    /// The letter of a set that starts with a program.
    pub program_letter: char,
    /// The digits of the second file.
    pub second: u32,
}

impl Scheme {
    /// What the digits of volume `number` are.
    fn digits(&self, number: u32) -> u32 {
        number + self.second - 1
    }

    fn number(&self, digits: u32) -> u32 {
        digits + 1 - self.second
    }

    /// The names have no more than three digits.
    fn volumes(&self) -> u32 {
        self.number(1000)
    }
}

/// The names of one set.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::archive) struct SetName {
    scheme: &'static Scheme,
    stem: String,
    upper: bool,
    program: bool,
}

impl SetName {
    /// The names of the set that the file `name` is in, and the number of
    /// this file, which counts from 0.
    pub fn parse(scheme: &'static Scheme, name: &str) -> Option<(Self, u32)> {
        let (stem, extension) = name.rsplit_once('.')?;
        let lower = extension.to_ascii_lowercase();
        let digits = |digits: &str, length: usize| {
            (digits.len() == length && digits.bytes().all(|byte| byte.is_ascii_digit()))
                .then(|| digits.parse::<u32>().ok())
                .flatten()
        };
        let (program, number) = if lower == scheme.archive {
            (false, 0)
        } else if lower == "exe" {
            (true, 0)
        } else if let Some(digits) = digits(&lower, 3).filter(|&digits| digits > 99) {
            // Nothing in the name is left to say what the first file is.
            (false, scheme.number(digits))
        } else {
            let letter = lower.chars().next()?;
            if letter != scheme.letter && letter != scheme.program_letter {
                return None;
            }
            let digits = digits(&lower[1..], 2).filter(|&digits| digits >= scheme.second)?;
            (letter != scheme.letter, scheme.number(digits))
        };
        let name = Self {
            scheme,
            stem: stem.to_owned(),
            upper: extension.starts_with(|c: char| c.is_ascii_uppercase()),
            program,
        };
        Some((name, number))
    }

    /// The set of a file that has another name.
    pub fn of_other(scheme: &'static Scheme, name: &str) -> Self {
        Self {
            scheme,
            stem: name.to_owned(),
            upper: false,
            program: false,
        }
    }

    pub fn volume(&self, number: u32) -> String {
        let extension = match (number, self.program) {
            (0, false) => self.scheme.archive.into(),
            (0, true) => "exe".into(),
            _ => match (self.scheme.digits(number), self.program) {
                (digits @ 0..100, false) => format!("{}{digits:02}", self.scheme.letter),
                (digits @ 0..100, true) => format!("{}{digits:02}", self.scheme.program_letter),
                (digits, _) => digits.to_string(),
            },
        };
        let extension = if self.upper {
            extension.to_ascii_uppercase()
        } else {
            extension
        };
        format!("{}.{extension}", self.stem)
    }

    /// The numbers of the volumes that are there. The name of one volume may
    /// not say how the set starts, and then the files beside it do.
    fn found(
        &mut self,
        number: u32,
        beside: &mut Beside<'_>,
    ) -> Result<BTreeSet<u32>, ArchiveError> {
        let files: Vec<(bool, u32)> = beside
            .names_here()?
            .into_iter()
            .filter_map(|name| Self::parse(self.scheme, name))
            .filter(|(name, _)| name.stem.eq_ignore_ascii_case(&self.stem))
            .map(|(name, number)| (name.program, number))
            .collect();
        let has_letter = |number: u32| number > 0 && self.scheme.digits(number) < 100;
        let one_letter = self.scheme.letter == self.scheme.program_letter;
        if one_letter {
            if number > 0 {
                self.program = files.contains(&(true, 0)) && !files.contains(&(false, 0));
            }
        } else if number > 0 && !has_letter(number) {
            let programs = |program| {
                let numbered = files.iter().filter(|(_, number)| has_letter(*number));
                numbered.filter(|(of, _)| *of == program).count()
            };
            self.program = programs(true) > programs(false);
        }
        Ok(files
            .into_iter()
            .filter(|&(program, number)| {
                program == self.program || number > 0 && (one_letter || !has_letter(number))
            })
            .map(|(_, number)| number)
            .collect())
    }
}

/// A file of an archive, or the part of it that one volume has.
pub(in crate::archive) trait SplitFile {
    /// Its name for a message.
    fn shown(&self) -> String;
    /// Whether the volume before has the start of the file.
    fn continues(&self) -> bool;
    /// Whether the next volume has more of the file.
    fn goes_on(&self) -> bool;
    /// Whether `next`, the first file of the next volume, is the rest of
    /// this one.
    fn goes_on_in(&self, next: &Self) -> bool;
    fn append(&mut self, next: Self);
    /// The volume `name` starts at `start` in the source of the set.
    fn move_to(&mut self, start: u64, name: &str);
    /// Why the start, or the end, of the file cannot be read.
    fn lacks_start(&mut self, reason: String);
    fn lacks_end(&mut self, reason: String);
}

/// What one volume says.
pub(in crate::archive) trait Volume {
    type File: SplitFile;

    fn files(&mut self) -> &mut Vec<Self::File>;
    /// Whether the list of files ends early.
    fn is_damaged(&self) -> bool;
    /// Whether another volume follows, when this one says so.
    fn more(&self) -> Option<bool>;
    /// Why this is not volume `number` of a set.
    fn is_not(&self, _number: u32) -> Option<String> {
        None
    }
}

/// Reads the volumes of one set.
pub(in crate::archive) trait VolumeReader {
    type Volume: Volume;

    fn list(&mut self, source: &Arc<dyn ReadSource>) -> Result<Self::Volume, ArchiveError>;
    /// The archive in the first file of a set, which is a program.
    fn after_program(
        &self,
        source: Arc<dyn ReadSource>,
    ) -> Result<Arc<dyn ReadSource>, ArchiveError>;
    /// How many volumes there are, for the progress.
    fn expect(&mut self, volumes: u64);
    fn cancel(&self) -> &CancellationToken;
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

/// A volume that was read, and where its bytes are.
type Read<V> = (V, Arc<dyn ReadSource>);
/// The same, or what is wrong with it.
type Loaded<V> = Result<Read<V>, Problem>;

/// The volumes of a set that were read, by their numbers.
pub(in crate::archive) struct Set<V> {
    names: Names,
    volumes: BTreeMap<u32, Read<V>>,
    /// The error that asks for the first volume that is missing.
    missing: Option<ArchiveError>,
}

/// Whether `next` can be the volume after `before`, or why not.
fn follows<V: Volume>(before: &mut V, next: &mut V) -> Result<(), String> {
    let (before_damaged, next_damaged) = (before.is_damaged(), next.is_damaged());
    let next_empty = next.files().is_empty();
    let ends = before.files().last().filter(|file| file.goes_on());
    let starts = next.files().first().filter(|file| file.continues());
    match (ends, starts) {
        (None, None) => Ok(()),
        (Some(ends), Some(starts)) if ends.goes_on_in(starts) => Ok(()),
        // The rest of a damaged list is not known.
        (None, Some(_)) if before_damaged => Ok(()),
        (Some(_), None) if next_damaged && next_empty => Ok(()),
        (Some(ends), _) => Err(format!("“{}” does not go on in it", ends.shown())),
        (None, Some(starts)) => Err(format!(
            "“{}” does not start in the volume before it",
            starts.shown()
        )),
    }
}

impl<V: Volume> Set<V> {
    /// Read the volumes before and after the file that was opened.
    pub fn read(
        (mut set, number): (SetName, u32),
        file: &str,
        listed: V,
        source: Arc<dyn ReadSource>,
        beside: &mut Beside<'_>,
        reader: &mut impl VolumeReader<Volume = V>,
    ) -> Result<Self, ArchiveError> {
        let found = set.found(number, beside)?;
        let volumes = set.scheme.volumes();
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
            let after = (more != Some(false)).then_some(number + 1);
            for other in before.into_iter().chain(after) {
                set.names.problems.insert(other, Problem::Alone);
            }
            return Ok(set);
        }
        reader.expect(found.len() as u64);
        for before in (0..number).rev() {
            set.load(before, &found, beside, reader)?;
        }
        let mut last = number;
        // A volume that was not read does not say whether it is the last.
        while last + 1 < volumes
            && set
                .volumes
                .get(&last)
                .and_then(|(listed, _)| listed.more())
                .unwrap_or_else(|| found.range(last + 1..).next().is_some())
        {
            last += 1;
            set.load(last, &found, beside, reader)?;
        }
        Ok(set)
    }

    /// Read volume `number`, or record why it is not read.
    fn load(
        &mut self,
        number: u32,
        found: &BTreeSet<u32>,
        beside: &mut Beside<'_>,
        reader: &mut impl VolumeReader<Volume = V>,
    ) -> Result<(), ArchiveError> {
        reader.cancel().check()?;
        let problem = match self.try_load(number, found, beside, reader)? {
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
        reader: &mut impl VolumeReader<Volume = V>,
    ) -> Result<Loaded<V>, ArchiveError> {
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
            reader.after_program(source)?
        } else {
            source
        };
        let mut listed = match reader.list(&source) {
            Ok(listed) => listed,
            Err(ArchiveError::InvalidArchive(problem) | ArchiveError::Unsupported(problem)) => {
                return Ok(Err(Problem::Wrong(problem)));
            }
            Err(error) => return Err(error),
        };
        if let Some(problem) = listed.is_not(number) {
            return Ok(Err(Problem::Wrong(problem)));
        }
        let fits = if let Some((next, _)) = self.volumes.get_mut(&(number + 1)) {
            if listed.more() == Some(false) {
                Err("it says that it is the last volume".into())
            } else {
                follows(&mut listed, next)
            }
        } else {
            let before = number.checked_sub(1);
            match before.and_then(|before| self.volumes.get_mut(&before)) {
                Some((before, _)) => follows(before, &mut listed),
                None => Ok(()),
            }
        };
        Ok(match fits {
            Ok(()) => Ok((listed, source)),
            Err(problem) => Err(Problem::Wrong(problem)),
        })
    }

    /// Join the parts of split files, in the order of the volumes.
    pub fn join(self) -> Result<Joined<V>, ArchiveError> {
        let Self {
            names,
            volumes,
            missing,
        } = self;
        let mut joined: Joined<V> = Joined {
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
            for (at, mut file) in std::mem::take(listed.files()).into_iter().enumerate() {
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
                            file.lacks_start(format!("the start of the file is in {before}"));
                        }
                        joined.files.push(file);
                        joined.files.len() - 1
                    }
                };
                // The next part takes this back.
                if goes_on {
                    let next = names.describe(number + 1);
                    joined.files[at].lacks_end(format!("the file goes on in {next}"));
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
pub(in crate::archive) struct Joined<V: Volume> {
    pub files: Vec<V::File>,
    /// The name of each volume, and what it says without its files.
    pub volumes: Vec<(String, V)>,
    /// The volumes one after another, as the files count on.
    pub sources: Vec<Arc<dyn ReadSource>>,
    pub warnings: Vec<String>,
    pub missing: Option<ArchiveError>,
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARJ: Scheme = Scheme {
        archive: "arj",
        letter: 'a',
        program_letter: 'e',
        second: 1,
    };
    const ACE: Scheme = Scheme {
        archive: "ace",
        letter: 'c',
        program_letter: 'c',
        second: 0,
    };

    #[test]
    fn the_names_of_a_set_count_as_the_programs_do() {
        for (scheme, name, number, first, second) in [
            (&ARJ, "set.arj", 0, "set.arj", "set.a01"),
            (&ARJ, "set.a01", 1, "set.arj", "set.a01"),
            (&ARJ, "My set.v2.A99", 99, "My set.v2.ARJ", "My set.v2.A01"),
            (&ARJ, "set.100", 100, "set.arj", "set.a01"),
            (&ARJ, "set.exe", 0, "set.exe", "set.e01"),
            (&ARJ, "set.e02", 2, "set.exe", "set.e01"),
            (&ACE, "set.ace", 0, "set.ace", "set.c00"),
            (&ACE, "SET.C00", 1, "SET.ACE", "SET.C00"),
            (&ACE, "set.c99", 100, "set.ace", "set.c00"),
            (&ACE, "set.100", 101, "set.ace", "set.c00"),
            (&ACE, "set.999", 1000, "set.ace", "set.c00"),
            (&ACE, "set.exe", 0, "set.exe", "set.c00"),
        ] {
            let (set, found) = SetName::parse(scheme, name).unwrap();
            assert_eq!(found, number, "{name}");
            assert_eq!(set.volume(0), first);
            assert_eq!(set.volume(1), second);
            assert_eq!(set.volume(number), name);
        }
        for name in [
            "set", "set.a00", "set.a1", "set.a001", "set.099", "set.zip", "set.b01", "set.aé1",
            "set.1000", "set.",
        ] {
            assert_eq!(SetName::parse(&ARJ, name), None, "{name}");
        }
        assert_eq!(SetName::parse(&ACE, "set.a01"), None);
        let (set, _) = SetName::parse(&ARJ, "a.arj").unwrap();
        assert_eq!(set.volume(99), "a.a99");
        assert_eq!(set.volume(100), "a.100");
        assert_eq!((ARJ.volumes(), ACE.volumes()), (1000, 1001));
    }
}
