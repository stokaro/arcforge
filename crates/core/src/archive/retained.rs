//! A Finder selection for an extraction report. Never rebuild a path from
//! the displayed report. A saved log and the folder can both have changed.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::ExtractionReport;

const MEMBERS: usize = 500;
const NAME_BYTES: usize = 64 * 1024;

/// Relative output names, each bound to the item the worker found there.
/// Keep the entire selection or let Activity show just the destination.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RetainedOutputs {
    members: Vec<Member>,
    bytes: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
struct Member {
    name: String,
    volume: u64,
    number: u64,
}

fn valid(name: &str) -> bool {
    !name.contains('\0') && name.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

impl Member {
    fn read(folder: &Path, name: &str) -> Option<Self> {
        if !valid(name) {
            return None;
        }
        let mut path = folder.to_owned();
        let mut parts = name.split('/').peekable();
        while let Some(part) = parts.next() {
            path.push(part);
            let item = fs::symlink_metadata(&path).ok()?;
            if parts.peek().is_none() {
                return item.is_file().then(|| Self {
                    name: name.to_owned(),
                    volume: item.dev(),
                    number: item.ino(),
                });
            }
            if !item.is_dir() {
                return None;
            }
        }
        None
    }
}

impl ExtractionReport {
    /// Bind the name to the file still open for writing. The path could
    /// belong to someone else by the time the next member finishes.
    pub(super) fn remember_file(&mut self, name: &str, file: &cap_std::fs::File) -> bool {
        use cap_std::fs::MetadataExt;
        let Some(set) = &mut self.retained else {
            return false;
        };
        if set.members.len() == MEMBERS || name.len() > NAME_BYTES - set.bytes || !valid(name) {
            return false;
        }
        let Ok(item) = file.metadata() else {
            return false;
        };
        set.bytes += name.len();
        set.members.push(Member {
            name: name.to_owned(),
            volume: item.dev(),
            number: item.ino(),
        });
        true
    }

    pub(super) fn forget_unfinished_file(&mut self) {
        if let Some(set) = &mut self.retained
            && let Some(item) = set.members.pop()
        {
            set.bytes -= item.name.len();
        }
    }

    /// Apply both limits to what actually remains. The member that
    /// crossed a limit may have failed verification and been removed.
    pub(super) fn finish_selection(&mut self) {
        let partial = self.incomplete.as_ref().is_some_and(|item| !item.replacing);
        let expected = self.files_written.saturating_add(u64::from(partial));
        if expected == 0
            || self
                .retained
                .as_ref()
                .is_some_and(|set| u64::try_from(set.members.len()).ok() != Some(expected))
        {
            self.retained = None;
        }
    }
}

impl RetainedOutputs {
    /// Files in publication order, including a partial new file last.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.members.iter().map(|file| file.name.as_str())
    }

    /// Check the entire selection on the worker before asking Finder.
    pub fn files(&self, folder: &Path) -> Option<Vec<PathBuf>> {
        if !fs::symlink_metadata(folder).ok()?.is_dir() {
            return None;
        }
        self.members
            .iter()
            .map(|member| {
                let current = Member::read(folder, &member.name)?;
                (current == *member).then(|| folder.join(&member.name))
            })
            .collect()
    }

    pub(crate) fn saved(&self) -> Option<Value> {
        serde_json::to_value(&self.members).ok()
    }

    pub(crate) fn from_log(value: &Value) -> Option<Self> {
        let items = value.as_array()?;
        if !(1..=MEMBERS).contains(&items.len()) {
            return None;
        }
        let mut left = NAME_BYTES;
        let mut members = Vec::with_capacity(items.len());
        for item in items {
            let name = item.get("name")?.as_str()?;
            left = left.checked_sub(name.len())?;
            if !valid(name) {
                return None;
            }
            members.push(Member::deserialize(item).ok()?);
        }
        Some(Self {
            members,
            bytes: NAME_BYTES - left,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(name: &str) -> Value {
        serde_json::json!({"name": name, "volume": 1, "number": 2})
    }

    #[test]
    fn a_saved_selection_is_relative_bounded_and_all_or_nothing() {
        let pair = |name| Value::Array(vec![saved("one"), saved(name)]);
        let good = pair("subfolder/Two 2.txt");
        let selection = RetainedOutputs::from_log(&good).unwrap();
        assert_eq!(selection.saved(), Some(good));
        for invalid in [
            "",
            "/",
            "../other",
            "a/../b",
            "/Volumes/a",
            "a//b",
            "a/.",
            "bad\0file",
        ] {
            assert!(RetainedOutputs::from_log(&pair(invalid)).is_none());
        }
        assert!(RetainedOutputs::from_log(&pair(&"x".repeat(NAME_BYTES))).is_none());
        for count in [0, MEMBERS + 1] {
            let items = Value::Array(vec![saved("a"); count]);
            assert!(RetainedOutputs::from_log(&items).is_none());
        }
    }
}
