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

/// A TAR has nothing at its start but the header of its first file, so the last
/// part of one can be a complete TAR.
#[test]
fn the_rest_of_an_archive_is_no_archive_of_its_own() {
    let names = ["db-00", "db-01", "db-02"];
    let tar = |names: &[&str]| {
        let mut bytes = Vec::new();
        for name in names {
            let mut header = [0; 512];
            header[..name.len()].copy_from_slice(name.as_bytes());
            header[100..107].copy_from_slice(b"0000644");
            header[124..135].copy_from_slice(b"00000001750");
            header[148..156].fill(b' ');
            header[156] = b'0';
            header[257..265].copy_from_slice(b"ustar\x0000");
            let sum: u32 = header.iter().copied().map(u32::from).sum();
            header[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
            bytes.extend(header);
            bytes.extend([b'x'; 1000]);
            bytes.resize(bytes.len().next_multiple_of(512), 0);
        }
        bytes.resize(bytes.len() + 1024, 0);
        bytes
    };
    let cpio = |names: &[&str]| {
        let mut bytes = Vec::new();
        for (name, data) in names
            .iter()
            .map(|name| (*name, 100))
            .chain([("TRAILER!!!", 0)])
        {
            bytes.extend(b"070701");
            for field in [
                1,
                0o100_644,
                0,
                0,
                1,
                0,
                data,
                0,
                0,
                0,
                0,
                name.len() + 1,
                0,
            ] {
                bytes.extend(format!("{field:08x}").bytes());
            }
            bytes.extend(name.bytes().chain([0]));
            bytes.resize(bytes.len().next_multiple_of(4), 0);
            bytes.resize(bytes.len() + data, b'x');
        }
        bytes
    };
    let files = ["a", "b", "c", "d", "e", "f", "g"];
    type Make<'a> = &'a dyn Fn(&[&str]) -> Vec<u8>;
    let cases: [(Make<'_>, usize); 2] = [(&tar, 512 + 1024), (&cpio, 112 + 100)];
    for (make, item) in cases {
        let whole = make(&files);
        let folder = Folder::new();
        for (n, name) in names.iter().enumerate() {
            let end = if n == 2 {
                whole.len()
            } else {
                (n + 1) * 3 * item
            };
            folder.write(name, &whole[n * 3 * item..end]);
        }
        for name in names {
            let doc = open(&folder.0.join(name), &budget(), None).unwrap();
            assert_eq!(paths(&doc), files, "{name}");
            assert!(doc.session.damage().is_none(), "{name}");
        }
        // Archives of one day each.
        let days = [&files[..3], &files[3..6], &files[6..]];
        for (name, files) in names.iter().zip(days) {
            folder.write(name, &make(files));
        }
        for (name, files) in names.iter().zip(days) {
            let doc = open(&folder.0.join(name), &budget(), None).unwrap();
            assert_eq!(paths(&doc), files, "{name}");
            assert_eq!(neighbors(&doc), Some(3), "{name}");
        }
    }
}

/// The joined file is damaged as well, and has more to read.
#[test]
fn a_set_with_a_damaged_item_is_joined() {
    use std::io::Read as _;
    let mut image = Vec::new();
    let packed = include_bytes!("../../../../../../tests/fixtures/disk/ext4-default.img.gz");
    flate2::read::GzDecoder::new(&packed[..])
        .read_to_end(&mut image)
        .unwrap();
    // A changed name makes the checksum of its folder wrong.
    let whole = Folder::new();
    let sound = open(&whole.write("disk", &image), &budget(), None).unwrap();
    let names = paths(&sound);
    let name = names.iter().map(|name| name.rsplit('/').next().unwrap());
    let name = name.max_by_key(|name| name.len()).unwrap().as_bytes();
    let at = image.windows(name.len()).position(|bytes| bytes == name);
    image[at.unwrap()] ^= 1;
    let wanted = open(&whole.write("damaged", &image), &budget(), None).unwrap();
    assert!(wanted.session.damage().is_some());
    let folder = Folder::new();
    let ends = ["aa", "ab", "ac", "ad"];
    for (end, part) in ends.iter().zip(image.chunks(image.len().div_ceil(4))) {
        folder.write(&format!("disk.{end}"), part);
    }
    for end in ends {
        let doc = open(&folder.0.join(format!("disk.{end}")), &budget(), None).unwrap();
        assert_eq!(paths(&doc), paths(&wanted), "{end}");
        let sound = |doc: &ArchiveSnapshot| {
            let rows = doc.entries.iter();
            rows.filter(|row| row.warnings.is_empty()).count()
        };
        assert_eq!(sound(&doc), sound(&wanted), "{end}");
    }
}

/// All files of a disk image can be in its first part. The others are no
/// archives then, and belong to it all the same.
#[test]
fn the_empty_end_of_an_image_belongs_to_it() {
    use std::io::Read as _;
    let mut image = Vec::new();
    let packed = include_bytes!("../../../../../../tests/fixtures/disk/fat16.img.gz");
    flate2::read::GzDecoder::new(&packed[..])
        .read_to_end(&mut image)
        .unwrap();
    let folder = Folder::new();
    let wanted = open(&folder.write("whole", &image), &budget(), None).unwrap();
    let names = ["disk.001", "disk.002", "disk.003"];
    for (name, part) in names.iter().zip(image.chunks(image.len().div_ceil(3))) {
        folder.write(name, part);
    }
    for name in names {
        let doc = open(&folder.0.join(name), &budget(), None).unwrap();
        assert_eq!(paths(&doc), paths(&wanted), "{name}");
    }
}

/// Numbers from one with three digits are also the names of the disks of a set.
#[test]
fn a_complete_archive_with_a_number_opens_alone() {
    let folder = Folder::new();
    let names = ["seq.001", "seq.002", "seq.003"];
    for (n, name) in names.iter().enumerate() {
        folder.write(name, &zip(&[(&*format!("{n}.txt"), &text())]));
    }
    for (n, name) in names.iter().enumerate() {
        let doc = open(&folder.0.join(name), &budget(), None).unwrap();
        assert_eq!(paths(&doc), [format!("{n}.txt")]);
        assert_eq!(neighbors(&doc), Some(3));
    }
    // What is beside them is no part of the first one.
    let length = fs::metadata(folder.0.join("seq.001")).unwrap().len();
    let notes = folder.write("seq.002", &vec![b'n'; length as usize]);
    let error = open(&notes, &budget(), None).unwrap_err();
    assert!(matches!(error, ArchiveError::Unsupported(_)), "{error:?}");
}

/// Reading all of a large backup only to find its end would take minutes.
#[test]
fn the_end_of_a_compressed_file_is_found_without_reading_it() {
    use crate::archive::stream::{CompressWriter, StreamFormat, StreamWriteOptions};
    use std::io::Write as _;
    let pack = |format, data: &[u8]| {
        let options = StreamWriteOptions { format, level: 1 };
        let mut writer = CompressWriter::new(&options, Vec::new(), None).unwrap();
        writer.write_all(data).unwrap();
        writer.finish().unwrap()
    };
    let noise: Vec<u8> = (0..300_000u32)
        .flat_map(|n| n.wrapping_mul(2_654_435_761).to_le_bytes())
        .collect();
    for format in [StreamFormat::Gzip, StreamFormat::Xz, StreamFormat::Zstd] {
        let folder = Folder::new();
        let packed = pack(format, &noise);
        folder.write("log.01", &pack(format, b"another day"));
        let path = folder.write("log.00", &packed);
        let doc = open(&path, &budget(), None).unwrap();
        assert_eq!(neighbors(&doc), Some(2), "{format:?}");
        let read = doc.bytes_read_opening().unwrap();
        assert!(read < packed.len() as u64 / 2, "{format:?}: {read}");
        // Other data behind it says nothing, so its end is looked for.
        folder.write("log.01", b"a text");
        let doc = open(&path, &budget(), None).unwrap();
        assert_eq!(neighbors(&doc), Some(2), "{format:?}");
        for (name, part) in ["log.00", "log.01"]
            .iter()
            .zip(packed.chunks(packed.len() - 9))
        {
            folder.write(name, part);
        }
        let doc = open(&path, &budget(), None).unwrap();
        assert_eq!(read_entry(&doc, 0).unwrap(), noise, "{format:?}");
    }
}

/// The answer about a file that is no archive names what its set lacks.
#[test]
fn a_part_without_the_next_one_says_so() {
    let folder = Folder::new();
    let whole = zip(&[("notes.txt", &text())]);
    let parts = ["x.aa", "x.ab", "x.ac", "x.ad"];
    for (name, part) in parts.iter().zip(whole.chunks(whole.len().div_ceil(4))) {
        folder.write(name, part);
    }
    fs::remove_file(folder.0.join("x.ac")).unwrap();
    let path = folder.0.join("x.ab");
    let error = open(&path, &budget(), None).unwrap_err();
    let diagnosis = crate::archive::diagnose_open(&path, &error);
    assert_eq!(diagnosis.failure.exit_code(), 6);
    let sentence =
        "Its name is the one of part 2 of a file that starts with “x.aa”, and “x.ac” is missing.";
    assert!(diagnosis.explanation().ends_with(sentence), "{diagnosis:?}");
    // A compressed file opens without a look at its end.
    let mut packed = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3];
    packed.resize(500, 7);
    folder.write("x.aa", &packed);
    let doc = open(&folder.0.join("x.aa"), &budget(), None).unwrap();
    let missing =
        |doc: &ArchiveSnapshot| doc.warnings.iter().any(|w| w.contains("“x.ac” is missing"));
    assert!(missing(&doc), "{:?}", doc.warnings);
    // Files of one day each start alike.
    folder.write("x.ab", &packed);
    let doc = open(&folder.0.join("x.aa"), &budget(), None).unwrap();
    assert!(!missing(&doc), "{:?}", doc.warnings);
    drop(doc);
    folder.write("x.ab", b"a text");
    // Texts with such names are no parts of anything.
    folder.write("x.aa", b"a text");
    assert_eq!(crate::archive::diagnose_open(&path, &error).hint, None);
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

/// An installer in parts opens as the one in a file does, from each of them.
#[test]
fn an_installer_in_parts_opens_as_one() {
    let samples: [(&str, &[u8]); 6] = [
        (
            "nsis",
            include_bytes!("../../../../../../tests/fixtures/nsis/solid-lzma.bin"),
        ),
        (
            "wise",
            include_bytes!("../../../../../../tests/fixtures/installers/wise.exe"),
        ),
        (
            "install4j",
            include_bytes!("../../../../../../tests/fixtures/installers/install4j.exe"),
        ),
        (
            "install4j",
            include_bytes!("../../../../../../tests/fixtures/installers/install4j.sh"),
        ),
        (
            "createinstall",
            include_bytes!("../../../../../../tests/fixtures/installers/createinstall.exe"),
        ),
        (
            "inno",
            include_bytes!("../../../../../../tests/fixtures/inno/plain-table.bin"),
        ),
    ];
    for (format, bytes) in samples {
        for names in [
            ["setup.exe.001", "setup.exe.002", "setup.exe.003"],
            ["setup.exe.aa", "setup.exe.ab", "setup.exe.ac"],
        ] {
            let folder = Folder::new();
            let whole = open(&folder.write("whole.exe", bytes), &budget(), None).unwrap();
            assert_eq!(whole.capabilities().format.id, format);
            for (name, part) in names.iter().zip(bytes.chunks(bytes.len().div_ceil(3))) {
                folder.write(name, part);
            }
            for name in names {
                let doc = open(&folder.0.join(name), &budget(), None).unwrap();
                assert_eq!(doc.capabilities().format.id, format, "{name}");
                assert_eq!(paths(&doc), paths(&whole), "{format} {name}");
                for entry in &whole.entries {
                    let wanted = read_entry(&whole, entry.id).ok();
                    assert_eq!(read_entry(&doc, entry.id).ok(), wanted, "{format} {name}");
                }
                let capabilities = doc.capabilities();
                assert!(!capabilities.supports(ArchiveCapability::ReplaceArchive));
                doc.check_backing().unwrap();
            }
            // A part that changes is found, also behind the private copy.
            let doc = open(&folder.0.join(names[0]), &budget(), None).unwrap();
            replace(&folder.0.join(names[1]), b"another part");
            assert!(doc.check_backing().is_err(), "{format}");
        }
    }
}

/// Programs with data behind them that are only named like parts open alone.
#[test]
fn installers_with_numbers_open_alone() {
    let folder = Folder::new();
    let bytes = include_bytes!("../../../../../../tests/fixtures/installers/wise.exe");
    for name in ["tool.001", "tool.002", "tool.003"] {
        folder.write(name, bytes);
    }
    for name in ["tool.001", "tool.002", "tool.003"] {
        let doc = open(&folder.0.join(name), &budget(), None).unwrap();
        assert_eq!(doc.capabilities().format.id, "wise");
        let layers = &doc.location.as_ref().unwrap().layers;
        assert_eq!(layers[0].neighbors, Some(3), "{name}");
    }
}

/// Nearly every set ends with a part that is shorter. Without one, a format that
/// does not say where it ends can lack the last part.
#[test]
fn parts_of_one_length_can_lack_the_last_one() {
    let folder = Folder::new();
    let mut seed = 7_u32;
    let data: Vec<u8> = (0..90_000)
        .map(|_| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) as u8
        })
        .collect();
    let mut packed = Vec::new();
    let mut encoder = flate2::write::GzEncoder::new(&mut packed, flate2::Compression::fast());
    encoder.write_all(&data).unwrap();
    encoder.finish().unwrap();
    for (number, part) in packed.chunks(20_000).enumerate() {
        folder.write(&format!("log.gz.{:03}", number + 1), part);
    }
    let path = folder.0.join("log.gz.001");
    let has_warning = || {
        let doc = open(&path, &budget(), None).unwrap();
        doc.warnings
            .iter()
            .any(|w| w.contains("missing at the end"))
    };
    assert!(!has_warning());
    fs::remove_file(folder.0.join("log.gz.005")).unwrap();
    assert!(has_warning());
}

/// The next backup can still be written while a complete one opens. A part of the
/// same archive cannot.
#[test]
fn a_neighbor_may_change_while_a_complete_archive_opens() {
    let bytes = zip(&[("a.txt", &[b'a'; 3000])]);
    let half = bytes.len().div_ceil(2);
    for (parts, is_complete) in [
        ([&bytes[..], &bytes[..]], true),
        ([&bytes[..half], &bytes[half..]], false),
    ] {
        let folder = Folder::new();
        let paths = ["backup.001", "backup.002"].map(|name| folder.0.join(name));
        for (path, part) in paths.iter().zip(parts) {
            fs::write(path, part).unwrap();
        }
        let neighbor = paths[1].clone();
        // The first look at the file finds its neighbors.
        let (opens, guard) = on_open_of("backup.001", 2, move |_| {
            fs::write(&neighbor, b"longer than before, and other data").unwrap();
        });
        let opened = open(&paths[0], &budget(), None);
        drop(guard);
        assert!(opens.load(Ordering::SeqCst) >= 2);
        match opened {
            Ok(doc) => assert!(is_complete && doc.entries.len() == 1),
            Err(error) => assert!(
                !is_complete && error == ArchiveError::SourceChanged,
                "{error:?}"
            ),
        }
    }
}

#[test]
fn a_shared_budget_does_not_recheck_parts_of_an_earlier_open() {
    let folder = Folder::new();
    let bytes = zip(&[("a.txt", &text())]);
    let (a, b) = bytes.split_at(bytes.len() / 2);
    let first = folder.write("set.001", a);
    let last = folder.write("set.002", b);
    let other = folder.write("other.zip", &bytes);
    let shared = budget();
    let snapshot = open(&first, &shared, None).unwrap();
    let used = shared.usage().read_bytes;
    fs::write(last, b"changed").unwrap();
    assert!(snapshot.check_backing().is_err());
    let independent = open(&other, &shared, None).unwrap();
    assert_eq!(paths(&independent), ["a.txt"]);
    assert!(shared.usage().read_bytes > used);
}

#[test]
fn concurrent_opens_with_a_shared_budget_forget_only_their_own_neighbors() {
    use std::sync::mpsc::channel;

    let folder = Folder::new();
    let bytes = zip(&[("a.txt", &text())]);
    let first = folder.write("first.001", &bytes);
    folder.write("first.002", &bytes);
    let second = folder.write("second.001", &bytes);
    folder.write("second.002", &bytes);
    let shared = budget();
    // Both opens discover their neighbors before either file opens alone.
    // Finish the first open while the second still holds its list of parts.
    let (start, started) = channel();
    let (ready, discovered) = channel();
    let (finish, finished) = channel();
    std::thread::scope(|scope| {
        let other = shared.clone();
        let worker = scope.spawn(move || {
            started.recv_timeout(Duration::from_secs(30)).unwrap();
            let (_, _guard) = on_open_of("second.001", 2, move |_| {
                ready.send(()).unwrap();
                finished.recv_timeout(Duration::from_secs(30)).unwrap();
            });
            assert_eq!(paths(&open(&second, &other, None).unwrap()), ["a.txt"]);
        });
        let (_, _guard) = on_open_of("first.001", 2, move |_| {
            start.send(()).unwrap();
            discovered.recv_timeout(Duration::from_secs(30)).unwrap();
        });
        assert_eq!(paths(&open(&first, &shared, None).unwrap()), ["a.txt"]);
        finish.send(()).unwrap();
        worker.join().unwrap();
    });
}
