//! A wide directory cannot be kept as several copies of every full path.
//! Group its native names by the archive collision key first. Sort them
//! back into input order with both sides of each duplicate marked, and with
//! the first of the names that differ only in case.
use std::ffi::OsString;
use std::path::PathBuf;

use super::naming::stored_text;
use super::sorted::{Row, Sorted};
use super::tape::{Tape, page_size};
use super::{ArchiveError, CancellationToken, portable_collision_key};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
struct ByKey {
    key: Option<String>,
    name: OsString,
}

impl From<OsString> for ByKey {
    fn from(name: OsString) -> Self {
        // The parent and its trailing separator are common to every row.
        let key = name
            .to_str()
            .map(|s| portable_collision_key(&stored_text(s)));
        Self { key, name }
    }
}

impl Row for ByKey {
    fn heap(&self) -> usize {
        self.name.len() + self.key.as_ref().map_or(0, String::len)
    }
}

#[derive(Serialize, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct ByName {
    // The interactive planner reports non-Unicode names before it
    // starts any of the valid names, in native order within each set.
    valid: bool,
    pub(super) name: OsString,
    pub(super) duplicate: bool,
    pub(super) same_as: Option<OsString>,
}

impl Row for ByName {
    fn heap(&self) -> usize {
        self.name.len() + self.same_as.as_ref().map_or(0, |name| name.len())
    }
}

/// Whether two names of one folder have the same name in the archive.
fn same_name(one: &OsString, other: &OsString) -> bool {
    match (one.to_str(), other.to_str()) {
        (Some(one), Some(other)) => stored_text(one) == stored_text(other),
        _ => false,
    }
}

pub(super) enum Children {
    Listed(Vec<(OsString, PathBuf)>),
    Wide(Box<Tape<ByName>>, usize),
}

pub(super) struct Collector {
    listed: Vec<(OsString, PathBuf)>,
    remaining: usize,
    count: usize,
    grouped: Option<Sorted<ByKey>>,
}

impl Collector {
    pub(super) fn new(spill: bool) -> Self {
        Self {
            listed: Vec::new(),
            remaining: if spill { page_size() } else { usize::MAX },
            count: 0,
            grouped: None,
        }
    }

    pub(super) fn push(
        &mut self,
        (name, path): (OsString, PathBuf),
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        self.count += 1;
        if let Some(keys) = &mut self.grouped {
            return keys.push(name.into(), cancel);
        }
        let size = size_of::<(OsString, PathBuf)>() + name.len() + path.as_os_str().len();
        if self.remaining >= size {
            self.remaining -= size;
            self.listed.push((name, path));
            return Ok(());
        }
        let mut keys = Sorted::new();
        for (old, _) in std::mem::take(&mut self.listed) {
            keys.push(old.into(), cancel)?;
        }
        keys.push(name.into(), cancel)?;
        self.grouped = Some(keys);
        Ok(())
    }

    pub(super) fn finish(mut self, cancel: &CancellationToken) -> Result<Children, ArchiveError> {
        let Some(keys) = self.grouped else {
            self.listed.sort();
            cancel.check()?;
            return Ok(Children::Listed(self.listed));
        };
        let mut by_key = keys.finish(cancel)?.rows()?.peekable();
        // The key, the first name and the last name of the current group.
        let mut group: Option<(String, OsString, OsString)> = None;
        let mut rows = Sorted::new();
        while let Some(row) = by_key.next() {
            let ByKey { key, name } = row?;
            let before = group.take().filter(|(of, _, _)| Some(of) == key.as_ref());
            let duplicate = key.is_some()
                && (before
                    .as_ref()
                    .is_some_and(|(_, _, last)| same_name(last, &name))
                    || matches!(by_key.peek(), Some(Ok(next))
                        if next.key == key && same_name(&next.name, &name)));
            let first = before.map(|(_, first, _)| first);
            group = key.clone().map(|key| {
                let first = first.clone().unwrap_or_else(|| name.clone());
                (key, first, name.clone())
            });
            rows.push(
                ByName {
                    valid: key.is_some(),
                    name,
                    duplicate,
                    same_as: first.filter(|_| !duplicate),
                },
                cancel,
            )?;
        }
        Ok(Children::Wide(Box::new(rows.finish(cancel)?), self.count))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::inputs::tape::with_small_pages;

    #[test]
    fn names_that_differ_only_in_case_are_noted_across_pages_in_native_order() {
        with_small_pages(|| {
            let mut rows = Collector::new(true);
            let cancel = CancellationToken::new();
            for name in ["café", "B", "a", "C", "CAFÉ", "b", "Café"] {
                rows.push((name.into(), PathBuf::from(name)), &cancel)
                    .unwrap();
            }
            let Children::Wide(rows, count) = rows.finish(&cancel).unwrap() else {
                panic!("the wide directory stayed in memory")
            };
            assert_eq!(count, 7);
            let actual: Vec<_> = rows
                .rows()
                .unwrap()
                .map(|row| {
                    let row = row.unwrap();
                    assert!(!row.duplicate);
                    let same_as = row.same_as.map(|name| name.into_string().unwrap());
                    (row.name.into_string().unwrap(), same_as)
                })
                .collect();
            assert_eq!(
                actual,
                [
                    ("B", None),
                    ("C", None),
                    ("CAFÉ", None),
                    ("Café", Some("CAFÉ")),
                    ("a", None),
                    ("b", Some("B")),
                    ("café", Some("CAFÉ")),
                ]
                .map(|(name, same_as)| (name.to_owned(), same_as.map(str::to_owned)))
            );
        });
    }
}
