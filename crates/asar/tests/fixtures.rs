//! Archives that three versions of `@electron/asar` wrote, compared with what
//! that program read from them. The archives and the manifest are test data of
//! the repository and are not in the package, and neither is this test.

mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use arcforge_asar::{Archive, Data, Kind};
use support::{changed, open, paths, read_at, sha, stored};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/asar")
        .join(name)
}

const ARCHIVES: [&str; 4] = ["app.asar", "v3.2.asar", "v3.0.asar", "unpacked.asar"];

/// The size and the SHA-256 of each file, `folder` and `link` for the rest.
fn contents(archive: &Archive, bytes: &[u8]) -> BTreeMap<String, String> {
    let of = |index: usize| match archive.entries()[index].kind() {
        Kind::Folder => "folder".into(),
        Kind::Link(_) => "link".into(),
        _ => {
            let path = archive.path(index).unwrap();
            let data = if archive.data(index) == Some(Data::Unpacked) {
                std::fs::read(fixture("unpacked.asar.unpacked").join(path)).unwrap()
            } else {
                read_at(archive, bytes, index).unwrap()
            };
            format!("{} {}", data.len(), sha(&data))
        }
    };
    paths(archive).into_iter().zip((0..).map(of)).collect()
}

#[test]
fn archives_of_the_asar_program_have_what_it_reads() {
    let manifest = std::fs::read_to_string(fixture("manifest.txt")).unwrap();
    for name in ARCHIVES {
        let bytes = std::fs::read(fixture(name)).unwrap();
        let archive = open(&bytes);
        let mut wanted = BTreeMap::new();
        for line in manifest.lines() {
            let mut fields = line.splitn(3, ' ');
            let kind = fields.next().unwrap();
            if fields.next() != Some(name) {
                continue;
            }
            let rest = fields.next().unwrap_or_default();
            match kind {
                "entry" => {
                    let path = rest.splitn(3, ' ').nth(2).unwrap();
                    let facts = rest.strip_suffix(path).unwrap().trim_end();
                    wanted.insert(path.to_owned(), facts.to_owned());
                }
                "folder" | "link" => {
                    wanted.insert(rest.to_owned(), kind.to_owned());
                }
                _ => {}
            }
        }
        assert!(wanted.len() > 2, "{name}");
        assert_eq!(contents(&archive, &bytes), wanted, "{name}");
        assert_eq!(archive.read_only(), None, "{name}");
    }
}

#[test]
fn an_archive_of_the_asar_program_is_the_same_after_no_change() {
    for name in ARCHIVES {
        let bytes = std::fs::read(fixture(name)).unwrap();
        let new = changed(&bytes, |_, _| {}).unwrap();
        assert!(new == bytes, "{name}");
        let list = stored(&bytes).0;
        assert!(list.starts_with(r#"{"files":"#));
    }
}

#[test]
fn a_change_of_one_file_keeps_the_others() {
    for name in ARCHIVES {
        let bytes = std::fs::read(fixture(name)).unwrap();
        let archive = open(&bytes);
        let mut wanted = contents(&archive, &bytes);
        let index = (0..archive.entries().len())
            .find(|&index| matches!(archive.data(index), Some(Data::Inside(place)) if !place.is_empty()))
            .unwrap();
        wanted.remove(&archive.path(index).unwrap());
        wanted.insert("Привет \"1\"".into(), format!("3 {}", sha(b"new")));
        let new = changed(&bytes, |_, changes| {
            changes
                .remove(index)
                .add_file("Привет \"1\"", 3, false, b"new".to_vec());
        })
        .unwrap();
        assert_eq!(contents(&open(&new), &new), wanted, "{name}");
    }
}
