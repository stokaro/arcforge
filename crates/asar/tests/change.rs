//! Changed and new archives. What the asar program and Electron make of them
//! is checked outside the test run. The README says how.

mod support;

use std::io::{self, Cursor, Read as _};
use std::ops::ControlFlow;

use arcforge_asar::{Archive, Changes, Error, Kind, NameProblem, Phase, ReadOnly};
use support::{
    Edit, asar, changed, entry, integrity, open, padded, paths, read, refusal, stored, top,
};

const BLOCK: usize = 4 * 1024 * 1024;

/// A change of the entry with this index.
type OfEntry = fn(&mut Edit, usize) -> &mut Edit;
/// A change that puts something at this path.
type AtPath = for<'a> fn(&'a mut Edit, &str) -> &'a mut Edit;

fn at(archive: &Archive, path: &str) -> usize {
    archive.find(path).unwrap()
}

fn size(data: &[u8]) -> u64 {
    data.len() as u64
}

/// The list keeps its order and the fields that this crate does not know, and
/// only the places of the files change.
#[test]
fn only_what_was_asked_for_changes() {
    let old = asar(
        format!(
            r#"{{ "made by":"a test", "files":{{"b.txt":{{"note":[1, 2.50, "\u0041}}"],"size":3,"offset":"0","integrity":{}}},"gone.txt":{{"size":4,"offset":"3"}},"dir":{{"color":"red","files":{{"in.txt":{{"offset":"7","size":2,"executable":true}},"old.txt":{{"size":2,"offset":"9","x":null}}}}}},"to.txt":{{"link":"dir/in.txt","y":1e400}}}}}}"#,
            integrity(b"bbb", BLOCK)
        ),
        b"bbbgoneinol",
    );
    let new = changed(&old, |archive, changes| {
        changes
            .remove(at(archive, "gone.txt"))
            .rename(at(archive, "b.txt"), "dir/c.txt")
            .replace(at(archive, "dir/old.txt"), 5, b"older".to_vec())
            .add_file("deep/er/new.txt", 4, false, b"new!".to_vec())
            .add_folder("empty/")
            .add_folder("dir");
    })
    .unwrap();
    let (list, data) = stored(&new);
    assert_eq!(
        list,
        format!(
            r#"{{"made by":"a test","files":{{"dir":{{"color":"red","files":{{"in.txt":{{"offset":"3","size":2,"executable":true}},"old.txt":{{"size":5,"offset":"5","x":null,"integrity":{}}},"c.txt":{{"note":[1, 2.50, "\u0041}}"],"size":3,"offset":"0","integrity":{}}}}}}},"to.txt":{{"link":"dir/in.txt","y":1e400}},"deep":{{"files":{{"er":{{"files":{{"new.txt":{{"size":4,"offset":"10","integrity":{}}}}}}}}}}},"empty":{{"files":{{}}}}}}}}"#,
            integrity(b"older", BLOCK),
            integrity(b"bbb", BLOCK),
            integrity(b"new!", BLOCK),
        )
    );
    assert_eq!(data, b"bbbinoldernew!");
}

#[test]
fn an_archive_can_be_made_from_nothing() {
    let mut changes = Changes::new();
    changes
        .add_file("bin/run", 3, true, "run")
        .add_file("bin/text", 4, false, "text")
        .add_folder("empty");
    let archive = Archive::empty();
    assert_eq!(archive.entries(), []);
    assert_eq!(archive.read_only(), None);
    let plan = archive.plan(changes, io::empty()).unwrap();
    let mut new = Cursor::new(Vec::new());
    let written = plan
        .write(&mut new, |text, output| write!(output, "{text}"))
        .unwrap();
    let opened = Archive::open(&mut new).unwrap();
    let verified = written.verify(&opened, &mut new).unwrap();
    assert_eq!((verified.unchecked, verified.damaged.len()), (0, 0));
    let new = new.into_inner();
    assert_eq!(paths(&opened), ["bin", "bin/run", "bin/text", "empty"]);
    assert!(matches!(entry(&opened, "bin/run").kind(), Kind::File(file) if file.executable));
    assert!(matches!(entry(&opened, "bin/text").kind(), Kind::File(file) if !file.executable));
    assert_eq!(read(&new, "bin/run").unwrap(), b"run");
    assert_eq!(read(&new, "bin/text").unwrap(), b"text");

    // Nothing at all is an archive too.
    let mut new = Cursor::new(Vec::new());
    let empty = Archive::empty();
    let written = empty
        .plan(Edit::new(), io::empty())
        .unwrap()
        .write(&mut new, |_, _| Ok(()))
        .unwrap();
    assert_eq!(written.header_sha256(), empty.header_sha256());
    assert_eq!(new.into_inner(), top("", b""));
}

/// Another program can want the archive behind something else.
#[test]
fn an_archive_is_written_where_the_output_is() {
    let mut new = Cursor::new(b"before".to_vec());
    new.set_position(6);
    let mut changes = Edit::new();
    changes.add_file("a", 1, false, b"a".to_vec());
    let empty = Archive::empty();
    let written = empty
        .plan(changes, io::empty())
        .unwrap()
        .write(&mut new, |data, output| output.write_all(&data))
        .unwrap();
    assert_eq!(new.position(), 6 + written.len());
    let new = new.into_inner();
    assert_eq!(&new[..6], b"before");
    assert_eq!(read(&new[6..], "a").unwrap(), b"a");
}

/// The asar program stores the data of equal files once.
#[test]
fn files_that_share_data_keep_theirs_when_one_changes() {
    let list = format!(
        r#""a.txt":{{"size":4,"offset":"0","integrity":{0}}},"b.txt":{{"size":4,"offset":"0","integrity":{0}}},"part.txt":{{"size":2,"offset":"1","integrity":{1}}},"c.txt":{{"size":2,"offset":"4"}},"empty":{{"size":0,"offset":"2"}}"#,
        integrity(b"same", BLOCK),
        integrity(b"am", BLOCK)
    );
    let old = top(&list, b"samecc");
    let new = changed(&old, |archive, changes| {
        changes.replace(at(archive, "a.txt"), 5, b"other".to_vec());
    })
    .unwrap();
    assert_eq!(stored(&new).1, b"sameccother");
    assert_eq!(read(&new, "b.txt").unwrap(), b"same");
    // The part that the last file needs stays.
    let new = changed(&new, |archive, changes| {
        changes.remove(at(archive, "b.txt"));
    })
    .unwrap();
    assert_eq!(stored(&new).1, b"amccother");
    assert_eq!(read(&new, "part.txt").unwrap(), b"am");
    assert_eq!(read(&new, "c.txt").unwrap(), b"cc");
    let new = changed(&new, |archive, changes| {
        for path in ["part.txt", "c.txt", "a.txt"] {
            changes.remove(at(archive, path));
        }
    })
    .unwrap();
    assert_eq!(stored(&new).1, b"");
    assert_eq!(read(&new, "empty").unwrap(), b"");
}

/// Nothing says what bytes are for that no file has.
#[test]
fn data_that_no_file_has_stays() {
    let old = top(
        r#""a":{"size":2,"offset":"3"},"b":{"size":2,"offset":"5"}"#,
        b"???aabb!",
    );
    let new = changed(&old, |archive, changes| {
        changes.remove(at(archive, "a"));
    })
    .unwrap();
    assert_eq!(stored(&new).1, b"???bb!");
    assert_eq!(read(&new, "b").unwrap(), b"bb");
}

/// A changed archive has the usual padding, and fields that are written in
/// another way stay so until they have to change.
#[test]
fn an_unusual_list_keeps_its_fields_and_gets_the_usual_padding() {
    let list = r#"{"files":{"gone":{"size":1,"offset":0},"a":{"size":"1","offset":1},"b":{"size":1.0,"offset":0},"c":{"size":0,"unpacked":null}}}"#;
    let new = changed(&padded(list.as_bytes(), b"xa", 400), |archive, changes| {
        changes.rename(at(archive, "b"), "B");
    })
    .unwrap();
    let renamed = list.replace("\"b\"", "\"B\"");
    assert_eq!(new, asar(renamed, b"xa"));
    let new = changed(&new, |archive, changes| {
        changes
            .remove(at(archive, "gone"))
            .remove(at(archive, "B"))
            .replace(at(archive, "c"), 1, b"c".to_vec());
    })
    .unwrap();
    assert_eq!(
        stored(&new).0,
        format!(
            r#"{{"files":{{"a":{{"size":"1","offset":"0"}},"c":{{"size":1,"unpacked":null,"offset":"1","integrity":{}}}}}}}"#,
            integrity(b"c", BLOCK)
        )
    );
    assert_eq!(stored(&new).1, b"ac");
}

/// A file gets the SHA-256 of each of its blocks, as the asar program writes
/// them.
#[test]
fn a_new_file_gets_the_checksums_of_its_blocks() {
    for size in [0, 1, BLOCK - 1, BLOCK, BLOCK + 1, 2 * BLOCK] {
        let data: Vec<u8> = (0..size).map(|at| (at / 7) as u8).collect();
        let new = changed(&top("", b""), |_, changes| {
            changes.add_file("a", data.len() as u64, false, data.clone());
        })
        .unwrap();
        let list = stored(&new).0;
        assert!(
            list.contains(&format!("\"integrity\":{}", integrity(&data, BLOCK))),
            "{size}"
        );
    }
}

/// A link stays as it is when what it leads to is gone.
#[test]
fn a_link_keeps_its_target() {
    let old = top(
        r#""lib":{"files":{"a.js":{"size":1,"offset":"0"}}},"a":{"link":"lib/a.js"}"#,
        b"a",
    );
    let new = changed(&old, |archive, changes| {
        changes
            .rename(at(archive, "a"), "bin/a")
            .remove(at(archive, "lib"))
            .remove(at(archive, "lib/a.js"));
    })
    .unwrap();
    let archive = open(&new);
    assert_eq!(paths(&archive), ["bin", "bin/a"]);
    assert!(
        matches!(entry(&archive, "bin/a").kind(), Kind::Link(link) if link.target == "lib/a.js")
    );
}

/// What the list has below a link has data too, which moves with the rest and
/// stays when no other file has it.
#[test]
fn files_below_a_link_keep_their_data() {
    let list = r#""first":{"size":3,"offset":"0"},"lib":{"files":{"y":{"size":2,"offset":"3"}}},"l":{"link":"lib","files":{"y":{"size":2, "offset" : "3"},"in":{"files":{"z":{"x":[{"offset":"9"}],"offset":"1","size":"1","offset":5},"to":{"offset":"0","link":"y","files":{"w":{"size":1,"offset":"7"}}},"empty":{"size":0},"beside":{"size":4,"offset":"0","unpacked":true},"d":{"files":{},"offset":"0"}}}}},"last":{"size":1,"offset":"6"}"#;
    let old = top(list, b"AAAyyzLw");
    let archive = open(&old);
    assert_eq!(archive.read_only(), None);
    assert!(matches!(entry(&archive, "l").kind(), Kind::Link(link) if link.hidden == 8));
    // Nothing moves.
    let new = changed(&old, |archive, changes| {
        changes.rename(at(archive, "l"), "L");
    })
    .unwrap();
    assert_eq!(new, top(&list.replace("\"l\":", "\"L\":"), b"AAAyyzLw"));
    // The data of `lib/y` belongs to `l/y` too, so it stays when that goes.
    let new = changed(&old, |archive, changes| {
        changes
            .remove(at(archive, "first"))
            .remove(at(archive, "lib/y"))
            .rename(at(archive, "l"), "far/away/l")
            .add_file("new", 1, false, b"n".to_vec());
    })
    .unwrap();
    let (list, data) = stored(&new);
    assert_eq!(data, b"yyzLwn");
    assert_eq!(
        list,
        format!(
            r#"{{"files":{{"lib":{{"files":{{}}}},"last":{{"size":1,"offset":"3"}},"far":{{"files":{{"away":{{"files":{{"l":{{"link":"lib","files":{{"y":{{"size":2, "offset" : "0"}},"in":{{"files":{{"z":{{"x":[{{"offset":"9"}}],"offset":"1","size":"1","offset":"2"}},"to":{{"offset":"0","link":"y","files":{{"w":{{"size":1,"offset":"4"}}}}}},"empty":{{"size":0}},"beside":{{"size":4,"offset":"0","unpacked":true}},"d":{{"files":{{}},"offset":"0"}}}}}}}}}}}}}}}}}},"new":{{"size":1,"offset":"5","integrity":{}}}}}}}"#,
            integrity(b"n", BLOCK)
        )
    );
    // They go with the link.
    let new = changed(&old, |archive, changes| {
        changes.remove(at(archive, "l"));
    })
    .unwrap();
    assert_eq!(stored(&new).1, b"AAAyyL");
    assert_eq!(read(&new, "last").unwrap(), b"L");
}

/// Data below a link that cannot be moved is as bad as that of an entry.
#[test]
fn a_damaged_file_below_a_link_makes_the_archive_read_only() {
    for (file, reason) in [
        ("{}", Some(ReadOnly::Damaged)),
        (r#"{"size":1}"#, Some(ReadOnly::Damaged)),
        (r#"{"size":9,"offset":"x"}"#, Some(ReadOnly::Damaged)),
        (r#"{"size":2,"offset":"0"}"#, Some(ReadOnly::Cut)),
        (r#"{"size":0,"offset":"2"}"#, Some(ReadOnly::Cut)),
        (
            r#"{"size":1,"offset":"18446744073709551615"}"#,
            Some(ReadOnly::Cut),
        ),
        (r#"{"size":9,"unpacked":true}"#, None),
        (r#"{"size":1,"offset":"0"}"#, None),
        (r#"{"size":0,"offset":"1"}"#, None),
    ] {
        let list = format!(r#""l":{{"link":"d","files":{{"d":{{"files":{{"a":{file}}}}}}}}}"#);
        assert_eq!(open(&top(&list, b"a")).read_only(), reason, "{file}");
    }
}

#[test]
fn files_beside_the_archive_stay_as_they_are() {
    let old = top(
        r#""n":{"files":{"a":{"size":1,"unpacked":true}},"unpacked":true},"b":{"size":1,"offset":"0"}"#,
        b"b",
    );
    for (path, is_folder) in [("n", true), ("n/a", false)] {
        let all: [OfEntry; 3] = [
            |changes, index| changes.remove(index),
            |changes, index| changes.rename(index, "other"),
            |changes, index| changes.replace(index, 0, Vec::new()),
        ];
        for change in all {
            let error = refusal(&old, |archive, changes| {
                change(changes, at(archive, path));
            });
            assert!(
                matches!(&error, Error::Unpacked { path: found, is_folder: folder, .. }
                    if found == path && *folder == is_folder),
                "{error:?}"
            );
        }
    }
    let all: [AtPath; 4] = [
        |changes, path| changes.add_folder(path),
        |changes, path| changes.add_file(path, 0, false, Vec::new()),
        |changes, path| changes.add_file(format!("{path}/er"), 0, false, Vec::new()),
        |changes, path| changes.rename(2, path),
    ];
    for change in all {
        let error = refusal(&old, |_, changes| {
            change(changes, "n/new");
        });
        assert!(
            matches!(&error, Error::IntoUnpacked { folder, .. } if folder == "n"),
            "{error:?}"
        );
    }
    let new = changed(&old, |archive, changes| {
        changes.rename(at(archive, "b"), "c");
    })
    .unwrap();
    assert_eq!(paths(&open(&new)), ["n", "n/a", "c"]);
}

#[test]
fn names_that_a_list_cannot_hold_are_refused() {
    let old = top(r#""a":{"size":0,"offset":"0"},"d":{"files":{}}"#, b"");
    for (path, problem) in [
        ("__proto__", NameProblem::Prototype),
        ("d/__proto__", NameProblem::Prototype),
        ("__proto__/a", NameProblem::Prototype),
        ("", NameProblem::Empty),
        (".", NameProblem::Current),
        ("d/..", NameProblem::Parent),
        ("a\\b", NameProblem::Backslash),
        ("a\0", NameProblem::Zero),
    ] {
        let both: [AtPath; 2] = [
            |changes, path| changes.rename(0, path),
            |changes, path| changes.add_file(path, 0, false, Vec::new()),
        ];
        for change in both {
            let error = refusal(&old, |_, changes| {
                change(changes, path);
            });
            assert!(
                matches!(error, Error::Name { problem: found, .. } if found == problem),
                "{path}: {error:?}"
            );
        }
    }
}

/// The names of a path are counted to find its folders, so one that is empty
/// would lead into the wrong folder.
#[test]
fn a_path_with_an_empty_name_is_refused() {
    let old = top(r#""a":{"files":{"b":{"size":0}}},"c":{"size":0}"#, b"");
    let folder: [AtPath; 2] = [
        |changes, path| changes.add_folder(path),
        |changes, path| changes.rename(0, path),
    ];
    let file: [AtPath; 2] = [
        |changes, path| changes.add_file(path, 0, false, Vec::new()),
        |changes, path| changes.rename(2, path),
    ];
    let check = |change: AtPath, path: &str| {
        let error = refusal(&old, |_, changes| {
            change(changes, path);
        });
        assert!(
            matches!(
                error,
                Error::Name {
                    problem: NameProblem::Empty,
                    ..
                }
            ),
            "{path}: {error:?}"
        );
    };
    for change in folder.into_iter().chain(file) {
        for path in [
            "", "/", "//", "/x", "/ab/x", "/é/x", "a//x", "a//é/x", "a//bc/x", "x//",
        ] {
            check(change, path);
        }
    }
    // Only the path of a folder can end with a slash.
    for change in file {
        check(change, "x/");
        check(change, "a/x/");
    }
    let new = changed(&old, |_, changes| {
        changes
            .add_folder("n/")
            .rename(0, "é/")
            .add_file("ab/x", 0, false, Vec::new())
            .add_file("ac/y", 0, false, Vec::new());
    })
    .unwrap();
    assert_eq!(
        paths(&open(&new)),
        ["é", "é/b", "c", "n", "ab", "ab/x", "ac", "ac/y"]
    );
}

#[test]
fn changes_that_do_not_fit_are_refused_with_the_reason() {
    let old = top(
        r#""d":{"files":{"a":{"size":0,"offset":"0"},"e":{"files":{}}}},"b":{"size":0,"offset":"0"},"l":{"link":"b"}"#,
        b"",
    );
    let refused = |edit: fn(&mut Edit)| refusal(&old, |_, changes| edit(changes)).to_string();
    for (reason, expected) in [
        (
            refused(|changes| {
                changes.remove(0).remove(2);
            }),
            "“d” cannot be deleted without “d/a”, which is in it",
        ),
        (
            refused(|changes| {
                changes.rename(3, "d/a");
            }),
            "two items of one folder would have the name “a”",
        ),
        (
            refused(|changes| {
                changes.add_file("b", 0, false, Vec::new());
            }),
            "two items of one folder would have the name “b”",
        ),
        (
            refused(|changes| {
                changes.replace(4, 0, Vec::new());
            }),
            "“l” cannot be replaced by a file",
        ),
        (
            refused(|changes| {
                changes.replace(0, 0, Vec::new());
            }),
            "“d” cannot be replaced by a file",
        ),
        (
            refused(|changes| {
                changes.replace(1, 0, Vec::new()).replace(1, 0, Vec::new());
            }),
            "“d/a” cannot be replaced twice",
        ),
        (
            refused(|changes| {
                changes.replace(3, 0, Vec::new()).remove(3);
            }),
            "“b” cannot be both replaced and removed",
        ),
        (
            refused(|changes| {
                changes.rename(1, "c").remove(1);
            }),
            "“d/a” cannot be both renamed and removed",
        ),
        (
            refused(|changes| {
                changes.rename(0, "c").rename(0, "c");
            }),
            "“d” cannot be renamed twice",
        ),
    ] {
        assert_eq!(reason, expected);
    }
}

/// The old folder has the new path, so the folders on the way are new ones.
#[test]
fn a_folder_can_get_a_path_below_its_old_one() {
    let old = top(r#""d":{"files":{"e":{"files":{}}}}"#, b"");
    let new = changed(&old, |_, changes| {
        changes.rename(0, "d/e/d");
    })
    .unwrap();
    assert_eq!(paths(&open(&new)), ["d", "d/e", "d/e/d", "d/e/d/e"]);
}

/// No path that the caller gives is too much for the stack.
#[test]
fn folders_too_deep_for_the_list_are_refused_before_anything_is_written() {
    let old = top(r#""a":{"files":{}}"#, b"");
    for path in ["d/".repeat(63), "d/".repeat(200), "d/".repeat(1 << 20)] {
        let all: [AtPath; 3] = [
            |changes, path| changes.add_folder(path),
            |changes, path| changes.rename(0, format!("{path}a")),
            |changes, path| changes.add_file(format!("{path}a"), 0, false, Vec::new()),
        ];
        for change in all {
            let error = refusal(&old, |_, changes| {
                change(changes, &path);
            });
            assert!(matches!(error, Error::Unreadable(_)), "{error:?}");
        }
    }
    let error = refusal(&old, |_, changes| {
        changes.add_file("n".repeat(4096), 0, false, Vec::new());
    });
    assert!(error.to_string().contains("4095 bytes"), "{error}");
}

#[test]
fn archives_that_a_new_list_could_not_say_the_same_of_are_read_only() {
    for (entries, reason) in [
        (r#""a":{"size":9,"offset":"0"}"#, ReadOnly::Cut),
        (r#""a":{}"#, ReadOnly::Damaged),
        (r#""a/b":{"size":1,"offset":"0"}"#, ReadOnly::Name),
        (r#""":{"size":1,"offset":"0"}"#, ReadOnly::Name),
        (r#""a":{"files":{}},"a":{"files":{}}"#, ReadOnly::Repeated),
        (r#""\ud800":{"files":{}}"#, ReadOnly::NotUnicode),
    ] {
        let error = refusal(&top(entries, b"a"), |_, _| {});
        assert!(
            matches!(error, Error::ReadOnly(found) if found == reason),
            "{entries}: {error:?}"
        );
    }
}

/// So they can be readers, which are used up when they are read.
#[test]
fn contents_are_given_out_by_value() {
    let mut changes = Changes::<Box<dyn io::Read>>::new();
    changes
        .add_file("a", 3, false, Box::new(&b"abc"[..]))
        .add_file("b", 2, false, Box::new(io::repeat(b'x').take(2)));
    let mut new = Cursor::new(Vec::new());
    Archive::empty()
        .plan(changes, io::empty())
        .unwrap()
        .write(&mut new, |mut reader, output| {
            io::copy(&mut reader, output).map(drop)
        })
        .unwrap();
    assert_eq!(read(new.get_ref(), "a").unwrap(), b"abc");
    assert_eq!(read(new.get_ref(), "b").unwrap(), b"xx");
}

#[test]
fn contents_of_another_size_are_an_error() {
    for (given, expected) in [(&b"ab"[..], 2), (b"abcd", 4)] {
        let mut changes = Edit::new();
        changes.add_file("a", 3, false, given.to_vec());
        let error = Archive::empty()
            .plan(changes, io::empty())
            .unwrap()
            .write(Cursor::new(Vec::new()), |data, output| {
                // The caller can hide the error, and it still counts.
                let _ = output.write_all(&data);
                Ok(())
            })
            .unwrap_err();
        assert!(
            matches!(error, Error::ContentsSize { expected: 3, written, .. } if written == expected),
            "{error:?}"
        );
    }
    let mut changes = Edit::new();
    changes.add_file("a", 3, false, Vec::new());
    let error = Archive::empty()
        .plan(changes, io::empty())
        .unwrap()
        .write(Cursor::new(Vec::new()), |_, _| {
            Err(io::Error::new(io::ErrorKind::NotFound, "gone"))
        })
        .unwrap_err();
    assert!(matches!(error, Error::Io(error) if error.kind() == io::ErrorKind::NotFound));
}

#[test]
fn a_source_that_was_changed_is_not_used() {
    let old = top(r#""a":{"size":3,"offset":"0"}"#, b"abc");
    let archive = open(&old);
    let plan = |bytes: &[u8]| {
        archive
            .plan(Edit::new(), Cursor::new(bytes.to_vec()))
            .map(drop)
    };
    plan(&old).unwrap();
    let longer = [&old[..], b"x"].concat();
    let other = top(r#""b":{"size":3,"offset":"0"}"#, b"abc");
    for bytes in [
        &longer[..],
        &other,
        &old[..20],
        b"",
        b"something else as a file",
    ] {
        assert!(matches!(plan(bytes), Err(Error::Changed)));
    }
    // It becomes shorter after the plan was made.
    #[derive(Debug)]
    struct Shrinks(Cursor<Vec<u8>>);
    impl io::Read for Shrinks {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let list = self.0.get_ref().len() as u64 - 3;
            if self.0.position() >= list {
                return Ok(0);
            }
            self.0.read(buffer)
        }
    }
    impl io::Seek for Shrinks {
        fn seek(&mut self, to: io::SeekFrom) -> io::Result<u64> {
            self.0.seek(to)
        }
    }
    let plan = archive
        .plan(Edit::new(), Shrinks(Cursor::new(old.clone())))
        .unwrap();
    let error = plan
        .write(Cursor::new(Vec::new()), |_, _| Ok(()))
        .unwrap_err();
    assert!(matches!(error, Error::Changed), "{error:?}");
}

#[test]
fn a_callback_counts_and_stops_the_work() {
    let old = top(
        &format!(
            r#""a":{{"size":200000,"offset":"0"}},"b":{{"size":1,"offset":"200000","integrity":{}}}"#,
            integrity(b"b", BLOCK)
        ),
        &[&[7; 200_000][..], b"b"].concat(),
    );
    let archive = open(&old);
    let new_data = vec![1_u8; 100_000];
    // Stop at each call, one after another, until the work comes to its end.
    let mut reached = Vec::new();
    for stop in 0.. {
        let mut calls = 0;
        let mut last = None;
        let mut watch = |progress| {
            calls += 1;
            last = Some(progress);
            if calls > stop {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let mut changes = Edit::new();
        changes.add_file("new", size(&new_data), false, new_data.clone());
        let mut new = Cursor::new(Vec::new());
        let result = archive
            .plan_with_progress(changes, Cursor::new(&old), &mut watch)
            .and_then(|plan| {
                plan.write_with_progress(
                    &mut new,
                    |data, output| {
                        data.chunks(30_000)
                            .try_for_each(|part| output.write_all(part))
                    },
                    &mut watch,
                )
            })
            .and_then(|written| {
                let opened = Archive::open(&mut new)?;
                written.verify_with_progress(&opened, &mut new, &mut watch)
            });
        let last = last.unwrap();
        reached.push(last.phase);
        match result {
            Err(Error::Canceled) => {}
            Ok(verified) => {
                assert_eq!(verified.unchecked, 1);
                assert_eq!((last.done, last.total), (2, 3));
                assert_eq!(last.bytes, 300_001);
                break;
            }
            Err(error) => panic!("{error:?}"),
        }
    }
    reached.dedup();
    assert_eq!(reached, [Phase::Planning, Phase::Writing, Phase::Checking]);
}

/// Data that does not match its SHA-256 before the change is copied as it is
/// and reported.
#[test]
fn a_kept_file_that_was_damaged_before_is_copied_as_it_is() {
    let list = format!(
        r#""x":{{"size":1,"offset":"7"}},"bad":{{"size":3,"offset":"0","integrity":{}}},"good":{{"size":4,"offset":"3","integrity":{}}},"part":{{"size":2,"offset":"4","integrity":{}}},"y":{{"size":0}}"#,
        integrity(b"bbb", BLOCK),
        integrity(b"good", BLOCK),
        integrity(b"no", BLOCK),
    );
    let old = top(&list, b"badgoodx");
    let archive = open(&old);
    let mut changes = Edit::new();
    changes.remove(0);
    let mut new = Cursor::new(Vec::new());
    let written = archive
        .plan(changes, Cursor::new(&old))
        .unwrap()
        .write(&mut new, |_, _| Ok(()))
        .unwrap();
    let opened = Archive::open(&mut new).unwrap();
    let verified = written.verify(&opened, &mut new).unwrap();
    assert_eq!(verified.damaged, [0, 2]);
    assert_eq!(verified.unchecked, 1);
}

/// Each byte of the list and of the data counts.
#[test]
fn a_new_archive_that_is_not_as_it_was_written_is_found() {
    let list = format!(
        r#""a":{{"size":3,"offset":"2","integrity":{}}},"b":{{"size":2,"offset":"0"}}"#,
        integrity(b"aaa", BLOCK)
    );
    let old = top(&list, b"bbaaa?");
    let archive = open(&old);
    let write = || {
        let mut changes = Edit::new();
        changes.add_file("new", 3, true, b"new".to_vec());
        let mut new = Cursor::new(Vec::new());
        let written = archive
            .plan(changes, Cursor::new(&old))
            .unwrap()
            .write(&mut new, |data, output| output.write_all(&data))
            .unwrap();
        (written, new.into_inner())
    };
    let (_, good) = write();
    let mut opened = 0;
    let list = 16..16 + stored(&good).0.len();
    let data = good.len() - stored(&good).1.len()..good.len();
    for at in list.chain(data) {
        let (written, mut new) = write();
        new[at] ^= 1;
        let Ok(archive) = Archive::open(Cursor::new(&new)) else {
            continue;
        };
        opened += 1;
        let error = written.verify(&archive, Cursor::new(&new)).unwrap_err();
        assert!(matches!(error, Error::Verification(_)), "{at}: {error:?}");
    }
    assert!(opened > good.len() / 2, "{opened}");
    let (written, mut new) = write();
    new.push(0);
    let error = written.verify(&open(&new), Cursor::new(&new)).unwrap_err();
    assert!(matches!(error, Error::Verification(_)), "{error:?}");
}
