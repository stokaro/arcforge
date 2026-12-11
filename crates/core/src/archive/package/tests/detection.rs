//! What a file opens as: by its content, never by its name, with the
//! archive around a package as the alternative.

use super::super::super::registry::builtin_registry;
use super::super::super::source::{Confidence, OpenRequest, TraversalBudget, TraversalLimits};
use super::super::super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, FilenamePolicy, preview_entry,
};
use super::build::{Newc, ar, cpio, gzip, xar, xar_file};
use super::fixtures::{Folder, fixture, fixtures};

fn budget() -> TraversalBudget {
    TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new())
}

fn open(path: &std::path::Path, choice: Option<&str>) -> Result<ArchiveSnapshot, ArchiveError> {
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let budget = budget();
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    request.open_as = choice;
    builtin_registry().open_request(path, &request)
}

#[test]
fn the_content_decides_whatever_the_name_says() {
    let folder = Folder::new();
    for fixture in fixtures() {
        // An .lzma stream has no signature, so its name is needed.
        let name = match fixture.name.rsplit_once('.') {
            Some((_, "lzma")) => "plain.lzma",
            _ => "plain.bin",
        };
        let path = folder.write(name, &fixture.bytes);
        let detection = builtin_registry()
            .detect(&path, &budget(), &ArchiveLimits::default())
            .unwrap();
        let default = &detection.interpretations[detection.default.unwrap()];
        assert_eq!(default.format, fixture.format, "{}", fixture.name);
        let ids: Vec<&str> = detection
            .interpretations
            .iter()
            .map(|item| item.id.as_str())
            .collect();
        let expected = match (fixture.format, fixture.name) {
            ("deb", "old-format.deb") => vec!["deb@0"],
            ("deb", _) => vec!["ar@0", "deb@0"],
            ("pkg", _) => vec!["xar@0", "pkg@0"],
            _ => continue,
        };
        assert_eq!(ids, expected, "{}", fixture.name);
        if expected.len() == 2 {
            assert_eq!(default.confidence, Confidence::Contents);
            assert_eq!(
                default.description(),
                format!("{} package", default.label),
                "{}",
                fixture.name
            );
        }
    }
}

#[test]
fn open_as_shows_the_members_of_the_archive_around_a_package() {
    let folder = Folder::new();
    for (name, choice, members) in [
        (
            "xz.deb",
            "ar",
            &["debian-binary", "control.tar.xz", "data.tar.xz"][..],
        ),
        (
            "component.pkg",
            "xar",
            &["Bom", "Payload", "Scripts", "PackageInfo"],
        ),
    ] {
        let path = folder.write(name, &fixture(name));
        let raw = open(&path, Some(choice)).unwrap();
        assert_eq!(raw.capabilities().format.id, choice);
        let mut names: Vec<&str> = raw
            .entries
            .iter()
            .map(|entry| entry.name.display.as_str())
            .collect();
        names.sort_unstable();
        let mut members = members.to_vec();
        members.sort_unstable();
        assert_eq!(names, members);
        let package = open(&path, None).unwrap();
        let layer = package.location.as_ref().unwrap().current().unwrap();
        assert_eq!(layer.alternatives[0].format, choice);
    }
}

/// An archive that only looks like a package opens as what it is.
#[test]
fn a_package_that_cannot_be_read_opens_as_its_archive_with_a_warning() {
    let folder = Folder::new();
    for (bytes, format, reason) in [
        (
            ar(&[("debian-binary", b"2.0\n"), ("notes", b"text")]),
            "ar",
            "no control or no data member",
        ),
        (
            ar(&[("debian-binary", b"9.0\n"), ("notes", b"text")]),
            "ar",
            "newer than format 2",
        ),
    ] {
        let path = folder.write("odd.deb", &bytes);
        let snapshot = open(&path, None).unwrap();
        assert_eq!(snapshot.capabilities().format.id, format);
        assert!(
            snapshot
                .warnings
                .iter()
                .any(|warning| warning.contains(reason)
                    && warning.contains("it opens as the AR archive it is")),
            "{:?}",
            snapshot.warnings
        );
    }
    // A XAR with a file of that name in a folder is no package.
    let path = folder.write(
        "plain.xar",
        &xar(
            &format!(
                "<file id=\"9\"><name>a</name><type>directory</type>{}</file>",
                xar_file("PackageInfo", 0, 4, 4, "application/octet-stream")
            ),
            b"text",
        ),
    );
    assert_eq!(open(&path, None).unwrap().capabilities().format.id, "xar");
}

#[test]
fn the_kinds_of_ar_archive_that_are_not_read_are_named() {
    let folder = Folder::new();
    for (bytes, name) in [
        (fixture("thin.a"), "a thin ar archive"),
        (b"<bigaf>\nanything".to_vec(), "an AIX ar archive"),
        (b"<aiaff>\nanything".to_vec(), "an old AIX ar archive"),
    ] {
        let path = folder.write("odd.a", &bytes);
        assert!(
            matches!(open(&path, None), Err(ArchiveError::Unsupported(reason)) if reason.contains(name)),
            "{name}"
        );
    }
}

/// Two bytes are no signature: the rest of an old binary header must make
/// sense too.
#[test]
fn files_that_start_like_a_header_are_not_archives() {
    let folder = Folder::new();
    for bytes in [
        &b"\xc7\x71 a file that starts with the two bytes of an old cpio"[..],
        b"\x71\xc7\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff",
        b"070701 is how this sentence starts, and it goes on for long enough to fill a header of one hundred and ten bytes",
        b"070707",
        b"0.94\nnot a package",
    ] {
        let path = folder.write("words.bin", bytes);
        let detection = builtin_registry()
            .detect(&path, &budget(), &ArchiveLimits::default())
            .unwrap();
        assert!(
            detection.interpretations.is_empty(),
            "{:?}",
            detection.interpretations
        );
    }
}

#[test]
fn a_package_inside_another_archive_opens_there() {
    let folder = Folder::new();
    let deb = fixture("zstd.deb");
    let rpm = fixture("v4-xz.rpm");
    let path = folder.write("outer.a", &ar(&[("a.deb", &deb), ("b.rpm", &rpm)]));
    let outer = open(&path, None).unwrap();
    for (entry, format, file) in [
        (0, "deb", "etc/arcforge-fixture.conf"),
        (1, "rpm", "etc/arcforge-fixture.conf"),
    ] {
        let policy = FilenamePolicy::default();
        let limits = ArchiveLimits::default();
        let budget = budget();
        let inner = builtin_registry()
            .open_nested(&outer, entry, &OpenRequest::new(&policy, &limits, &budget))
            .unwrap();
        assert_eq!(inner.capabilities().format.id, format);
        let id = inner
            .entries
            .iter()
            .find(|entry| entry.name.display == file)
            .unwrap()
            .id;
        let preview = preview_entry(&inner, id, &limits, &CancellationToken::new()).unwrap();
        assert_eq!(preview.bytes, b"setting=1\n");
    }
}

#[test]
fn a_compressed_cpio_keeps_its_stream_as_the_alternative() {
    let folder = Folder::new();
    let archive = cpio(&[Newc {
        name: "a.txt",
        data: b"alpha\n",
        ..Newc::default()
    }]);
    let path = folder.write("notes.bin", &gzip(&archive));
    let snapshot = open(&path, None).unwrap();
    assert_eq!(snapshot.capabilities().format.id, "cpio");
    let layer = snapshot.location.as_ref().unwrap().current().unwrap();
    assert_eq!(layer.interpretation.confidence, Confidence::Payload);
    assert_eq!(layer.alternatives[0].format, "gzip");
}
