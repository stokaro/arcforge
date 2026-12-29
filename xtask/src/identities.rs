//! Linux makes up the inode numbers of FAT, exFAT and some network volumes,
//! and gives a file another one after it was closed (#1134). So the core
//! recognizes a closed file by the rule in `archive/stamp.rs`, and an inode
//! number is compared only while both files are open. This keeps the places
//! that read one in a list, so that a new one is a decision.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::Result;

const SOURCES: &str = "crates/core/src";

/// How often each file reads an inode number, and why that is safe.
const READERS: &[(&str, usize, &str)] = &[
    ("access.rs", 1, "macOS keeps the numbers"),
    ("archive/destination.rs", 5, "both are open"),
    ("archive/extraction.rs", 6, "a name and the open item"),
    ("archive/extraction_disk_names.rs", 2, "with stamp::Facts"),
    ("archive/extraction_links.rs", 1, "with stamp::Facts"),
    ("archive/extraction_mc.rs", 4, "a name and the open file"),
    (
        "archive/extraction_stage.rs",
        3,
        "a name and the open folder",
    ),
    ("archive/folder.rs", 4, "the open files of a test"),
    ("archive/inputs.rs", 1, "with stamp::Facts"),
    ("archive/network_flush.rs", 1, "the root folder of a volume"),
    ("archive/network_times.rs", 3, "right after it was opened"),
    (
        "archive/placement.rs",
        1,
        "macOS only, a changed number invalidates consent to replace",
    ),
    (
        "archive/provider/rewrite/metadata/binding.rs",
        1,
        "left out where it does not last",
    ),
    (
        "archive/retained.rs",
        2,
        "macOS only, a new file number prevents selection",
    ),
    ("archive/source/named.rs", 1, "a name and the open file"),
    ("archive/source/sidecar.rs", 2, "stamp::FileKey"),
    (
        "archive/source/state.rs",
        1,
        "left out where it does not last",
    ),
    ("archive/stamp.rs", 1, "macOS keeps the numbers"),
    (
        "archive/temporary/copy.rs",
        1,
        "left out where it does not last",
    ),
    (
        "archive/temporary/copy/macos.rs",
        1,
        "macOS looks up owners through /.vol while the file remains open",
    ),
    (
        "archive/temporary/private.rs",
        2,
        "right after it was opened",
    ),
    (
        "archive/temporary/save.rs",
        2,
        "left out where it does not last",
    ),
    (
        "archive/temporary/session.rs",
        2,
        "a name and the open folder",
    ),
];

pub fn check(root: &Path) -> Result<()> {
    let mut found = BTreeMap::new();
    count(&root.join(SOURCES), "", &mut found)?;
    let known: BTreeMap<_, _> = READERS
        .iter()
        .map(|&(file, times, _)| (file.to_owned(), times))
        .collect();
    let differ: Vec<String> = found
        .iter()
        .filter(|(file, times)| known.get(*file) != Some(*times))
        .map(|(file, times)| format!("{SOURCES}/{file} reads {times}"))
        .chain(
            known
                .keys()
                .filter(|file| !found.contains_key(*file))
                .map(|file| format!("{SOURCES}/{file} reads none")),
        )
        .collect();
    if differ.is_empty() {
        println!("inode numbers: {} files read one, as listed", found.len());
        return Ok(());
    }
    Err(format!(
        "the list of what reads an inode number in xtask/src/identities.rs is out of date:\n{}\nA file on FAT has another number after it was closed. Compare a closed file with FileMark or Facts of crates/core/src/archive/stamp.rs; list the place if both files are open.",
        differ.join("\n")
    )
    .into())
}

fn count(folder: &Path, within: &str, found: &mut BTreeMap<String, usize>) -> Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.contains("tests") {
            continue;
        }
        let path = format!("{within}{name}");
        if entry.file_type()?.is_dir() {
            count(&entry.path(), &format!("{path}/"), found)?;
        } else if name.ends_with(".rs") {
            let times = fs::read_to_string(entry.path())?.matches(".ino()").count();
            if times > 0 {
                found.insert(path, times);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_core_compares_inode_numbers_only_where_it_is_listed() {
        check(&crate::workspace_root().unwrap()).unwrap();
    }

    #[test]
    fn a_new_comparison_is_found() {
        let root = std::env::temp_dir().join(format!("arcforge-identities-{}", std::process::id()));
        let folder = root.join(SOURCES).join("archive");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("new.rs"), "a.ino() == b.ino()").unwrap();
        fs::write(folder.join("new_tests.rs"), "a.ino()").unwrap();
        let refused = check(&root).unwrap_err().to_string();
        fs::remove_dir_all(&root).unwrap();
        assert!(refused.contains("archive/new.rs reads 2"), "{refused}");
        assert!(!refused.contains("new_tests.rs"), "{refused}");
        assert!(refused.contains("archive/stamp.rs reads none"), "{refused}");
    }
}
