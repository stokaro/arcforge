//! Reading archives as they should be, and damaged or hostile ones.

mod support;

use std::io::{self, Cursor, Read as _};
use std::ops::ControlFlow;
use std::time::{Duration, Instant};

use arcforge_asar::{
    Archive, Checksum, ChecksumProblem, Data, EntryProblem, Error, Header, Kind, Limit, Limits,
    ReadOnly, relative_target,
};
use support::{
    asar, entry, integrity, lengths, open, padded, paths, read, read_at, refused, sha, top,
};

fn data(archive: &Archive, path: &str) -> Data {
    archive.data(archive.find(path).unwrap()).unwrap()
}

fn text(error: Error) -> String {
    error.to_string()
}

#[test]
fn a_list_has_files_folders_and_links() {
    let bytes = top(
        r#""lib":{"files":{"a.js":{"size":2,"offset":"0","executable":true},"in":{"files":{}}}},"to":{"link":"lib/a.js"},"b":{"size":1,"offset":"2"}"#,
        b"aab",
    );
    let archive = open(&bytes);
    assert_eq!(paths(&archive), ["lib", "lib/a.js", "lib/in", "to", "b"]);
    assert_eq!(archive.below(0), Some(1..3));
    assert_eq!(archive.below(1), Some(2..2));
    assert_eq!(archive.below(4), Some(5..5));
    let Kind::File(file) = entry(&archive, "lib/a.js").kind() else {
        panic!("a file")
    };
    assert_eq!(
        (file.size, file.offset, file.executable),
        (2, Some(0), true)
    );
    assert_eq!(file.checksum, Checksum::None);
    let Kind::Link(link) = entry(&archive, "to").kind() else {
        panic!("a link")
    };
    assert_eq!((&*link.target, link.hidden), ("lib/a.js", 0));
    assert_eq!(relative_target("to", &link.target), "lib/a.js");
    assert_eq!(entry(&archive, "lib/in").parent(), Some(0));
    assert_eq!(archive.find("lib/b"), None);
    assert_eq!(archive.find(""), None);
    assert_eq!(read(&bytes, "lib/a.js").unwrap(), b"aa");
    assert_eq!(read(&bytes, "b").unwrap(), b"b");
    assert_eq!(archive.read_only(), None);
    let start = archive.data_start();
    assert_eq!(data(&archive, "b"), Data::Inside(start + 2..start + 3));
    assert_eq!(data(&archive, "to"), Data::None);
    assert!(matches!(
        read(&bytes, "to"),
        Err(Error::NoData { path, .. }) if path == "to"
    ));
}

/// The checksum is that of the JSON without its padding.
#[test]
fn the_checksum_of_the_list_is_that_of_its_json() {
    let list = r#"{"files":{"a":{"size":0,"offset":"0"}}}"#;
    assert_ne!(list.len() % 4, 0);
    let bytes = asar(list, b"");
    let header = Header::read(Cursor::new(&bytes), &Limits::default()).unwrap();
    assert_eq!(header.json(), list.as_bytes());
    let hex: String = header
        .sha256()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(hex, sha(list.as_bytes()));
    assert_eq!(open(&bytes).header_sha256(), header.sha256());
}

/// Electron takes the start of the data from the second word and the length
/// of the JSON from the fourth, and does not compare them further.
#[test]
fn the_padding_of_the_list_can_have_any_length() {
    let list = r#"{"files":{"a":{"size":3,"offset":"0"}}}"#;
    let json = list.len() as u32;
    let mut bare = lengths(json, json);
    bare.extend(list.bytes());
    bare.extend(b"abc");
    assert_eq!(bare.len(), 16 + list.len() + 3);
    assert_eq!(read(&bare, "a").unwrap(), b"abc");
    for more in [4, 5, 4096] {
        let bytes = padded(list.as_bytes(), b"abc", more);
        assert_eq!(read(&bytes, "a").unwrap(), b"abc", "{more}");
    }
    let mut short = lengths(json, json - 1);
    short.extend(list.bytes());
    assert!(refused(&short).contains("do not fit each other"));
}

/// The asar program reads the offset with `parseInt`.
#[test]
fn a_size_and_an_offset_can_be_a_number_or_text() {
    for fields in [
        r#""size":2,"offset":"1""#,
        r#""size":2,"offset":1"#,
        r#""size":"2","offset":"1""#,
        r#""size":2.0,"offset":1.0"#,
        r#""size":2e0,"offset":10e-1"#,
        r#""size":"02","offset":"001""#,
    ] {
        let bytes = top(&format!(r#""a":{{{fields}}}"#), b"xaay");
        assert_eq!(read(&bytes, "a").unwrap(), b"aa", "{fields}");
        assert_eq!(open(&bytes).read_only(), None, "{fields}");
    }
}

#[test]
fn a_mark_that_is_null_is_not_there() {
    let bytes = top(
        r#""a":{"size":1,"offset":"0","unpacked":null,"executable":null,"integrity":null}"#,
        b"a",
    );
    let archive = open(&bytes);
    let a = entry(&archive, "a");
    assert!(!a.is_unpacked());
    assert!(matches!(a.kind(), Kind::File(file) if !file.executable));
    assert_eq!(read(&bytes, "a").unwrap(), b"a");
    assert_eq!(archive.read_only(), None);
}

#[test]
fn an_empty_file_needs_no_offset() {
    let bytes = top(r#""a":{"size":0},"b":{"size":1,"offset":"0"}"#, b"b");
    assert_eq!(read(&bytes, "a").unwrap(), b"");
    assert_eq!(read(&bytes, "b").unwrap(), b"b");
    assert_eq!(open(&bytes).read_only(), None);
}

/// The others can be read.
#[test]
fn a_damaged_entry_is_damaged_alone() {
    use EntryProblem::{NoOffset, NoSize, Offset, Size};
    for (fields, expected) in [
        ("", NoSize),
        (r#""offset":"1""#, NoSize),
        (r#""size":null,"offset":"1""#, NoSize),
        (r#""unpacked":true"#, NoSize),
        (r#""size":1"#, NoOffset),
        (r#""size":1,"offset":null"#, NoOffset),
        (r#""size":-1,"offset":"0""#, Size),
        (r#""size":1.5,"offset":"0""#, Size),
        (r#""size":1e300,"offset":"0""#, Size),
        (r#""size":18446744073709551616,"offset":"0""#, Size),
        (r#""size":"","offset":"0""#, Size),
        (r#""size":"1.0","offset":"0""#, Size),
        (r#""size":-1,"unpacked":true"#, Size),
        (r#""size":1,"offset":"-1""#, Offset),
        (r#""size":0,"offset":"-1""#, Offset),
        (r#""size":1,"offset":"+1""#, Offset),
        (r#""size":1,"offset":"18446744073709551616""#, Offset),
        (r#""size":1,"offset":-1"#, Offset),
        (r#""size":1,"offset":0.5"#, Offset),
    ] {
        let list = format!(r#""a":{{{fields}}},"b":{{"size":1,"offset":"0"}}"#);
        let bytes = top(&list, b"b");
        let archive = open(&bytes);
        assert_eq!(data(&archive, "a"), Data::Invalid(expected), "{fields}");
        assert_eq!(archive.read_only(), Some(ReadOnly::Damaged), "{fields}");
        let error = read(&bytes, "a").unwrap_err();
        assert!(matches!(error, Error::Invalid(_)), "{fields}: {error:?}");
        assert_eq!(read(&bytes, "b").unwrap(), b"b", "{fields}");
    }
}

#[test]
fn places_and_sizes_that_overflow_are_cut() {
    let max = u64::MAX;
    for (offset, size) in [(max, 1), (max, max), (0, max), (1 << 40, 5), (5, 1), (6, 0)] {
        let list = format!(r#""a":{{"size":{size},"offset":"{offset}"}}"#);
        let bytes = top(&list, b"12345");
        let archive = open(&bytes);
        assert_eq!(data(&archive, "a"), Data::Cut, "{offset} {size}");
        assert_eq!(archive.read_only(), Some(ReadOnly::Cut));
        let error = text(read(&bytes, "a").unwrap_err());
        assert!(error.contains("past the end of the archive"), "{error}");
    }
}

/// JavaScript writes half of a surrogate pair as an escape.
#[test]
fn a_name_that_is_not_unicode_is_shown_with_a_replacement_character() {
    let file = br#"":{"size":1,"offset":"0"}"#;
    let list = |name: &[u8]| {
        [
            &br#"{"files":{"b":{"size":1,"offset":"0"},""#[..],
            name,
            file,
            b"}}",
        ]
        .concat()
    };
    for (name, shown, raw) in [
        (&br"x\ud800y"[..], "x\u{fffd}y", &b"x\xed\xa0\x80y"[..]),
        (
            br"\udc00\ud800",
            "\u{fffd}\u{fffd}",
            b"\xed\xb0\x80\xed\xa0\x80",
        ),
        (b"x\xff", "x\u{fffd}", b"x\xff"),
        (b"\xc3\xa9\xc3", "é\u{fffd}", b"\xc3\xa9\xc3"),
    ] {
        let bytes = asar(list(name), b"b");
        let archive = open(&bytes);
        let entry = entry(&archive, shown);
        assert_eq!(entry.name(), shown);
        assert_eq!(entry.raw_name(), raw);
        assert_eq!(read(&bytes, shown).unwrap(), b"b");
        assert_eq!(archive.read_only(), Some(ReadOnly::NotUnicode));
    }
    let bytes = asar(list(br"\ud83d\ude00\u0026"), b"b");
    let archive = open(&bytes);
    assert_eq!(entry(&archive, "😀&").raw_name(), "😀&".as_bytes());
    assert_eq!(archive.read_only(), None);

    // The other texts of the list count as well.
    for entries in [
        &br#""l":{"link":"\ud800"}"#[..],
        b"\"l\":{\"link\":\"\xff\"}",
        b"\"a\":{\"size\":0,\"offset\":\"0\",\"note\":\"\xff\"}",
    ] {
        let bytes = asar([&br#"{"files":{"#[..], entries, b"}}"].concat(), b"");
        assert_eq!(open(&bytes).read_only(), Some(ReadOnly::NotUnicode));
    }
}

/// JavaScript and Chromium keep the last of two values with one name.
#[test]
fn the_last_of_two_entries_with_one_name_counts() {
    let bytes = top(
        r#""a":{"size":1,"offset":"0"},"d":{"files":{"x":{"files":{"y":{"size":1,"offset":"0"}}},"z":{"size":0}}},"\u0061":{"size":1,"offset":"1"},"d":{"files":{"x":{"size":1,"offset":"2"},"x":{"files":{"w":{"size":1,"offset":"3"}}},"x":{"size":1,"offset":"4"}}},"e":{"files":{"a":{"size":1,"offset":"5"}}}"#,
        b"012345",
    );
    let archive = open(&bytes);
    assert_eq!(paths(&archive), ["a", "d", "d/x", "e", "e/a"]);
    for (path, contents) in [("a", b"1"), ("d/x", b"4"), ("e/a", b"5")] {
        assert_eq!(read(&bytes, path).unwrap(), contents, "{path}");
    }
    let overridden: Vec<usize> = archive
        .entries()
        .iter()
        .map(|entry| entry.overridden())
        .collect();
    assert_eq!(overridden, [1, 1, 2, 0, 0]);
    assert_eq!(archive.read_only(), Some(ReadOnly::Repeated));
    // Two of them that are not Unicode are not the same.
    let bytes = top(r#""\ud800":{"files":{}},"\ud801":{"files":{}}"#, b"");
    assert_eq!(open(&bytes).entries().len(), 2);
}

/// Version 3.0 of the asar program wrote them.
#[test]
fn entries_below_a_link_are_left_out_and_counted() {
    for link in [
        r#""files":{"a":{"files":{"b":{"size":1,"offset":"0"},"b":{"size":0}}}},"link":"x""#,
        r#""link":"x","files":{"a":{"link":"y","files":{"b":{"size":1,"offset":"0"}}},"b":{"files":{}}}"#,
    ] {
        let bytes = top(
            &format!(r#""l":{{{link}}},"x":{{"size":1,"offset":"0"}}"#),
            b"x",
        );
        let archive = open(&bytes);
        assert_eq!(paths(&archive), ["l", "x"]);
        assert!(matches!(entry(&archive, "l").kind(), Kind::Link(link) if link.hidden == 3));
        assert_eq!(archive.read_only(), None);
        assert_eq!(read(&bytes, "x").unwrap(), b"x");
    }
}

/// Names are given as they are, for the caller to check.
#[test]
fn names_can_be_any_text() {
    let file = r#"{"size":1,"offset":"0"}"#;
    let bytes = top(
        &format!(
            r#""..":{file},"a\\b":{file},"a/b":{file},"":{file},"n\u0000":{file},"\n":{file}"#
        ),
        b"x",
    );
    let archive = open(&bytes);
    let names: Vec<&str> = archive.entries().iter().map(|entry| entry.name()).collect();
    assert_eq!(names, ["..", "a\\b", "a/b", "", "n\0", "\n"]);
    assert_eq!(archive.read_only(), Some(ReadOnly::Name));
    for (name, read_only) in [
        ("..", None),
        ("a\\\\b", None),
        ("a/b", Some(ReadOnly::Name)),
    ] {
        let archive = open(&top(&format!(r#""{name}":{file}"#), b"x"));
        assert_eq!(archive.read_only(), read_only, "{name}");
    }
}

#[test]
fn a_file_beside_the_archive_is_read_from_what_the_caller_opens() {
    let bytes = top(
        &format!(
            r#""n":{{"files":{{"a.node":{{"size":3,"unpacked":true,"integrity":{}}}}},"unpacked":true}},"m":{{"files":{{"b":{{"size":1,"unpacked":true}},"l":{{"link":"m/b"}}}}}},"c":{{"size":1,"offset":"0"}}"#,
            integrity(b"abc", 100)
        ),
        b"c",
    );
    let archive = open(&bytes);
    let index = archive.find("n/a.node").unwrap();
    assert_eq!(archive.data(index), Some(Data::Unpacked));
    let Error::Unpacked {
        path, is_folder, ..
    } = read_at(&archive, &bytes, index).unwrap_err()
    else {
        panic!("it is beside the archive")
    };
    assert_eq!((&*path, is_folder), ("n/a.node", false));

    let beside = |data: &[u8]| -> Result<(Vec<u8>, bool), Error> {
        let mut file = archive.read_unpacked(index, data, data.len() as u64)?;
        let checked = file.is_checked();
        let mut read = Vec::new();
        file.read_to_end(&mut read)?;
        Ok((read, checked))
    };
    assert_eq!(beside(b"abc").unwrap(), (b"abc".to_vec(), true));
    // A program that signs the app changes the file and its size.
    assert_eq!(beside(b"signed").unwrap(), (b"signed".to_vec(), false));
    assert!(text(beside(b"abd").unwrap_err()).contains("does not match"));

    let holds: Vec<bool> = (0..archive.entries().len())
        .map(|index| archive.holds_unpacked(index))
        .collect();
    assert_eq!(holds, [true, true, true, true, false, false]);
    for (path, folder) in [
        ("n", Some("n")),
        ("n/deeper/still", Some("n")),
        ("m", None),
        ("nn", None),
        ("", None),
    ] {
        assert_eq!(archive.unpacked_folder(path), folder, "{path}");
    }
}

#[test]
fn a_folder_that_is_marked_is_found_among_many() {
    let file = r#"{"files":{},"unpacked":true}"#;
    let many = |names: &[&str]| -> String {
        let items: Vec<_> = names
            .iter()
            .map(|name| format!("\"{name}\":{file}"))
            .collect();
        items.join(",")
    };
    let archive = open(&top(
        &format!(
            r#""z":{{"files":{{{0}}}}},"é":{{"files":{{"in":{{"files":{{{1}}}}},"a":{{"files":{{}}}}}}}},{1},"b":{{"files":{{{0}}}}}"#,
            many(&["y", "a", "yy"]),
            many(&["x", "c"]),
        ),
        b"",
    ));
    for (path, folder) in [
        ("z/yy", Some("z/yy")),
        ("z/y/a/b", Some("z/y")),
        ("b/a/", Some("b/a")),
        ("é/in/c/x", Some("é/in/c")),
        ("x/z/y", Some("x")),
        ("c", Some("c")),
        ("z", None),
        ("z/x", None),
        ("é/a", None),
        ("é/a/x", None),
        ("é/in", None),
        ("y", None),
        ("a", None),
        ("z//y", None),
        ("/x", None),
        ("", None),
    ] {
        assert_eq!(archive.unpacked_folder(path), folder, "{path}");
    }
}

/// The whole file and each of its blocks have a SHA-256, and either can be the
/// one that is wrong.
#[test]
fn each_sha_256_of_a_file_is_compared() {
    let data: Vec<u8> = (0..250_u32).map(|byte| byte as u8).collect();
    let good = integrity(&data, 100);
    let read_with = |integrity: &str| {
        let list = format!(r#""a":{{"size":250,"offset":"0","integrity":{integrity}}}"#);
        read(&top(&list, &data), "a")
    };
    assert_eq!(read_with(&good).unwrap(), data);
    let wrong = sha(b"something else");
    // One block has the checksum of the file.
    let one = integrity(&data, 1000);
    assert_eq!(read_with(&one).unwrap(), data);
    let last = format!(",\"{}\"", sha(&data[200..]));
    for (integrity, expected) in [
        (
            good.replace(&sha(&data), &wrong),
            "the SHA-256 of a file does not match",
        ),
        (
            good.replace(&sha(&data[100..200]), &wrong),
            "block 2 of a file does not match",
        ),
        (
            good.replace(&sha(&data[200..]), &wrong),
            "block 3 of a file does not match",
        ),
        (good.replace(&last, ""), "more or fewer"),
        (good.replace(&sha(&data), "no hash"), "is not a SHA-256"),
        (good.replace(":100,", ":0,"), "blocks of 0 bytes"),
        (
            one.replacen(&format!("[\"{}", sha(&data)), &format!("[\"{wrong}"), 1),
            "not the same",
        ),
    ] {
        let error = text(read_with(&integrity).unwrap_err());
        assert!(error.contains(expected), "{error}");
    }
    // Upper case is as good as lower case.
    let upper = good.replace(&sha(&data), &sha(&data).to_uppercase());
    assert_eq!(read_with(&upper).unwrap(), data);
}

/// Who reads just as many bytes as the file has must not miss the error.
#[test]
fn the_end_of_a_wrong_file_is_never_given_out() {
    let list = format!(
        r#""a":{{"size":10,"offset":"0","integrity":{}}},"empty":{{"size":0,"integrity":{}}}"#,
        integrity(b"0123456789", 100),
        integrity(b"x", 100)
    );
    let bytes = top(&list, b"012345678X");
    let archive = open(&bytes);
    let mut file = archive.read(0, Cursor::new(&bytes)).unwrap();
    assert_eq!(file.len(), 10);
    assert!(file.is_checked());
    let error = file.read_exact(&mut [0; 10]).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(matches!(Error::from(error), Error::Invalid(_)));
    assert!(matches!(
        archive.read(1, Cursor::new(&bytes)),
        Err(Error::Invalid(_))
    ));
}

/// A reader that goes on after an error must not take the file for a short
/// one.
#[test]
fn each_read_after_a_wrong_checksum_fails_too() {
    let data = b"0123456789";
    let good = integrity(data, 4);
    let wrong = |part: &[u8]| good.replace(&sha(part), &sha(b"x"));
    for (integrity, problem) in [
        (wrong(b"4567"), "block 2 of a file"),
        (wrong(b"89"), "block 3 of a file"),
        (wrong(data), "the SHA-256 of a file"),
    ] {
        let list = format!(r#""a":{{"size":10,"offset":"0","integrity":{integrity}}}"#);
        let bytes = top(&list, data);
        let archive = open(&bytes);
        let mut file = archive.read(0, Cursor::new(&bytes)).unwrap();
        let first = loop {
            match file.read(&mut [0; 3]) {
                Ok(count) => assert_ne!(count, 0),
                Err(error) => break error,
            }
        };
        assert!(first.to_string().contains(problem), "{first}");
        for length in [0, 1, 100] {
            let error = file.read(&mut vec![0; length]).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            assert_eq!(error.to_string(), first.to_string());
        }
        assert!(file.read_to_end(&mut Vec::new()).is_err());
    }
}

/// Version 3.2 of the program adds the checksum of an empty block to a file
/// that ends at the end of a block.
#[test]
fn a_file_of_whole_blocks_can_have_an_empty_block_after_them() {
    let data = [5_u8; 200];
    let good = integrity(&data, 100);
    let more = |sum: &str| good.replace("\"]", &format!("\",\"{sum}\"]"));
    for (integrity, reads) in [
        (good.clone(), true),
        (more(&sha(b"")), true),
        (more(&sha(b"x")), false),
    ] {
        let list = format!(r#""a":{{"size":200,"offset":"0","integrity":{integrity}}}"#);
        assert_eq!(read(&top(&list, &data), "a").is_ok(), reads, "{integrity}");
    }
}

/// One that is wrong is enough, and the others are still looked at.
#[test]
fn checksums_of_blocks_that_are_none_are_not_kept() {
    let with = |blocks: &str| {
        let integrity = format!(
            r#"{{"algorithm":"SHA256","hash":"{0}","blockSize":1,"blocks":[{1}]}}"#,
            sha(b""),
            blocks
        );
        top(
            &format!(r#""a":{{"size":1,"offset":"0","integrity":{integrity}}}"#),
            b"a",
        )
    };
    let sum = format!("\"{}\"", sha(b"a"));
    for blocks in [r#""""#.to_owned(), format!(r#"{sum},"","#) + &sum] {
        let archive = open(&with(&blocks));
        assert!(matches!(
            archive.entries()[0].kind(),
            Kind::File(file) if file.checksum == Checksum::Invalid(ChecksumProblem::Block)
        ));
    }
    assert!(refused(&with(r#""",5"#)).contains("a checksum"));
}

#[test]
fn a_checksum_by_another_algorithm_is_not_compared() {
    let bytes = top(
        r#""a":{"size":1,"offset":"0","integrity":{"algorithm":"SHA512","hash":"00"}}"#,
        b"x",
    );
    let archive = open(&bytes);
    assert!(matches!(
        archive.entries()[0].kind(),
        Kind::File(file) if file.checksum == Checksum::Other("SHA512".into())
    ));
    let file = archive.read(0, Cursor::new(&bytes)).unwrap();
    assert!(!file.is_checked());
    assert_eq!(read(&bytes, "a").unwrap(), b"x");
}

#[test]
fn a_list_that_is_no_list_is_refused_with_its_reason() {
    for (list, expected) in [
        (r#"{"files":[]}"#, "the files of a folder"),
        (r#"{"files":{"a":5}}"#, "a file, a folder or a link"),
        (r#"{"files":{"a":{"size":[]}}}"#, "invalid type"),
        (
            r#"{"files":{"a":{"size":{"b":1}}}}"#,
            // serde_json has another text with `arbitrary_precision`.
            "its list cannot be read",
        ),
        (r#"{"files":{"a":{"link":1}}}"#, "invalid type"),
        (r#"{"files":{"a":{"unpacked":"yes"}}}"#, "invalid type"),
        (r#"{"files":{},"files":{}}"#, "two lists of files"),
        (r#"{"other":{}}"#, "the list has no files"),
        (r#"{"files":{}} x"#, "trailing characters"),
        (r#"{"files":{"#, "EOF"),
    ] {
        let error = refused(&asar(list, b"data"));
        assert!(error.contains(expected), "{list}: {error}");
        assert!(error.starts_with("invalid ASAR archive: "), "{error}");
    }
    for length in [0, 16, 17, 30] {
        let error = refused(&top("", b"")[..length.min(27)]);
        assert!(error.contains("it ends"), "{error}");
    }
}

/// Fields that a later version adds do not stop the reader.
#[test]
fn unknown_fields_are_skipped() {
    let bytes = asar(
        r#"{"version":{"a":[1,2]},"files":{"a":{"new":[{"x":null}],"size":1,"offset":"0"}},"z":1}"#,
        b"x",
    );
    assert_eq!(read(&bytes, "a").unwrap(), b"x");
}

/// A list can be small and ask for a lot.
#[test]
fn deep_long_and_many_names_stay_within_the_limits() {
    let nested = |depth: usize| {
        let mut list = r#"{"files":{"#.to_owned();
        list.push_str(&r#""d":{"files":{"#.repeat(depth));
        list.push_str(&"}}".repeat(depth + 1));
        asar(list, b"")
    };
    assert_eq!(open(&nested(60)).entries().len(), 60);
    for depth in [200, 100_000] {
        let error = refused(&nested(depth));
        assert!(error.contains("recursion limit"), "{error}");
    }
    let long = "n".repeat(4096);
    let error = refused(&top(&format!(r#""{long}":{{"files":{{}}}}"#), b""));
    assert!(error.contains("more than 4095 bytes"), "{error}");

    // Each of these short entries has a path of 4,000 bytes.
    let long = "n".repeat(4000);
    let many: Vec<String> = (0..30_000)
        .map(|index| format!(r#""{index}":{{"files":{{}}}}"#))
        .collect();
    let list = format!(r#""{long}":{{"files":{{{}}}}}"#, many.join(","));
    let error = refused(&top(&list, b""));
    assert!(error.contains("many times longer"), "{error}");

    let bytes = top(&many.join(","), b"");
    for (limits, limit) in [
        (Limits::default().with_max_entries(1000), Limit::Entries),
        (
            Limits::default().with_max_list_bytes(1000),
            Limit::ListBytes,
        ),
    ] {
        let error = Header::read(Cursor::new(&bytes), &limits)
            .and_then(|header| {
                Archive::from_header(&header, &limits, |_| ControlFlow::Continue(()))
            })
            .unwrap_err();
        assert!(matches!(error, Error::Limit(found) if found == limit));
    }
    let header = Header::read(Cursor::new(&bytes), &Limits::none()).unwrap();
    let mut calls = 0;
    let stopped = Archive::from_header(&header, &Limits::none(), |progress| {
        calls += 1;
        if progress.done > 5000 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    });
    assert!(matches!(stopped, Err(Error::Canceled)));
    assert_eq!(calls, 6);
}

/// Each link once looked through all names that were there twice, which took
/// minutes for a list like this.
#[test]
fn many_links_and_repeated_names_take_no_longer_than_others() {
    let count = 150_000;
    let repeated = vec![r#""a":{"size":0}"#; count].join(",");
    let links: String = (0..count)
        .map(|index| format!(r#","l{index}":{{"link":""}}"#))
        .collect();
    let bytes = top(&format!(r#""d":{{"files":{{{repeated}}}}}{links}"#), b"");
    let start = Instant::now();
    let archive = open(&bytes);
    let time = start.elapsed();
    assert_eq!(archive.entries().len(), count + 2);
    assert_eq!(archive.entries()[1].overridden(), count - 1);
    assert_eq!(archive.read_only(), Some(ReadOnly::Repeated));
    assert!(time < Duration::from_secs(15), "{time:?}");
}

/// An index of another archive is no panic.
#[test]
fn a_wrong_index_gives_nothing() {
    let bytes = top(r#""a":{"size":1,"offset":"0"}"#, b"a");
    let archive = open(&bytes);
    for index in [1, 2, usize::MAX / 2, usize::MAX] {
        assert_eq!(archive.path(index), None);
        assert_eq!(archive.data(index), None);
        assert_eq!(archive.below(index), None);
        assert!(!archive.holds_unpacked(index));
        for error in [
            archive.read(index, Cursor::new(&bytes)).unwrap_err(),
            archive.read_unpacked(index, &b"a"[..], 1).unwrap_err(),
            support::refusal(&bytes, |_, changes| {
                changes.remove(index);
            }),
            support::refusal(&bytes, |_, changes| {
                changes.rename(index, "b");
            }),
            support::refusal(&bytes, |_, changes| {
                changes.replace(index, 0, Vec::new());
            }),
        ] {
            assert!(matches!(error, Error::NoEntry(wrong) if wrong == index));
        }
    }
}

#[test]
fn a_source_that_fails_gives_its_own_error() {
    struct Broken;
    impl io::Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("the disk is gone"))
        }
    }
    impl io::Seek for Broken {
        fn seek(&mut self, _: io::SeekFrom) -> io::Result<u64> {
            Ok(100)
        }
    }
    let error = Archive::open(Broken).unwrap_err();
    let source = std::error::Error::source(&error).unwrap();
    assert!(source.is::<io::Error>());
    assert_eq!(source.to_string(), "the disk is gone");
}

#[test]
fn threads_can_share_the_types() {
    fn shared<T: Send + Sync>() {}
    shared::<Archive>();
    shared::<Header>();
    shared::<Error>();
    shared::<arcforge_asar::Changes<Vec<u8>>>();
    shared::<arcforge_asar::Plan<'static, Vec<u8>, std::fs::File>>();
    shared::<arcforge_asar::Written<'static, std::fs::File>>();
    shared::<arcforge_asar::FileReader<'static, std::fs::File>>();
}

/// One changed byte in any place of an archive gives an error or entries that
/// can be read or not, and never a panic.
#[test]
fn changed_bytes_are_refused_or_read() {
    let data = b"some data of a file";
    let list = format!(
        r#""d":{{"files":{{"a":{{"size":19,"offset":"0","executable":true,"integrity":{}}}}}}},"l":{{"link":"d/a"}},"u":{{"size":3,"unpacked":true}}"#,
        integrity(data, 10)
    );
    let bytes = top(&list, data);
    let mut opened = 0;
    for at in 0..bytes.len() {
        for change in [1, 0x20, 0x80, 0xff] {
            let mut bytes = bytes.clone();
            bytes[at] ^= change;
            let Ok(archive) = Archive::open(Cursor::new(&bytes)) else {
                continue;
            };
            opened += 1;
            for index in 0..archive.entries().len() {
                let _ = read_at(&archive, &bytes, index);
            }
            let _ = support::changed(&bytes, |archive, changes| {
                if let Some(last) = archive.entries().len().checked_sub(1) {
                    changes.remove(last);
                }
                changes.add_file("new", 1, false, b"n".to_vec());
            });
        }
    }
    assert!(opened > 100, "{opened}");
}
