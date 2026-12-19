//! What Git ignores among the files and folders to add.
//!
//! A `.gitignore` file holds one pattern a line for the folder it is in and
//! everything below. The last line that matches decides, a file in a deeper
//! folder before one above it, and what is in an ignored folder is ignored
//! whatever the lines say about it. Case matters on every system.
//!
//! A folder with a `.git` of its own is another repository, such as a
//! submodule: what is in it has only the files from that folder down.
//!
//! A selected file or folder goes in although a line names it, because the
//! user named it too. What a selected folder holds is looked at. `.git`
//! stays out also when it is selected.
//!
//! Git's index is not read, so a file that Git tracks although a line
//! matches it is ignored too. Neither are the patterns Git keeps outside the
//! folders, in `.git/info/exclude` and in the user's configuration.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read as _};
use std::path::{Component, Path, PathBuf};

use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt as _};
use cap_std::fs::OpenOptions;
use unicode_normalization::UnicodeNormalization as _;

use super::super::inputs::{InputAction, PlannedInput};
use super::super::{ArchiveError, CancellationToken};
use super::pattern::{Expression, Glob, Matcher, Patterns, SetError, glob_regex};
use super::rules::MAX_PATTERN_BYTES;

const FILE_NAME: &str = ".gitignore";
/// Git's own folder, or the file that names it. Git never adds it.
const REPOSITORY: &str = ".git";
/// Most bytes of one `.gitignore` file.
const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// Lines compiled together.
const SET_LINES: usize = 128;

struct Line {
    negated: bool,
    folders_only: bool,
    /// Compared with the name alone, not with the path.
    name_only: bool,
    regex: String,
}

/// One line of a `.gitignore` file as Git reads it. `None` for a comment,
/// an empty line and a pattern that is not closed, which matches nothing.
fn line(text: &str) -> Option<Line> {
    let text = text.strip_suffix('\r').unwrap_or(text);
    if text.starts_with('#') {
        return None;
    }
    let mut text = without_trailing_spaces(text);
    let negated = text.starts_with('!');
    if negated {
        text = &text[1..];
    }
    let folders_only = text.ends_with('/');
    if folders_only {
        text = &text[..text.len() - 1];
    }
    let name_only = !text.contains('/');
    let text = text.strip_prefix('/').unwrap_or(text);
    if text.is_empty() {
        return None;
    }
    let glob: String = text.nfc().collect();
    Some(Line {
        negated,
        folders_only,
        name_only,
        regex: glob_regex(&glob, Glob::Ignore).ok()?,
    })
}

/// Without the spaces at the end that no `\` protects.
fn without_trailing_spaces(text: &str) -> &str {
    let mut end = text.len();
    let mut spaces = None;
    let mut characters = text.char_indices();
    while let Some((at, character)) = characters.next() {
        match character {
            ' ' => {
                spaces.get_or_insert(at);
            }
            '\\' => {
                characters.next();
                spaces = None;
            }
            _ => spaces = None,
        }
    }
    if let Some(spaces) = spaces {
        end = spaces;
    }
    &text[..end]
}

/// Lines compiled together, with the position of each pattern in them.
struct Set {
    names: Matcher,
    name_lines: Vec<usize>,
    paths: Matcher,
    path_lines: Vec<usize>,
    lines: Vec<(bool, bool)>,
}

struct IgnoreFile {
    /// The bytes of a path that name the file's own folder.
    prefix: usize,
    /// The last lines first.
    sets: Vec<Set>,
}

impl IgnoreFile {
    fn parse(path: &Path, bytes: &[u8], prefix: usize) -> Result<Self, ArchiveError> {
        let text = String::from_utf8_lossy(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes));
        let wrong = |number: usize, reason: &str| {
            ArchiveError::LimitExceeded(format!(
                "line {} of {}: {reason}",
                number + 1,
                path.to_string_lossy()
            ))
        };
        let mut lines = Vec::new();
        for (number, text) in text.split('\n').enumerate() {
            if text.len() > MAX_PATTERN_BYTES && !text.starts_with('#') {
                return Err(wrong(
                    number,
                    &format!("the pattern is longer than {MAX_PATTERN_BYTES} bytes"),
                ));
            }
            lines.extend(line(text).map(|line| (number, line)));
        }
        let mut sets = Vec::new();
        for part in lines.chunks(SET_LINES) {
            compile(part, &wrong, &mut sets)?;
        }
        sets.reverse();
        Ok(Self { prefix, sets })
    }

    /// Whether the file ignores `path`; `None` when no line matches it.
    fn ignores(&mut self, path: &str, folder: bool) -> Option<bool> {
        let path = &path[self.prefix..];
        let name = path.rsplit_once('/').map_or(path, |(_, name)| name);
        self.sets.iter_mut().find_map(|set| {
            let lines = &set.lines;
            let last = |matcher: &mut Matcher, positions: &[usize], text: &str| {
                matcher
                    .found(text)
                    .rev()
                    .map(|pattern| positions[pattern])
                    .find(|&line| folder || !lines[line].1)
            };
            last(&mut set.names, &set.name_lines, name)
                .max(last(&mut set.paths, &set.path_lines, path))
                .map(|line| !set.lines[line].0)
        })
    }
}

/// Compile `lines` as one set, or as several when they are too large.
fn compile(
    lines: &[(usize, Line)],
    wrong: &dyn Fn(usize, &str) -> ArchiveError,
    sets: &mut Vec<Set>,
) -> Result<(), ArchiveError> {
    let patterns = |name_only: bool| {
        let (positions, expressions): (Vec<_>, Vec<_>) = lines
            .iter()
            .enumerate()
            .filter(|(_, (_, line))| line.name_only == name_only)
            .map(|(position, (_, line))| {
                let expression = Expression {
                    regex: line.regex.clone(),
                    match_case: true,
                };
                (position, expression)
            })
            .unzip();
        (Patterns::compile(&expressions), positions)
    };
    let (names, name_lines) = patterns(true);
    let (paths, path_lines) = patterns(false);
    match (names, paths) {
        (Ok(names), Ok(paths)) => sets.push(Set {
            names: names.matcher(),
            name_lines,
            paths: paths.matcher(),
            path_lines,
            lines: lines
                .iter()
                .map(|(_, line)| (line.negated, line.folders_only))
                .collect(),
        }),
        (Err(SetError::Pattern(index, reason)), _) => {
            return Err(wrong(lines[name_lines[index]].0, &reason));
        }
        (_, Err(SetError::Pattern(index, reason))) => {
            return Err(wrong(lines[path_lines[index]].0, &reason));
        }
        _ if lines.len() == 1 => return Err(wrong(lines[0].0, "the pattern is too large")),
        _ => {
            let (first, second) = lines.split_at(lines.len() / 2);
            compile(first, wrong, sets)?;
            compile(second, wrong, sets)?;
        }
    }
    Ok(())
}

/// The `.gitignore` file of `folder`, if it has one. Like Git, a link is not
/// followed. A file that cannot be read stops the operation: adding what it
/// may ignore would be worse.
fn read(folder: &Path, prefix: usize) -> Result<Option<IgnoreFile>, ArchiveError> {
    let path = folder.join(FILE_NAME);
    let unavailable = |error: io::Error| ArchiveError::InputUnavailable {
        path: path.to_string_lossy().into_owned(),
        reason: error.to_string(),
    };
    let absent = |error: &io::Error| {
        matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        )
    };
    let parent = match super::super::folder::open(folder) {
        Ok(parent) => parent,
        Err(error) if absent(&error) => return Ok(None),
        Err(error) => return Err(unavailable(error)),
    };
    // The file is opened itself through its folder, without following a
    // link or waiting on a FIFO, and what was opened is checked: nothing
    // put at the name after a check can be read in its place.
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    #[cfg(unix)]
    cap_std::fs::OpenOptionsExt::custom_flags(
        &mut options,
        rustix::fs::OFlags::NONBLOCK.bits() as i32,
    );
    let file = match parent.open_with(FILE_NAME, &options) {
        Ok(file) => file,
        Err(error) if absent(&error) => return Ok(None),
        Err(_)
            if parent
                .symlink_metadata(FILE_NAME)
                .is_ok_and(|metadata| metadata.file_type().is_symlink()) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(unavailable(error)),
    };
    if !file.metadata().map_err(unavailable)?.is_file() {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(unavailable)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(ArchiveError::LimitExceeded(format!(
            "{} is larger than {} KiB",
            path.to_string_lossy(),
            MAX_FILE_BYTES / 1024
        )));
    }
    IgnoreFile::parse(&path, &bytes, prefix).map(Some)
}

/// `path` as patterns see it: composed names with `/` between them.
fn text_of(path: &Path) -> String {
    let names: Vec<String> = path
        .components()
        .filter_map(|component| match component {
            Component::Normal(name) => Some(name.to_string_lossy().nfc().collect()),
            _ => None,
        })
        .collect();
    names.join("/")
}

/// The folder that holds a selected item, or the one that Synchronize
/// follows.
struct Base {
    /// Its path from the repository's root, with a slash at the end; empty
    /// for the root itself and outside a repository.
    path: String,
    /// The files of the folders from the repository's root to this one.
    files: Vec<IgnoreFile>,
}

impl Base {
    fn find(folder: &Path, synchronized: bool) -> Result<Self, ArchiveError> {
        // Without `..` and links, so each parent is the folder above.
        let folder = fs::canonicalize(folder).map_err(|error| ArchiveError::InputUnavailable {
            path: folder.to_string_lossy().into_owned(),
            reason: error.to_string(),
        })?;
        let root = folder.ancestors().find(|folder| is_repository(folder));
        let Some(root) = root else {
            let files = match synchronized {
                true => read(&folder, 0)?.into_iter().collect(),
                false => Vec::new(),
            };
            return Ok(Self {
                path: String::new(),
                files,
            });
        };
        let below = folder.strip_prefix(root).unwrap_or(&folder);
        let mut current = root.to_owned();
        let mut path = String::new();
        let mut files: Vec<_> = read(&current, 0)?.into_iter().collect();
        for component in below.components() {
            current.push(component);
            path.push_str(&text_of(Path::new(&component)));
            path.push('/');
            files.extend(read(&current, path.len())?);
        }
        Ok(Self { path, files })
    }
}

/// A folder on the way to the item that is looked at.
struct Level {
    /// The bytes of its path, with the slash after it.
    end: usize,
    ignored: bool,
    /// The root of a repository: no file above it counts in here.
    repository: bool,
    file: Option<IgnoreFile>,
}

struct Placed {
    /// The path from the base.
    path: String,
    /// The folder on disk, when the plan read it.
    folder: Option<PathBuf>,
    directory: bool,
    /// The user selected this item, not a folder above it.
    selected: bool,
    index: usize,
}

/// Which of `items` Git ignores. `roots` and `synchronized` are those of
/// [`super::InputFilter::apply`].
pub(super) fn ignored(
    items: &[PlannedInput],
    roots: &[PathBuf],
    synchronized: Option<&str>,
    cancel: &CancellationToken,
) -> Result<Vec<bool>, ArchiveError> {
    let mut ignored = vec![false; items.len()];
    // Items by the folder their selection is in, then in path order, so a
    // folder comes before what it holds.
    let mut groups: BTreeMap<&Path, Vec<Placed>> = BTreeMap::new();
    let selected: std::collections::BTreeSet<&Path> = roots.iter().map(PathBuf::as_path).collect();
    for (index, item) in items.iter().enumerate() {
        cancel.check()?;
        let base = match (&item.source, synchronized) {
            (_, Some(_)) => selected.first().copied(),
            // The outermost, when a folder and something in it are selected.
            (Some(source), None) => source
                .ancestors()
                .filter(|above| selected.contains(above))
                .last()
                .and_then(Path::parent),
            (None, None) => None,
        };
        let Some(base) = base else { continue };
        let path = match &item.source {
            Some(source) => text_of(source.strip_prefix(base).unwrap_or(source)),
            None => {
                let scope = synchronized.unwrap_or_default();
                let path = item.path.strip_prefix(scope).unwrap_or(&item.path);
                path.trim_end_matches('/').nfc().collect()
            }
        };
        if path.is_empty() {
            continue;
        }
        let was_read = matches!(item.action, InputAction::Add | InputAction::Merge);
        groups.entry(base).or_default().push(Placed {
            path,
            folder: item.source.clone().filter(|_| item.directory && was_read),
            directory: item.directory,
            selected: item
                .source
                .as_deref()
                .is_some_and(|source| selected.contains(source)),
            index,
        });
    }
    for (base, mut placed) in groups {
        // A relative name such as `docs` is in the folder `.`.
        let folder = if base.as_os_str().is_empty() {
            Path::new(".")
        } else {
            base
        };
        let mut base = Base::find(folder, synchronized.is_some())?;
        placed.sort_by(|first, second| {
            first
                .path
                .split('/')
                .cmp(second.path.split('/'))
                // The folder read from disk before an archive item with its
                // name.
                .then(second.folder.is_some().cmp(&first.folder.is_some()))
        });
        let mut levels: Vec<Level> = Vec::new();
        let mut current = String::new();
        for item in placed {
            cancel.check()?;
            // Leave the folders that do not hold this item.
            while let Some(level) = levels.last() {
                if item.path.len() > level.end
                    && item.path.as_bytes()[..level.end] == current.as_bytes()[..level.end]
                {
                    break;
                }
                levels.pop();
            }
            let mut end = levels.last().map_or(0, |level| level.end);
            while let Some(length) = item.path[end..].find('/') {
                end += length + 1;
                let ignored = decide(&mut base, &mut levels, &item.path[..end - 1], true);
                levels.push(Level {
                    end,
                    ignored,
                    repository: false,
                    file: None,
                });
            }
            let out = match item.selected {
                true => is_git(&item.path),
                false => decide(&mut base, &mut levels, &item.path, item.directory),
            };
            ignored[item.index] = out;
            current.clone_from(&item.path);
            if item.directory {
                current.push('/');
                let end = current.len();
                let folder = item.folder.as_deref().filter(|_| !out);
                levels.push(Level {
                    end,
                    ignored: out,
                    repository: folder.is_some_and(is_repository),
                    file: match folder {
                        Some(folder) => read(folder, base.path.len() + end)?,
                        None => None,
                    },
                });
            }
        }
    }
    Ok(ignored)
}

fn decide(base: &mut Base, levels: &mut [Level], path: &str, folder: bool) -> bool {
    if levels.last().is_some_and(|level| level.ignored) {
        return true;
    }
    if is_git(path) {
        return true;
    }
    let path = format!("{}{path}", base.path);
    let (within, above) = match levels.iter().rposition(|level| level.repository) {
        Some(root) => (&mut levels[root..], &mut [][..]),
        None => (levels, &mut base.files[..]),
    };
    within
        .iter_mut()
        .rev()
        .filter_map(|level| level.file.as_mut())
        .chain(above.iter_mut().rev())
        .find_map(|file| file.ignores(&path, folder))
        .unwrap_or(false)
}

/// Whether the last name of `path` is Git's own.
fn is_git(path: &str) -> bool {
    path.rsplit_once('/').map_or(path, |(_, name)| name) == REPOSITORY
}

/// Whether `folder` is the root of a repository. A submodule and a linked
/// working tree have a file there in place of the folder.
fn is_repository(folder: &Path) -> bool {
    fs::symlink_metadata(folder.join(REPOSITORY)).is_ok()
}
