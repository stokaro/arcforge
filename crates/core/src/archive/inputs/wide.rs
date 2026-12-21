//! A wide directory cannot be kept as several copies of every full path.
//! Group its native names by the archive collision key first. Sort them
//! back into input order with both sides of each duplicate marked.
use std::ffi::OsString;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use super::sorted::{Row, Sorted};
use super::tape::{Tape, page_size};
use super::{ArchiveError, CancellationToken, portable_collision_key};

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
            .map(|s| portable_collision_key(&s.nfc().collect::<String>()));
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
}

impl Row for ByName {
    fn heap(&self) -> usize {
        self.name.len()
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
        let mut previous = None;
        let mut rows = Sorted::new();
        while let Some(row) = by_key.next() {
            let ByKey { key, name } = row?;
            let duplicate = key.is_some()
                && (previous == key || matches!(by_key.peek(), Some(Ok(next)) if next.key == key));
            rows.push(
                ByName {
                    valid: key.is_some(),
                    name,
                    duplicate,
                },
                cancel,
            )?;
            previous = key;
        }
        Ok(Children::Wide(Box::new(rows.finish(cancel)?), self.count))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::inputs::tape::with_small_pages;

    #[test]
    fn both_sides_of_collisions_across_pages_stay_out_in_native_order() {
        with_small_pages(|| {
            let mut rows = Collector::new(true);
            let cancel = CancellationToken::new();
            for name in ["Café", "B", "a", "C", "Cafe\u{301}", "b", "cAFÉ"] {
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
                    (row.name.into_string().unwrap(), row.duplicate)
                })
                .collect();
            assert_eq!(
                actual,
                [
                    ("B".to_owned(), true),
                    ("C".to_owned(), false),
                    ("Cafe\u{301}".to_owned(), true),
                    ("Café".to_owned(), true),
                    ("a".to_owned(), false),
                    ("b".to_owned(), true),
                    ("cAFÉ".to_owned(), true),
                ]
            );
        });
    }
}
