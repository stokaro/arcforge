//! Parts with the names that the program `split` gives (#1119).
use super::*;
use crate::archive::{WorkProgressSink, join_parts};

fn text() -> Vec<u8> {
    (0..90)
        .flat_map(|n| format!("line {n}\n").into_bytes())
        .collect()
}

fn paths(snapshot: &ArchiveSnapshot) -> Vec<&str> {
    let names = snapshot.entries.iter();
    names.map(|entry| &*entry.name.display).collect()
}

#[test]
fn an_archive_opens_from_any_part_that_split_made() {
    let whole = zip(&[("notes.txt", &text()), ("b.txt", b"second")]);
    let size = whole.len().div_ceil(3);
    let letters = |n: usize| ["aa", "ab", "ac"][n].to_owned();
    let names: [(&str, &dyn Fn(usize) -> String); 8] = [
        ("backup.zip.", &letters),
        ("backup.zip-", &letters),
        ("backup.zip.part_", &letters),
        ("backup.zip", &letters),
        ("x", &letters),
        ("backup.zip.", &|n| format!("aa{}", ["a", "b", "c"][n])),
        ("backup.zip.", &|n| format!("{n:02}")),
        ("backup.zip.", &|n| format!("{n:03}")),
    ];
    for (prefix, end) in names {
        let folder = Folder::new();
        let parts: Vec<_> = whole
            .chunks(size)
            .enumerate()
            .map(|(n, part)| folder.write(&format!("{prefix}{}", end(n)), part))
            .collect();
        for part in &parts {
            let doc = open(part, &budget(), None).unwrap();
            assert_eq!(paths(&doc), ["notes.txt", "b.txt"], "{}", part.display());
            assert_eq!(read_entry(&doc, 0).unwrap(), text());
        }
        // The file that they make is the one that was split.
        let joined = folder.0.join("joined");
        let cancel = CancellationToken::new();
        join_parts(
            &parts[1],
            &joined,
            None,
            &cancel,
            &WorkProgressSink::default(),
        )
        .unwrap();
        assert!(fs::read(&joined).unwrap() == whole);
        // The part that is missing has its name in the message.
        fs::remove_file(&parts[1]).unwrap();
        if prefix.ends_with('.') && end(1) == "ab" {
            let error = open(&parts[0], &budget(), None).unwrap_err();
            assert!(error.to_string().contains("backup.zip.ab"), "{error}");
        }
    }
}

/// `split -n` gives the number of the parts, and the last one has the rest.
#[test]
fn a_last_part_with_the_rest_belongs_to_the_set() {
    let whole = zip(&[("notes.txt", &text())]);
    for count in 2..8 {
        let folder = Folder::new();
        let size = whole.len() / count;
        let mut last = PathBuf::new();
        for n in 0..count {
            let end = if n + 1 == count {
                whole.len()
            } else {
                size * (n + 1)
            };
            let name = format!("backup.zip.a{}", char::from(b'a' + n as u8));
            last = folder.write(&name, &whole[size * n..end]);
        }
        for part in [folder.0.join("backup.zip.aa"), last] {
            let doc = open(&part, &budget(), None).unwrap();
            assert_eq!(paths(&doc), ["notes.txt"], "{count} {}", part.display());
        }
    }
}

/// After `yz` comes `zaaa`: more than 650 parts are not cut off there.
#[test]
fn a_set_of_many_parts_is_read_to_its_end() {
    for letters in [true, false] {
        let folder = Folder::new();
        let whole = zip(&[("notes.txt", &text())]);
        let short = if letters { 650 } else { 90 };
        assert!(whole.len() > short + 5);
        let mut last = PathBuf::new();
        for (n, byte) in whole.iter().enumerate() {
            let letter = |n: usize| char::from(b'a' + (n % 26) as u8);
            let long = n.wrapping_sub(short);
            let end = match (letters, n < short) {
                (true, true) => format!("{}{}", letter(n / 26), letter(n)),
                (true, false) => {
                    format!(
                        "z{}{}{}",
                        letter(long / 676),
                        letter(long / 26),
                        letter(long)
                    )
                }
                (false, true) => format!("{n:02}"),
                (false, false) => format!("9{long:03}"),
            };
            last = folder.write(&format!("backup.zip.{end}"), &[*byte]);
        }
        let first = if letters {
            "backup.zip.aa"
        } else {
            "backup.zip.00"
        };
        for part in [&folder.0.join(first), &last] {
            let doc = open(part, &budget(), None).unwrap();
            assert_eq!(paths(&doc), ["notes.txt"], "{}", part.display());
        }
    }
}

/// Two archives of their own can have such names as well.
#[test]
fn archives_with_the_names_of_parts_open_alone() {
    let folder = Folder::new();
    let first = zip(&[("monday.txt", &text())]);
    let second = zip(&[("tuesday.txt", b"short")]);
    for (one, two) in [("logs-00", "logs-01"), ("logs.aa", "logs.ab")] {
        let one = folder.write(one, &first);
        let two = folder.write(two, &second);
        assert_eq!(paths(&open(&one, &budget(), None).unwrap()), ["monday.txt"]);
        assert_eq!(
            paths(&open(&two, &budget(), None).unwrap()),
            ["tuesday.txt"]
        );
    }
    // A name that only looks like that of a part says nothing about parts.
    for name in ["story.txt", "song.au", "book.aa", "notes"] {
        let error = open(&folder.write(name, b"no archive"), &budget(), None).unwrap_err();
        assert!(!error.to_string().contains("missing"), "{name}: {error}");
    }
}
