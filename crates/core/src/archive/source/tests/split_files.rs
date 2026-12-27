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
    let names: [(&str, &dyn Fn(usize) -> String); 9] = [
        ("backup.zip.", &letters),
        ("backup.zip-", &letters),
        ("backup.zip.part_", &letters),
        ("backup.zip", &letters),
        ("x", &letters),
        ("backup.zip.", &|n| format!("aa{}", ["a", "b", "c"][n])),
        ("backup.zip.", &|n| format!("{n:02}")),
        ("backup.zip.", &|n| format!("{n:03}")),
        ("backup.zip.", &|n| format!("{:02}", n + 1)),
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
        // Without the second part nothing says that this is a set.
        fs::remove_file(&parts[1]).unwrap();
        if end(2) == "002" {
            continue;
        }
        let alone = folder.write("mine", &fs::read(&parts[2]).unwrap());
        assert_eq!(
            open(&parts[2], &budget(), None).unwrap_err(),
            open(&alone, &budget(), None).unwrap_err()
        );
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
            last = folder.write(&format!("x{end}"), &[*byte]);
        }
        let first = if letters { "xaa" } else { "x00" };
        for part in [&folder.0.join(first), &last] {
            let doc = open(part, &budget(), None).unwrap();
            assert_eq!(paths(&doc), ["notes.txt"], "{}", part.display());
        }
    }
}

fn neighbors(doc: &ArchiveSnapshot) -> Option<usize> {
    doc.location.as_ref().unwrap().layers[0].neighbors
}

/// Archives of their own can have such names as well, with any sizes. The
/// joined parts are a choice then.
#[test]
fn a_complete_archive_opens_alone_and_not_as_a_part() {
    use std::io::Write as _;
    let stored = |n: usize| zip(&[(&*format!("day{n}.txt"), &text()), ("same.txt", b"x")]);
    let packed = |n: usize| {
        let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gzip.write_all(format!("The data of day {n}.\n").as_bytes())
            .unwrap();
        gzip.finish().unwrap()
    };
    for names in [
        ["db-00", "db-01", "db-02"],
        ["logs.aa", "logs.ab", "logs.ac"],
        ["disk.000", "disk.001", "disk.002"],
    ] {
        for archives in [&stored as &dyn Fn(usize) -> Vec<u8>, &packed] {
            let folder = Folder::new();
            for (n, name) in names.iter().enumerate() {
                folder.write(name, &archives(n));
            }
            for (n, name) in names.iter().enumerate() {
                let path = folder.0.join(name);
                let doc = open(&path, &budget(), None).unwrap();
                let mine = open(&folder.write("mine", &archives(n)), &budget(), None).unwrap();
                assert_eq!(read_entry(&doc, 0).unwrap(), read_entry(&mine, 0).unwrap());
                assert_eq!(doc.entries.len(), mine.entries.len(), "{name}");
                assert_eq!(doc.entries[0].size, mine.entries[0].size, "{name}");
                assert_eq!(neighbors(&doc), Some(3), "{name}");
                let split = |choice: &Interpretation| choice.id == SPLIT_CHOICE;
                let choices = &doc.location.as_ref().unwrap().layers[0].alternatives;
                assert!(choices.iter().any(split), "{name}");
                // The data of gzip files one behind the other is one stream.
                if let Ok(joined) = open(&path, &budget(), Some(SPLIT_CHOICE)) {
                    let all = String::from_utf8(read_entry(&joined, 0).unwrap()).unwrap();
                    assert_eq!(all.lines().count(), 3, "{all}");
                }
            }
        }
    }
    // Of two archives the second one can be shorter.
    let folder = Folder::new();
    let one = folder.write("logs-00", &zip(&[("monday.txt", &text())]));
    let two = folder.write("logs-01", &zip(&[("tuesday.txt", b"short")]));
    assert_eq!(paths(&open(&one, &budget(), None).unwrap()), ["monday.txt"]);
    assert_eq!(
        paths(&open(&two, &budget(), None).unwrap()),
        ["tuesday.txt"]
    );
}

/// The first part of a stream has its header, and that of a TAR its first
/// files. Both end too early.
#[test]
fn a_first_part_that_ends_too_early_is_joined() {
    use std::io::Write as _;
    let noise: Vec<u8> = (0..60_000u32)
        .map(|n| (n.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gzip.write_all(&noise).unwrap();
    let gzip = gzip.finish().unwrap();
    for count in [2, 3, 7] {
        for names in ["data.gz.", "data-"] {
            let folder = Folder::new();
            // Each of the first parts has one byte of the rest, as the parts
            // of `split -n` have.
            let (size, rest) = (gzip.len() / count, gzip.len() % count);
            let mut at = 0;
            for n in 0..count {
                let end = at + size + usize::from(n < rest);
                folder.write(&format!("{names}{n:02}"), &gzip[at..end]);
                at = end;
            }
            for n in [0, count - 1] {
                let path = folder.0.join(format!("{names}{n:02}"));
                let doc = open(&path, &budget(), None).unwrap();
                assert!(read_entry(&doc, 0).unwrap() == noise, "{count} {names} {n}");
                assert_eq!(neighbors(&doc), None);
            }
        }
    }
}

/// A disk image can start with a complete compressed file, and more follows.
#[test]
fn a_first_part_with_a_complete_stream_at_its_start_is_joined() {
    let image = include_bytes!("../../../../../../tests/fixtures/disk/udbz.dmg");
    let whole = Folder::new();
    let wanted = open(&whole.write("disk.dmg", image), &budget(), None).unwrap();
    let folder = Folder::new();
    for (n, part) in image.chunks(image.len().div_ceil(3)).enumerate() {
        folder.write(&format!("disk.dmg.0{n}"), part);
    }
    let doc = open(&folder.0.join("disk.dmg.00"), &budget(), None).unwrap();
    assert_eq!(doc.capabilities().format.id, "dmg");
    assert_eq!(paths(&doc), paths(&wanted));
}

/// The files beside a damaged one cannot repair it. A wrong checksum is no
/// early end.
#[test]
fn a_damaged_file_among_others_stays_alone() {
    use std::io::Write as _;
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gzip.write_all(&text()).unwrap();
    let mut gzip = gzip.finish().unwrap();
    let check = gzip.len() - 8;
    gzip[check] ^= 1;
    let locked = include_bytes!("../../../../../../tests/fixtures/arj/locked.arj");
    for (archive, format) in [(&gzip[..], "gzip"), (locked, "arj")] {
        let folder = Folder::new();
        let names = ["db-00", "db-01", "db-02"];
        for name in names {
            folder.write(name, archive);
        }
        for name in names {
            let doc = open(&folder.0.join(name), &budget(), None).unwrap();
            let layer = &doc.location.as_ref().unwrap().layers[0];
            assert_eq!(layer.interpretation.id, format!("{format}@0"), "{name}");
            assert_eq!(layer.neighbors, Some(3), "{name}");
        }
    }
}

/// The first volume of a set lacks the next one, also when it is whole.
#[test]
fn the_parts_of_an_archive_with_another_problem_are_joined() {
    let folder = Folder::new();
    let locked = include_bytes!("../../../../../../tests/fixtures/arj/locked.arj");
    let wanted = open(&folder.write("whole.arj", locked), &budget(), None).unwrap();
    let names = ["w.aa", "w.ab", "w.ac"];
    for (name, part) in names.iter().zip(locked.chunks(locked.len().div_ceil(3))) {
        folder.write(name, part);
    }
    for name in names {
        let doc = open(&folder.0.join(name), &budget(), None).unwrap();
        assert_eq!(paths(&doc), paths(&wanted), "{name}");
    }
}

/// A file with such a name and without a first part says nothing about parts.
#[test]
fn a_name_alone_is_no_reason_to_look_for_parts() {
    let folder = Folder::new();
    let alone = |name: &str| {
        let error = open(&folder.write(name, b"no archive"), &budget(), None).unwrap_err();
        assert_eq!(error, crate::archive::registry::unrecognized(), "{name}");
        fs::remove_file(folder.0.join(name)).unwrap();
    };
    for name in [
        "backup.ab",
        "story.txt",
        "song.au",
        "book.aa",
        "notes",
        "log-07",
        "x.ac",
    ] {
        alone(name);
    }
    // The files of a program in several languages.
    folder.write("lang_aa", b"no archive");
    folder.write("lang_ab", b"no archive");
    alone("lang_fr");
    // Texts in a row are no archive together either.
    for name in ["log-00", "log-01", "log-02"] {
        folder.write(name, b"no archive");
    }
    alone("log-01");
    alone("log-03");
}
