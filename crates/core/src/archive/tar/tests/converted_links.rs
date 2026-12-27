//! Links and special files in a conversion (#1158).

use std::collections::BTreeMap;
use std::path::Path;

use super::fixtures::{Folder, Header, Magic, Raw, open};
use crate::archive::{
    ArchiveSnapshot, CancellationToken, ConversionConsent, ConversionFormat, ConversionOptions,
    ConversionReport, EntryLink, ExtractionLimits, InputSkip, StreamLimits, begin_stream,
    convert_archive, review_conversion,
};

/// The TAR with these members: name, type, link and data.
fn archive(members: &[(&str, u8, &str, &[u8])]) -> Vec<u8> {
    let mut raw = Raw::default();
    for (name, kind, link, data) in members {
        let header = Header::new(Magic::Ustar, name.as_bytes(), *kind, data.len() as u64);
        raw.header(&header.set(157, link.as_bytes())).data(data);
    }
    raw.end()
}

/// A TAR as Linux software comes in: a folder with a program, links of every
/// kind, a device and a pipe.
fn tar() -> Vec<u8> {
    archive(&[
        ("app/", b'5', "", &b""[..]),
        ("app/lib.so.1.2", b'0', "", b"library"),
        ("app/lib.so.1", b'2', "lib.so.1.2", b""),
        ("app/lib.so", b'2', "lib.so.1", b""),
        ("app/same", b'1', "app/lib.so.1.2", b""),
        ("app/folder", b'2', ".", b""),
        ("app/outside", b'2', "/usr/share/dict", b""),
        ("app/loop", b'2', "loop", b""),
        ("app/null", b'3', "", b""),
        ("app/pipe", b'6', "", b""),
    ])
}

fn convert(
    source: &ArchiveSnapshot,
    output: &Path,
    format: ConversionFormat,
    follow_links: bool,
) -> ConversionReport {
    convert_archive(
        source,
        output,
        ConversionOptions {
            format,
            consent: ConversionConsent {
                follow_links,
                ..ConversionConsent::default()
            },
        },
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

/// What each entry is: a folder, the data of a file, or where a link leads.
fn entries(snapshot: &ArchiveSnapshot) -> BTreeMap<String, String> {
    let cancel = CancellationToken::new();
    let limits = StreamLimits::user_started();
    let mut stream = begin_stream(snapshot, &limits, &cancel).unwrap();
    let mut found = BTreeMap::new();
    for entry in &snapshot.entries {
        let mut data = Vec::new();
        let what = match &entry.link {
            Some(EntryLink::HardLink { source }) => {
                format!("= {}", snapshot.entry(*source).unwrap().name.display)
            }
            Some(EntryLink::Symbolic {
                target: Some(target),
                ..
            }) => format!("-> {target}"),
            _ if entry.is_directory => "folder".into(),
            link => {
                stream
                    .verify_entry(entry.id, &mut data, &mut |_| {})
                    .unwrap();
                let arrow = if link.is_some() { "-> " } else { "" };
                format!("{arrow}{}", String::from_utf8(data).unwrap())
            }
        };
        found.insert(entry.name.display.clone(), what);
    }
    found
}

fn expected(items: &[(&str, &str)]) -> BTreeMap<String, String> {
    items
        .iter()
        .map(|&(name, what)| (name.to_owned(), what.to_owned()))
        .collect()
}

fn left_out(report: &ConversionReport) -> Vec<(&str, &InputSkip)> {
    let items = report.review.left_out.iter();
    items
        .map(|item| (item.path.as_str(), &item.reason))
        .collect()
}

#[test]
fn links_stay_links_where_the_format_has_them() {
    let folder = Folder::new();
    let source = open(&folder.write("source.tar", &tar())).unwrap();
    let links = [
        ("app/", "folder"),
        ("app/lib.so.1.2", "library"),
        ("app/lib.so.1", "-> lib.so.1.2"),
        ("app/lib.so", "-> lib.so.1"),
        ("app/folder", "-> ."),
        ("app/outside", "-> /usr/share/dict"),
        ("app/loop", "-> loop"),
    ];
    for (format, name, same) in [
        (ConversionFormat::Tar, "a.tar", "= app/lib.so.1.2"),
        (ConversionFormat::Zip, "a.zip", "library"),
    ] {
        let output = folder.path(name);
        let report = convert(&source, &output, format, false);
        let mut wanted = expected(&links);
        wanted.insert("app/same".into(), same.into());
        let written = open(&output).unwrap();
        assert_eq!(entries(&written), wanted, "{name}");
        assert_eq!(
            left_out(&report),
            [
                ("app/null", &InputSkip::Special),
                ("app/pipe", &InputSkip::Special)
            ],
            "{name}"
        );
        assert_eq!(
            (report.written.files, report.written.links),
            (2, 5),
            "{name}"
        );
        assert_eq!(
            report.link_warnings.len(),
            1,
            "{name}: {:?}",
            report.link_warnings
        );

        // The links come through a second conversion, from the ZIP as well.
        let again = folder.path(&format!("again-{name}"));
        convert(&written, &again, format, false);
        assert_eq!(entries(&open(&again).unwrap()), wanted, "{name}");
    }
}

#[test]
fn a_7z_has_no_links_and_the_report_names_each() {
    let folder = Folder::new();
    let source = open(&folder.write("source.tar", &tar())).unwrap();
    let output = folder.path("a.7z");
    let review = review_conversion(
        &source,
        &output,
        ConversionFormat::SevenZip,
        ConversionConsent::default(),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let report = convert(&source, &output, ConversionFormat::SevenZip, false);
    assert_eq!(review.left_out, report.review.left_out);
    let mut names: Vec<_> = left_out(&report)
        .into_iter()
        .map(|(name, reason)| (name, *reason == InputSkip::Link))
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            ("app/folder", true),
            ("app/lib.so", true),
            ("app/lib.so.1", true),
            ("app/loop", true),
            ("app/null", false),
            ("app/outside", true),
            ("app/pipe", false),
        ]
    );
    assert_eq!(
        entries(&open(&output).unwrap()),
        expected(&[
            ("app/", "folder"),
            ("app/lib.so.1.2", "library"),
            ("app/same", "library")
        ])
    );
}

#[test]
fn the_file_of_a_link_is_stored_when_the_user_asks_for_it() {
    let folder = Folder::new();
    let source = open(&folder.write("source.tar", &tar())).unwrap();
    let files = [
        ("app/", "folder"),
        ("app/lib.so.1.2", "library"),
        ("app/lib.so.1", "library"),
        ("app/lib.so", "library"),
        ("app/same", "library"),
    ];
    let output = folder.path("a.7z");
    let report = convert(&source, &output, ConversionFormat::SevenZip, true);
    assert_eq!(entries(&open(&output).unwrap()), expected(&files));
    let missing: Vec<_> = left_out(&report)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(
        missing,
        [
            "app/null",
            "app/pipe",
            "app/folder",
            "app/outside",
            "app/loop"
        ]
    );

    // A ZIP keeps the links that lead to no file.
    let output = folder.path("a.zip");
    let report = convert(&source, &output, ConversionFormat::Zip, true);
    let links = [
        ("app/folder", "-> ."),
        ("app/outside", "-> /usr/share/dict"),
        ("app/loop", "-> loop"),
    ];
    assert_eq!(
        entries(&open(&output).unwrap()),
        expected(&[&files[..], &links[..]].concat())
    );
    assert_eq!(left_out(&report).len(), 2);
}

/// The newer copy that `tar -r` adds replaces the older one, as in an
/// extraction, and a link whose file is missing has nothing to store.
#[test]
fn replaced_entries_and_links_to_nothing_are_named() {
    let bytes = archive(&[
        ("file", b'0', "", &b"old"[..]),
        ("file", b'0', "", b"new"),
        ("nowhere", b'1', "gone", b""),
    ]);
    let folder = Folder::new();
    let source = open(&folder.write("source.tar", &bytes)).unwrap();
    let output = folder.path("a.zip");
    let report = convert(&source, &output, ConversionFormat::Zip, false);
    assert_eq!(
        entries(&open(&output).unwrap()),
        expected(&[("file", "new")])
    );
    let left_out = left_out(&report);
    assert_eq!(left_out.len(), 2);
    assert_eq!(left_out[0], ("file", &InputSkip::Superseded));
    assert_eq!(left_out[1].0, "nowhere");
    assert!(matches!(left_out[1].1, InputSkip::LinkTarget { .. }));
}
