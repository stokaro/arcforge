//! Names that the destination cannot use, in a TAR that is written as it is
//! read (#1059): each entry gets its name as it arrives, and the preview and
//! the extraction of the opened archive give the same ones.

use super::super::super::super::extraction::{test_names, test_rules};
use super::super::super::super::{NameProblem, preview_extraction};
use super::*;
use std::collections::BTreeSet;

/// Extract `bytes` both ways and compare the reports with each other and
/// with the preview.
fn same_names(what: &str, bytes: &[u8], options: &ExtractionOptions) -> ExtractionReport {
    let folder = Folder::new();
    let path = folder.write("names.tar", bytes);
    let preview = preview_extraction(
        &open(&path).unwrap(),
        &ExtractionSelection::All,
        &folder.path("preview"),
        options,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap_or_else(|error| panic!("{what}: {error:?}"));
    let (indexed, streamed) = same_tree("names.tar", bytes, options);
    let streamed = streamed.report;
    assert_eq!(streamed.status, ExtractionStatus::Completed, "{what}");
    assert_eq!(streamed.error, None, "{what}");
    assert_eq!(streamed.changed_names, indexed.changed_names, "{what}");
    assert_eq!(streamed.entries_planned, indexed.entries_planned, "{what}");
    // The preview also has the names of what is not written in the end.
    let skipped_id = |id| streamed.skipped.iter().any(|item| item.entry_id == id);
    let previewed: Vec<_> = preview
        .changed_names
        .into_iter()
        .filter(|name| {
            streamed.changed_names.contains(name)
                || (name.entry_id.is_some() && !skipped_id(name.entry_id))
        })
        .collect();
    assert_eq!(previewed, streamed.changed_names, "{what}");
    let skipped = |report: &ExtractionReport| {
        let mut skipped: Vec<_> = report
            .skipped
            .iter()
            .map(|item| {
                let path = item.path.trim_end_matches('/').to_owned();
                (item.entry_id, path, format!("{:?}", item.reason))
            })
            .collect();
        skipped.sort();
        skipped
    };
    assert_eq!(skipped(&streamed), skipped(&indexed), "{what}");
    let mut outputs = [streamed.outputs.clone(), indexed.outputs.clone()];
    outputs.iter_mut().for_each(|paths| paths.sort());
    assert_eq!(outputs[0], outputs[1], "{what}");
    streamed
}

fn written(report: &ExtractionReport) -> Vec<(&str, &str)> {
    let names = report.changed_names.iter();
    names.map(|name| (&*name.path, &*name.written)).collect()
}

#[test]
fn a_streamed_entry_gets_its_name_as_it_arrives() {
    let _rules = test_rules::windows();
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "a?.txt", b"1")
        // Its own name was given away.
        .file(Magic::Ustar, "a_.txt", b"2")
        .file(Magic::Ustar, "a_ (1).txt", b"3")
        .file(Magic::Ustar, "A_.TXT", b"4")
        .directory(Magic::Ustar, "docs./")
        .file(Magic::Ustar, "docs./x", b"5")
        .file(Magic::Ustar, "docs./aux.c", b"6")
        .file(Magic::Ustar, "notes.txt:hidden", b"7")
        .directory(Magic::Ustar, "DOCS./")
        .file(Magic::Ustar, "DOCS./y", b"8");
    let bytes = raw.end();
    let report = same_names("names", &bytes, &ExtractionOptions::default());
    assert_eq!(
        written(&report),
        [
            ("A_.TXT", "A_ (3).TXT"),
            ("DOCS.", "docs_"),
            ("a?.txt", "a_.txt"),
            ("a_ (1).txt", "a_ (2).txt"),
            ("a_.txt", "a_ (1).txt"),
            ("docs.", "docs_"),
            ("docs./aux.c", "docs_/aux_.c"),
            ("notes.txt:hidden", "notes.txt_hidden"),
        ]
    );
    assert_eq!(report.changed_names[1].problem, NameProblem::SameFolder);
    // A selection, an existing folder or a flat extraction is no stream. It
    // knows all names, and an entry whose own name fits keeps it.
    let folder = Folder::new();
    let path = folder.write("names.tar", &bytes);
    let output = folder.path("existing");
    fs::create_dir(&output).unwrap();
    let existing = ExtractionOptions {
        placement: Placement::ExistingDirectory,
        ..ExtractionOptions::default()
    };
    let report = indexed(&path, &output, &existing).unwrap();
    assert_eq!(report.changed_names[0].written, "a_ (2).txt");
    assert_eq!(fs::read(output.join("a_.txt")).unwrap(), b"2");
    // With Stop it is refused, before the entry is written.
    let output = folder.path("strict");
    let refused = indexed(&path, &output, &strict());
    assert!(matches!(
        refused,
        Err(ArchiveError::UnsafeEntryPath { entry_id: 0, .. })
    ));
    assert!(matches!(
        streamed_with(
            &path,
            &output,
            &strict(),
            &CancellationToken::new(),
            &mut |_| {}
        ),
        Ok(StreamedExtraction::NotStreamed(_))
    ));
    assert!(!output.exists());
}

#[test]
fn links_follow_a_streamed_file_with_another_name() {
    let _rules = test_rules::windows();
    let mut raw = Raw::default();
    raw.link(b'1', "early", "late?")
        .file(Magic::Ustar, "file?", b"data")
        .link(b'1', "hard", "file?")
        .link(b'1', "hard:2", "hard")
        .file(Magic::Ustar, "late?", b"late")
        .file(Magic::Ustar, "d", b"a file")
        .file(Magic::Ustar, "d/x", b"below")
        .link(b'1', "to-below", "d/x");
    let bytes = raw.end();
    let report = same_names("links", &bytes, &ExtractionOptions::default());
    assert_eq!(
        written(&report),
        [
            ("d", "d (1)"),
            ("file?", "file_"),
            ("hard:2", "hard_2"),
            ("late?", "late_"),
        ]
    );
    let folder = Folder::new();
    let path = folder.write("names.tar", &bytes);
    let output = folder.path("out");
    streamed(&path, &output, &ExtractionOptions::default()).unwrap();
    for (name, data) in [
        ("early", "late"),
        ("hard", "data"),
        ("hard_2", "data"),
        ("to-below", "below"),
    ] {
        assert_eq!(fs::read(output.join(name)).unwrap(), data.as_bytes());
    }
}

#[test]
fn a_streamed_entry_that_replaces_one_gets_its_name() {
    let _rules = test_rules::windows();
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "a?", b"first")
        .file(Magic::Ustar, "a*", b"other")
        .file(Magic::Ustar, "a?", b"second")
        .file(Magic::Ustar, "a_", b"own");
    let report = same_names("replaced", &raw.end(), &ExtractionOptions::default());
    assert_eq!(
        written(&report),
        [("a*", "a_ (1)"), ("a?", "a_"), ("a_", "a_ (2)")]
    );
    assert_eq!(report.files_written, 3);
}

#[test]
fn a_file_that_appears_in_the_new_folder_is_not_touched() {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "a.txt", b"first")
        .file(Magic::Ustar, "b.txt", b"second")
        .link(b'1', "c.txt", "a.txt");
    let folder = Folder::new();
    let path = folder.write("names.tar", &raw.end());
    let output = folder.path("output");
    let mut mine = false;
    let extracted = streamed_with(
        &path,
        &output,
        &ExtractionOptions::default(),
        &CancellationToken::new(),
        &mut |progress| {
            if progress.completed_entries == 1 && !mine {
                mine = true;
                for name in ["b.txt", "b (1).txt", "c.txt"] {
                    fs::write(output.join(name), b"mine").unwrap();
                }
            }
        },
    )
    .unwrap();
    let StreamedExtraction::Extracted(stream) = extracted else {
        panic!("not streamed");
    };
    let read = |name: &str| fs::read(output.join(name)).unwrap();
    for name in ["b.txt", "b (1).txt", "c.txt"] {
        assert_eq!(read(name), b"mine");
    }
    assert_eq!(stream.report.status, ExtractionStatus::Completed);
    assert_eq!(
        written(&stream.report),
        [("b.txt", "b (2).txt"), ("c.txt", "c (1).txt")]
    );
    assert_eq!(read("b (2).txt"), b"second");
    assert_eq!(read("c (1).txt"), b"first");
}

/// The disk has a file of the stream by a second name, `LONGFI~1.TXT`, and
/// a later entry has that name and is then replaced.
#[test]
fn a_streamed_entry_never_takes_the_second_name_of_another() {
    let _names = test_names::second(&["LONGFI~1.TXT", "LONGFO~1"]);
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "LongFileName.txt", b"long")
        .file(Magic::Ustar, "LONGFI~1.TXT", b"short")
        .file(Magic::Ustar, "LONGFO~1/a", b"in short")
        .link(b'1', "LONGFO~1/link", "later")
        .file(Magic::Ustar, "LONGFI~1.TXT", b"short again")
        .file(Magic::Ustar, "later", b"linked");
    let folder = Folder::new();
    let path = folder.write("names.tar", &raw.end());
    let output = folder.path("output");
    let mut mine = false;
    let extracted = streamed_with(
        &path,
        &output,
        &ExtractionOptions::default(),
        &CancellationToken::new(),
        &mut |progress| {
            if progress.completed_entries == 1 && !mine {
                mine = true;
                let long = output.join("LongFileName.txt");
                fs::hard_link(long, output.join("LONGFI~1.TXT")).unwrap();
                fs::create_dir(output.join("LONGFO~1")).unwrap();
                fs::write(output.join("LONGFO~1/a"), b"in long").unwrap();
            }
        },
    )
    .unwrap();
    let StreamedExtraction::Extracted(stream) = extracted else {
        panic!("not streamed");
    };
    assert_eq!(stream.report.status, ExtractionStatus::Completed);
    assert_eq!(
        written(&stream.report),
        [
            ("LONGFI~1.TXT", "LONGFI~1 (1).TXT"),
            ("LONGFO~1", "LONGFO~1 (1)"),
        ]
    );
    for (name, data) in [
        ("LongFileName.txt", "long"),
        ("LONGFI~1 (1).TXT", "short again"),
        ("LONGFO~1/a", "in long"),
        ("LONGFO~1 (1)/a", "in short"),
        ("LONGFO~1 (1)/link", "linked"),
    ] {
        let read = fs::read(output.join(name)).unwrap();
        assert_eq!(read, data.as_bytes(), "{name}");
    }
}

/// A `._` file that holds something else than metadata is an ordinary file,
/// also when a later entry replaces it.
#[test]
fn a_replaced_file_that_only_looks_like_metadata_keeps_its_name() {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "._a", b"an ordinary file")
        .file(Magic::Ustar, "._a/._a", b"below")
        .file(Magic::Ustar, "._a", b"replaced");
    let bytes = raw.end();
    for apple_double in [AppleDoubleChoice::Skip, AppleDoubleChoice::Keep] {
        let options = ExtractionOptions {
            apple_double,
            ..ExtractionOptions::default()
        };
        let report = same_names("ordinary", &bytes, &options);
        assert_eq!(written(&report), [("._a", "._a (1)")]);
        assert!(report.changed_names[0].directory);
    }
}

#[test]
fn a_kept_metadata_file_goes_with_its_streamed_item() {
    let _rules = test_rules::windows();
    let metadata = build([0; 32], &[("com.example.x", b"x")], b"");
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "._a?", &metadata)
        // It would take the name that the item gets.
        .file(Magic::Ustar, "a_", b"other")
        .file(Magic::Ustar, "a?", b"data")
        .file(Magic::Ustar, "b?", b"data")
        .file(Magic::Ustar, "._b?", &metadata);
    let options = ExtractionOptions {
        apple_double: AppleDoubleChoice::Keep,
        ..ExtractionOptions::default()
    };
    let report = same_names("metadata", &raw.end(), &options);
    assert_eq!(
        written(&report),
        [
            ("._a?", "._a_"),
            ("._b?", "._b_"),
            ("a?", "a_"),
            ("a_", "a_ (1)"),
            ("b?", "b_"),
        ]
    );
}

#[test]
fn many_equal_names_in_a_stream_take_one_step_each() {
    let _rules = test_rules::windows();
    const COUNT: usize = 5_000;
    let mut raw = Raw::default();
    for index in 0..COUNT {
        // Different in the archive, and one name on the disk.
        let name: String = (0..13)
            .map(|bit| if index >> bit & 1 == 0 { '?' } else { '*' })
            .collect();
        raw.file(Magic::Ustar, &name, b"x");
    }
    let folder = Folder::new();
    let path = folder.write("names.tar", &raw.end());
    let output = folder.path("out");
    let report = streamed(&path, &output, &ExtractionOptions::default())
        .unwrap()
        .report;
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(report.changed_names.len(), COUNT);
    let last = format!("{} ({})", "_".repeat(13), COUNT - 1);
    assert!(output.join(last).exists());
}

/// A small generator, so that a failure can be repeated.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }

    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len())]
    }
}

/// Whatever the entries are, the stream, the opened archive and the preview
/// give one set of names.
#[test]
fn a_stream_and_a_plan_agree_on_every_name() {
    const PLAIN: &[&str] = &[
        "a", "A", "a?", "a*", "a_", "a_ (1)", "a (1)", "b.", "b_", "aux", "aux_",
    ];
    const COMPANIONS: &[&str] = &["._a", "._a?", "._A", "._a_", "._b.", "._a (1)"];
    let _rules = test_rules::windows();
    let metadata = build([0; 32], &[("com.example.x", b"x")], b"");
    for seed in 1..=600_u64 {
        let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let (choice, companions, links) = match seed % 4 {
            0 => (AppleDoubleChoice::Keep, true, false),
            1 => (AppleDoubleChoice::Keep, true, true),
            2 => (AppleDoubleChoice::Skip, false, false),
            // Apply where the system has it.
            _ => (AppleDoubleChoice::default(), true, true),
        };
        let mut described = String::new();
        let mut raw = Raw::default();
        // A link to metadata that is not written is no file either.
        let linked = companions && choice == AppleDoubleChoice::Keep;
        // A link that waits for an entry that is replaced ends elsewhere in a
        // stream, also with names that all fit.
        let mut used = BTreeSet::new();
        let path = |random: &mut Random, companions: bool| {
            let mut path = String::new();
            for _ in 0..random.below(3) {
                path.push_str(random.pick(PLAIN));
                path.push('/');
            }
            let last = if companions && random.below(3) == 0 {
                random.pick(COMPANIONS)
            } else {
                random.pick(PLAIN)
            };
            path + last
        };
        for index in 0..4 + random.below(12) {
            let name = path(&mut random, companions);
            if links && !used.insert(name.clone()) {
                continue;
            }
            match random.below(if links { 9 } else { 5 }) {
                0 => {
                    described.push_str(&format!("{name}/, "));
                    raw.directory(Magic::Ustar, &format!("{name}/"));
                }
                5 | 6 => {
                    let target = path(&mut random, linked);
                    described.push_str(&format!("{name} = {target}, "));
                    raw.link(b'1', &name, &target);
                }
                8 => {
                    let target = path(&mut random, linked);
                    described.push_str(&format!("{name} -> {target}, "));
                    raw.link(b'2', &name, &target);
                }
                _ => {
                    described.push_str(&format!("{name}, "));
                    let companion = name.rsplit('/').next().unwrap().starts_with("._");
                    if companion {
                        raw.file(Magic::Ustar, &name, &metadata);
                    } else {
                        raw.file(Magic::Ustar, &name, format!("{index}").as_bytes());
                    }
                }
            }
        }
        let options = ExtractionOptions {
            apple_double: choice,
            ..ExtractionOptions::default()
        };
        same_names(&format!("{seed}: {described}"), &raw.end(), &options);
    }
}
