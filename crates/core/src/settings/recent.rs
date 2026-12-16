use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::access::{MAX_BOOKMARK_BYTES, RecentArchiveBookmark};

use super::{MAX_FAVORITE_PATH_BYTES, Settings, decode_native_path, encode_native_path};

pub(super) const RECENT_ARCHIVES: &str = "recent_archives";
pub(super) const RECENT_ARCHIVE_BOOKMARKS: &str = "recent_archive_bookmarks";
const MAX_RECENT_ARCHIVES: usize = 12;

/// A change to merge with the recent archives already on disk.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RecentArchiveChange {
    Opened(PathBuf),
    Removed(PathBuf),
    Relocated {
        source: PathBuf,
        destination: Option<PathBuf>,
    },
    Cleared,
}

impl RecentArchiveChange {
    pub fn apply(&self, paths: &mut Vec<PathBuf>) {
        match self {
            Self::Opened(path) if eligible(path) => {
                paths.retain(|recent| recent != path);
                paths.insert(0, path.clone());
                paths.truncate(MAX_RECENT_ARCHIVES);
            }
            Self::Opened(_) => {}
            Self::Removed(path) => paths.retain(|recent| recent != path),
            Self::Relocated {
                source,
                destination,
            } => {
                let mut relocated = Vec::with_capacity(paths.len());
                for path in paths.drain(..) {
                    let path = match path.strip_prefix(source) {
                        Ok(tail) if tail.as_os_str().is_empty() => destination.clone(),
                        Ok(tail) => destination.as_ref().map(|directory| directory.join(tail)),
                        Err(_) => Some(path),
                    };
                    if let Some(path) = path
                        && eligible(&path)
                        && !relocated.contains(&path)
                    {
                        relocated.push(path);
                    }
                }
                *paths = relocated;
            }
            Self::Cleared => paths.clear(),
        }
    }
}

impl Settings {
    /// Archive sources in most recently opened order. Preserve native path
    /// bytes, and ignore malformed or foreign-platform records individually.
    pub fn recent_archives(&self) -> Vec<PathBuf> {
        let Some(items) = self.values.get(RECENT_ARCHIVES).and_then(Value::as_array) else {
            return Vec::new();
        };
        let mut paths = Vec::new();
        for path in items
            .iter()
            .take(MAX_RECENT_ARCHIVES)
            .filter_map(decode_native_path)
        {
            if eligible(&path) && !paths.contains(&path) {
                paths.push(path);
            }
        }
        paths
    }

    pub fn update_recent_archives(&mut self, change: &RecentArchiveChange) {
        let mut paths = self.recent_archives();
        change.apply(&mut paths);
        if paths.is_empty() {
            self.values.remove(RECENT_ARCHIVE_BOOKMARKS);
        } else if let Some(Value::Array(bookmarks)) = self.values.get_mut(RECENT_ARCHIVE_BOOKMARKS)
        {
            bookmarks
                .retain(|record| bookmark_path(record).is_some_and(|path| paths.contains(&path)));
            if bookmarks.is_empty() {
                self.values.remove(RECENT_ARCHIVE_BOOKMARKS);
            }
        }
        if paths.is_empty() {
            self.values.remove(RECENT_ARCHIVES);
        } else {
            let values = paths.iter().map(|path| encode_native_path(path)).collect();
            self.values
                .insert(RECENT_ARCHIVES.into(), Value::Array(values));
        }
    }

    /// Keep a sandbox bookmark with its recent archive. A removed history
    /// item and its bookmark leave the settings in the same write.
    pub fn remember_recent_archive_bookmark(
        &mut self,
        path: &Path,
        bookmark: &RecentArchiveBookmark,
    ) {
        let paths = self.recent_archives();
        if bookmark.data.is_empty()
            || bookmark.data.len() > MAX_BOOKMARK_BYTES
            || !paths.iter().any(|entry| entry == path)
        {
            return;
        }
        let mut bookmarks = self
            .values
            .remove(RECENT_ARCHIVE_BOOKMARKS)
            .and_then(|value| match value {
                Value::Array(items) => Some(items),
                _ => None,
            })
            .unwrap_or_default();
        bookmarks.retain(|record| {
            bookmark_path(record).is_some_and(|entry| entry != path && paths.contains(&entry))
        });
        bookmarks.truncate(MAX_RECENT_ARCHIVES - 1);
        bookmarks.push(json!({
            "path": encode_native_path(path),
            "bookmark": super::hex_encode(&bookmark.data),
            "identity": bookmark.file_identity,
        }));
        self.values
            .insert(RECENT_ARCHIVE_BOOKMARKS.into(), Value::Array(bookmarks));
    }

    pub(crate) fn recent_archive_bookmark(&self, path: &Path) -> Option<RecentArchiveBookmark> {
        if !self.recent_archives().iter().any(|entry| entry == path) {
            return None;
        }
        self.values
            .get(RECENT_ARCHIVE_BOOKMARKS)?
            .as_array()?
            .iter()
            .take(MAX_RECENT_ARCHIVES)
            .filter(|record| bookmark_path(record).is_some_and(|entry| entry == path))
            .find_map(|record| {
                let identity = record.get("identity")?.as_str()?;
                if identity.is_empty() || identity.len() > 128 {
                    return None;
                }
                Some(RecentArchiveBookmark {
                    data: super::hex_decode(record.get("bookmark")?.as_str()?, MAX_BOOKMARK_BYTES)?,
                    file_identity: identity.to_owned(),
                })
            })
    }
}

fn bookmark_path(record: &Value) -> Option<PathBuf> {
    decode_native_path(record.get("path")?)
}

fn eligible(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    path.is_absolute()
        && path.file_name().is_some()
        && bytes.len() <= MAX_FAVORITE_PATH_BYTES
        && !bytes.contains(&0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearing_recent_archives_removes_even_a_malformed_bookmark_cache() {
        let mut settings = Settings::default();
        settings
            .values
            .insert(RECENT_ARCHIVE_BOOKMARKS.into(), json!({"bad":"record"}));
        settings.update_recent_archives(&RecentArchiveChange::Cleared);
        assert!(!settings.values.contains_key(RECENT_ARCHIVE_BOOKMARKS));
    }

    #[test]
    fn removing_or_evicting_a_recent_archive_forgets_its_bookmark() {
        let parent = std::env::temp_dir();
        let mut settings = Settings::default();
        let first = parent.join("first.zip");
        let second = parent.join("second.zip");
        for path in [&first, &second] {
            settings.update_recent_archives(&RecentArchiveChange::Opened(path.clone()));
            settings.remember_recent_archive_bookmark(
                path,
                &RecentArchiveBookmark {
                    data: b"private bookmark".to_vec(),
                    file_identity: "original archive".into(),
                },
            );
        }
        settings.update_recent_archives(&RecentArchiveChange::Removed(second.clone()));
        assert!(settings.recent_archive_bookmark(&second).is_none());
        assert!(settings.recent_archive_bookmark(&first).is_some());

        for number in 0..MAX_RECENT_ARCHIVES {
            settings.update_recent_archives(&RecentArchiveChange::Opened(
                parent.join(format!("{number}.zip")),
            ));
        }
        assert!(settings.recent_archive_bookmark(&first).is_none());
        assert!(!settings.values.contains_key(RECENT_ARCHIVE_BOOKMARKS));
    }

    #[test]
    fn keeps_only_the_latest_distinct_absolute_paths_and_tracks_moves() {
        let parent = std::env::temp_dir();
        let directory = parent.join("before");
        let mut settings = Settings::default();
        for number in 0..15 {
            settings.update_recent_archives(&RecentArchiveChange::Opened(
                directory.join(format!("{number}.zip")),
            ));
        }
        settings.update_recent_archives(&RecentArchiveChange::Opened(directory.join("5.zip")));
        settings
            .update_recent_archives(&RecentArchiveChange::Opened(PathBuf::from("relative.zip")));
        let destination = parent.join("after");
        settings.update_recent_archives(&RecentArchiveChange::Relocated {
            source: directory,
            destination: Some(destination.clone()),
        });
        let history = settings.recent_archives();
        assert_eq!(history.len(), MAX_RECENT_ARCHIVES);
        assert_eq!(history[0], destination.join("5.zip"));
        assert_eq!(history[1], destination.join("14.zip"));
        assert_eq!(history.last().unwrap(), &destination.join("3.zip"));
        assert!(history.iter().all(|path| path.starts_with(&destination)));
    }
}
