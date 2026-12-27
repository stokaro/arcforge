//! Every fixture against what the tool that wrote it lists and extracts.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use super::super::super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryId, EntryKind, EntryLink,
    ExtractionLimits, ExtractionOptions, ExtractionSelection, IntegrityMode, NameChoice,
    SkipReason, StreamLimits, TestOutcome, TestReport, extract_archive_with, preview_entry,
    test_archive,
};
use super::fixtures::{Expected, Fixture, Folder, expected, fixture, fixtures, open_bytes};

/// The path ArcForge gives the entry that `pkgutil` extracts to `path`.
/// `location` is where the package installs its payload.
fn package_path(location: &str, path: &str) -> Option<String> {
    let (component, rest) = match path.strip_prefix("component.pkg/") {
        Some(rest) => ("component.pkg/", rest),
        None => ("", path),
    };
    if rest == "Payload" || rest == "Scripts" {
        return None;
    }
    Some(match rest.strip_prefix("Payload/") {
        Some(file) => format!("{location}{file}"),
        None => format!("Package Data/{component}{rest}"),
    })
}

fn wanted(fixture: &Fixture, mut entries: Vec<Expected>) -> Vec<Expected> {
    if fixture.format == "pkg" {
        let location = match fixture.name {
            "component-pbzx.pkg" => "",
            _ => "opt/fixture/",
        };
        entries.retain_mut(|entry| match package_path(location, &entry.path) {
            Some(path) => {
                entry.path = path;
                true
            }
            None => false,
        });
    }
    entries.sort();
    entries
}

/// The entries as the corpus writes them.
fn found(snapshot: &ArchiveSnapshot) -> Vec<Expected> {
    let report = test_archive(
        snapshot,
        &BTreeSet::new(),
        IntegrityMode::Sha256,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let digests: BTreeMap<_, _> = report
        .entries
        .into_iter()
        .map(|entry| (entry.entry_id, entry.sha256))
        .collect();
    let mut entries: Vec<Expected> = snapshot
        .entries
        .iter()
        .filter(|entry| {
            let own = entry.name.display.strip_prefix("Package Data/");
            match snapshot.capabilities().format.id.as_str() {
                // The reference tools do not list these.
                "deb" => own != Some("debian-binary") && own != Some("_gpgorigin"),
                "rpm" => own.is_none(),
                // pkgutil sets the attributes these carry on their files.
                "pkg" => !format!("/{}", entry.name.display).contains("/._"),
                _ => true,
            }
        })
        .map(|entry| Expected {
            path: entry.name.display.trim_end_matches('/').to_owned(),
            kind: match entry.kind {
                EntryKind::File => "file",
                EntryKind::Directory => "directory",
                EntryKind::Symlink => "symlink",
                EntryKind::Special => "special",
            }
            .to_owned(),
            mode: entry
                .unix_mode
                .filter(|_| entry.kind != EntryKind::Symlink)
                .map(|mode| mode & 0o7777),
            // The tools give a hard link the size of its file.
            size: match entry.link {
                Some(EntryLink::HardLink { source }) => snapshot.entry(source).unwrap().size,
                _ => entry.size,
            },
            sha256: digests.get(&entry.id).cloned().flatten(),
            target: match &entry.link {
                Some(EntryLink::Symbolic { target, .. }) => target.clone().unwrap(),
                _ => String::new(),
            },
        })
        .collect();
    entries.sort();
    entries
}

fn open_fixture(folder: &Folder, fixture: &Fixture) -> Result<ArchiveSnapshot, ArchiveError> {
    if fixture.name == "thin.a" {
        let path = folder.write(fixture.name, &fixture.bytes);
        let short = folder.write("short.txt", b"short\n");
        let odd = folder.write("odd.txt", b"odd length\n\n\n");
        return Ok(super::thin::choose(
            &path,
            &[("short.txt", &short), ("odd.txt", &odd)],
        ));
    }
    open_bytes(folder, fixture.name, &fixture.bytes)
}

#[test]
fn every_fixture_lists_and_reads_as_its_own_tool_does() {
    let expected = expected();
    let folder = Folder::new();
    for fixture in fixtures() {
        let snapshot = open_fixture(&folder, &fixture)
            .unwrap_or_else(|error| panic!("{}: {error}", fixture.name));
        assert_eq!(
            snapshot.capabilities().format.id,
            fixture.format,
            "{}",
            fixture.name
        );
        let wanted = wanted(&fixture, expected[fixture.name].clone());
        let found = found(&snapshot);
        for (found, mut wanted) in found.iter().zip(wanted.iter().cloned()) {
            if fixture.format == "pkg" && found.path.starts_with("Package Data/") {
                // pkgutil does not keep the modes the archive records for
                // the package's own members, where there are any.
                wanted.mode = found.mode;
            }
            assert_eq!(*found, wanted, "{}", fixture.name);
        }
        assert_eq!(found.len(), wanted.len(), "{}", fixture.name);
    }
}

/// What Test reports for an intact file of each kind: the outcome, and the
/// files nothing in the archive checks.
#[test]
fn a_test_reports_what_each_format_lets_it_check() {
    let folder = Folder::new();
    for fixture in fixtures() {
        let snapshot = open_fixture(&folder, &fixture).unwrap();
        let report = test(&snapshot);
        assert!(!report.checks.is_empty(), "{}", fixture.name);
        assert_eq!(report.damaged, 0, "{}", fixture.name);
        let unchecked: Vec<&str> = report
            .problems()
            .filter(|entry| snapshot.entry(entry.entry_id).unwrap().kind == EntryKind::File)
            .map(|entry| entry.name.as_str())
            .collect();
        match fixture.name {
            // Nothing in these covers a member's data.
            "newc.cpio" | "odc.cpio" | "bin.cpio" | "bin-swapped.cpio" | "newc.cpio.lzma" => {
                assert_eq!(report.outcome, TestOutcome::Unverified);
                assert_eq!(unchecked.len(), 7, "{}", fixture.name);
            }
            _ if fixture.format == "ar" => {
                assert_eq!(report.outcome, TestOutcome::Unverified);
                assert_eq!(report.verified, 0, "{}", fixture.name);
            }
            // The md5sums list covers the installed files, hard links apart.
            "stored.deb" | "lzma-signed.deb" => {
                assert_eq!(report.outcome, TestOutcome::Unverified);
                assert!(
                    unchecked
                        .iter()
                        .all(|name| name.starts_with("Package Data/") || name.contains("README")),
                    "{}: {unchecked:?}",
                    fixture.name
                );
            }
            _ if fixture.format == "rpm" => {
                assert_eq!(unchecked, ["Package Data/Signature Header"]);
            }
            // The data matched; the devices are not read, and a link has no
            // sum.
            _ if fixture.format == "cpio" && fixture.name != "ditto.cpgz" => {
                assert!(unchecked.is_empty(), "{}: {unchecked:?}", fixture.name);
            }
            _ => assert_eq!(report.outcome, TestOutcome::Verified, "{}", fixture.name),
        }
    }
}

fn test(snapshot: &ArchiveSnapshot) -> TestReport {
    test_archive(
        snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

/// The facts Info shows, of the document or of an entry.
fn facts(snapshot: &ArchiveSnapshot, entry: Option<&str>) -> BTreeMap<String, String> {
    let id = entry.map(|name| id(snapshot, name));
    snapshot
        .session
        .metadata_properties(id)
        .format_details
        .iter()
        .map(|detail| (detail.label.to_string(), detail.value.clone()))
        .collect()
}

fn id(snapshot: &ArchiveSnapshot, name: &str) -> EntryId {
    snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == name)
        .unwrap_or_else(|| panic!("{name} is listed"))
        .id
}

#[test]
fn aix_big_archives_preserve_the_member_chain_and_skip_the_indexes() {
    use sha2::Digest as _;
    let folder = Folder::new();
    let open = |archive: &[u8]| open_bytes(&folder, "big.a", archive).unwrap();
    let data = open(include_bytes!(
        "../../../../../../tests/fixtures/package-variants/aix-files.bin"
    ));
    assert_eq!(data.capabilities().format.id, "ar");
    assert_eq!(facts(&data, None)["Layout"], "AIX big archive");
    assert_eq!(
        data.entries
            .iter()
            .map(|e| e.name.display.as_str())
            .collect::<Vec<_>>(),
        ["one", "Long file name with spaces.txt", "empty"]
    );
    assert_eq!(preview(&data, "one"), b"plain\n");
    assert_eq!(
        preview(&data, "Long file name with spaces.txt"),
        b"File in the archive.\n"
    );
    assert!(preview(&data, "empty").is_empty());
    let objects = open(include_bytes!(
        "../../../../../../tests/fixtures/package-variants/aix-symbols.bin"
    ));
    assert_eq!(objects.entries.len(), 2);
    for (name, expected) in [
        (
            "first.o",
            "96fc4166e5fb00195c307a59ef1d7d5b00f590503505a0722e6fb18bd012204a",
        ),
        (
            "second.o",
            "312d2df48900082c6ace93831795c196fe86ebad758f949cc93131db54df8bff",
        ),
    ] {
        assert_eq!(
            format!("{:x}", sha2::Sha256::digest(preview(&objects, name))),
            expected
        );
    }
    let empty = open(include_bytes!(
        "../../../../../../tests/fixtures/package-variants/aix-empty.bin"
    ));
    assert!(empty.entries.is_empty());
}

#[test]
fn aix_uses_chain_order_even_when_members_move() {
    // Relocate "one" after the second member without changing their links' order.
    let folder = Folder::new();
    let mut bytes =
        include_bytes!("../../../../../../tests/fixtures/package-variants/aix-files.bin").to_vec();
    bytes[128..418].rotate_left(124);
    for (field, position) in [
        (68, 294),
        (294 + 20, 128),
        (128 + 40, 294),
        (418 + 40, 128),
        (538 + 114 + 20, 294),
        (538 + 114 + 40, 128),
    ] {
        bytes[field..field + 20].copy_from_slice(format!("{position:<20}").as_bytes());
    }
    let snapshot = open_bytes(&folder, "reordered.a", &bytes).unwrap();
    assert_eq!(snapshot.entries[0].name.display, "one");
    assert_eq!(preview(&snapshot, "one"), b"plain\n");
    assert_eq!(
        preview(&snapshot, "Long file name with spaces.txt"),
        b"File in the archive.\n"
    );
}

#[test]
fn aix_symbol_payload_is_not_read_as_metadata() {
    let folder = Folder::new();
    let mut bytes =
        include_bytes!("../../../../../../tests/fixtures/package-variants/aix-symbols.bin")
            .to_vec();
    // Enlarge the last index. It is an opaque region, not a member.
    let size = 1024 * 1024;
    bytes[1192..1212].copy_from_slice(format!("{size:<20}").as_bytes());
    bytes.resize(1192 + 114 + size, 0);
    let path = folder.write("symbols.a", &bytes);
    let limits = ArchiveLimits {
        max_metadata_bytes: 65536,
        ..ArchiveLimits::default()
    };
    let snapshot = super::super::super::open_archive(
        &path,
        &Default::default(),
        &limits,
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(
        facts(&snapshot, None)["64-bit symbol table"],
        "1048576 bytes, not listed"
    );
    assert_eq!(snapshot.entries.len(), 2);
}

#[test]
fn rpm6_reads_sha3_checks_for_individual_files() {
    let folder = Folder::new();
    let rpm = include_bytes!("../../../../../../tests/fixtures/package-variants/sha3-files.rpm");
    let doc = open_bytes(&folder, "files.rpm", rpm).unwrap();
    for (name, data, digest) in [
        (
            "one",
            "Morning\n",
            "1e46a908a1218c7848ab8b276115e1793659729c6fa12d4ee7547b4b85ba6247",
        ),
        (
            "two",
            "Evening\n",
            "18b64d6169d002911e4c82bcfccf4808f6f23e96b1a6e1272d5b5f26883c5aea",
        ),
    ] {
        let path = format!("usr/share/archive-checks/{name}");
        assert_eq!(preview(&doc, &path), data.as_bytes());
        let details = facts(&doc, Some(&path));
        assert_eq!(
            details.get("Recorded check"),
            Some(&format!("SHA3-256: {digest}"))
        );
    }
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
}

#[test]
fn rpm6_sha3_covers_the_header_and_both_payload_forms() {
    let folder = Folder::new();
    for file in ["v6-gzip-signed.rpm", "v6-zstd.rpm"] {
        let doc = open_bytes(&folder, file, &fixture(file)).unwrap();
        let info = facts(&doc, None);
        assert_eq!(info["Header digest"], "SHA-256 and SHA3-256, matches");
        assert_eq!(
            info["Payload digest"],
            "SHA-256, SHA-512 and SHA3-256, matches"
        );
        assert_eq!(
            info["Uncompressed payload digest"],
            "SHA-256, SHA-512 and SHA3-256, matches"
        );
        assert!(!info.contains_key("Other header digest"));
    }
}

#[test]
fn info_describes_a_package_and_never_calls_a_signature_checked() {
    let folder = Folder::new();
    let open = |name| open_bytes(&folder, name, &fixture(name)).unwrap();
    for (fixture, wanted) in [
        (
            "xz.deb",
            &[
                ("Name", "arcforge-fixture"),
                ("Version", "1:1.2.3-4"),
                ("Architecture", "all"),
                ("Scripts", "postinst, prerm (shown, never run)"),
                ("Package format", "2.0"),
                ("Signature", "None in the file"),
            ][..],
        ),
        (
            "lzma-signed.deb",
            &[("Signature", "Present, not checked (_gpgorigin)")],
        ),
        (
            "v4-xz.rpm",
            &[
                ("Name", "arcforge-fixture"),
                ("Version", "1:1.2.3-4"),
                ("Package format", "RPM 4"),
                ("Header digest", "SHA-256 and SHA-1, matches"),
                ("Payload digest", "SHA-256, matches"),
                ("Header and payload digest", "MD5, matches"),
                ("CPIO layout", "SVR4 (newc)"),
                ("Signature", "None in the file"),
            ],
        ),
        (
            "v6-gzip-signed.rpm",
            &[
                ("Package format", "RPM 6"),
                ("CPIO layout", "RPM, without names"),
                ("Signature", "Present, not checked (OpenPGP)"),
            ],
        ),
        (
            "v3-rootfiles.rpm",
            &[
                ("Name", "rootfiles"),
                ("Package format", "RPM 3"),
                ("Header digest", "None"),
                ("Header and payload digest", "MD5, matches"),
                ("Signature", "Present, not checked (PGP)"),
            ],
        ),
        (
            "component.pkg",
            &[
                ("Name", "invalid.example.fixture"),
                ("Version", "1.2.3"),
                ("Install location", "/opt/fixture"),
                ("Signature", "None in the file"),
            ],
        ),
        (
            "product.pkg",
            &[
                ("Package format", "Flat product package"),
                (
                    "Component",
                    "invalid.example.fixture 1.2.3, installs to /opt/fixture",
                ),
            ],
        ),
        (
            "bzip2-sha512.xar",
            &[("Table of contents checksum", "SHA-512, matches")],
        ),
        ("gnu-long.a", &[("Long names", "GNU name table")]),
    ] {
        let facts = facts(&open(fixture), None);
        for (label, value) in wanted {
            assert_eq!(
                facts.get(*label).map(String::as_str),
                Some(*value),
                "{fixture} {label}: {facts:#?}"
            );
        }
        if facts.contains_key("Signature") {
            assert!(
                facts["Checks"].contains("Signatures are reported, never checked."),
                "{fixture}: {}",
                facts["Checks"]
            );
        }
    }
}

#[test]
fn an_entry_names_the_member_of_the_package_that_stores_it() {
    let folder = Folder::new();
    let path = "usr/share/arcforge-fixture/data.bin";
    for (name, entry, stored) in [
        ("xz.deb", path, "data.tar.xz"),
        ("xz.deb", "Package Data/control", "control.tar.xz"),
        ("v4-xz.rpm", path, "the payload"),
        (
            "product.pkg",
            "opt/fixture/usr/share/arcforge-fixture/data.bin",
            "component.pkg/Payload",
        ),
    ] {
        let snapshot = open_bytes(&folder, name, &fixture(name)).unwrap();
        let facts = facts(&snapshot, Some(entry));
        assert_eq!(facts["Stored in"], stored, "{name} {entry}: {facts:?}");
    }
}

#[test]
fn headers_and_scripts_are_the_bytes_of_the_file() {
    let folder = Folder::new();
    let bytes = fixture("v4-xz.rpm");
    let snapshot = open_bytes(&folder, "a.rpm", &bytes).unwrap();
    for name in [
        "Package Data/Signature Header",
        "Package Data/Header",
        "Package Data/Scripts/post",
    ] {
        let entry = snapshot.entry(id(&snapshot, name)).unwrap();
        let at = entry.local_header_offset as usize;
        assert_eq!(
            preview(&snapshot, name),
            bytes[at..at + entry.size as usize],
            "{name}"
        );
    }
    let script = String::from_utf8(preview(&snapshot, "Package Data/Scripts/post")).unwrap();
    assert!(script.contains("arcforge-fixture-script-ran"), "{script}");
    assert_eq!(
        facts(&snapshot, Some("Package Data/Scripts/preun"))["Interpreter"],
        "<lua>"
    );
    assert!(facts(&snapshot, None)["Scripts"].contains("postun (runs /sbin/ldconfig, no text)"));
    assert!(facts(&snapshot, None)["Files without data"].starts_with("1 "));
}

fn preview(snapshot: &ArchiveSnapshot, name: &str) -> Vec<u8> {
    preview_entry(
        snapshot,
        id(snapshot, name),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
    .bytes
}

#[test]
fn two_members_with_one_name_stay_two_entries() {
    let folder = Folder::new();
    let snapshot = open_bytes(&folder, "a.a", &fixture("gnu-symbols-duplicate.a")).unwrap();
    let both: Vec<_> = snapshot
        .entries
        .iter()
        .filter(|entry| entry.name.display == "short.txt")
        .collect();
    assert_eq!(both.len(), 2);
    assert_ne!(both[0].local_header_offset, both[1].local_header_offset);
    assert!(both[0].warnings.is_empty());
    assert!(
        both[1].warnings[0].contains("also occurs at entry")
            && both[1].warnings[0].contains("Neither replaces the other"),
        "{both:?}"
    );
    let contents: Vec<Vec<u8>> = both
        .iter()
        .map(|entry| {
            preview_entry(
                &snapshot,
                entry.id,
                &ArchiveLimits::default(),
                &CancellationToken::new(),
            )
            .unwrap()
            .bytes
        })
        .collect();
    assert_ne!(contents[0], contents[1]);
}

/// Two AR members of one name are two files, such as the objects of a
/// library: extraction refuses them before it writes anything, and a flat
/// extraction that keeps both writes each.
#[test]
fn ar_members_of_one_name_are_both_written_or_refused_together() {
    let folder = Folder::new();
    let snapshot = open_bytes(&folder, "a.a", &fixture("gnu-symbols-duplicate.a")).unwrap();
    let extract = |output: &std::path::Path, options: &ExtractionOptions| {
        extract_archive_with(
            &snapshot,
            &ExtractionSelection::All,
            output,
            options,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
    };
    let refused = folder.0.join("refused");
    let strict = ExtractionOptions {
        names: NameChoice::Stop,
        ..ExtractionOptions::default()
    };
    let result = extract(&refused, &strict);
    assert!(
        matches!(&result, Err(ArchiveError::PathCollision { path, .. }) if path == "short.txt"),
        "{result:?}"
    );
    assert!(!refused.exists());

    let kept = folder.0.join("kept");
    extract(&kept, &ExtractionOptions::default()).unwrap();
    let mut written: Vec<(String, u64)> = fs::read_dir(&kept)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            (name, entry.metadata().unwrap().len())
        })
        .collect();
    written.sort();
    let wanted = [("short (1).txt", 31), ("short.txt", 6), ("symbol.o", 728)];
    assert_eq!(written, wanted.map(|(name, size)| (name.to_owned(), size)));
}

/// The images that start Linux are a CPIO in the legacy LZ4 frame (#1082), or
/// in the format of lzop (#1119).
#[test]
fn a_cpio_in_lz4_or_lzop_opens_as_the_cpio() {
    use super::super::super::stream::{lz4_tests, lzop_tests};
    let folder = Folder::new();
    let cpio = fixture("newc.cpio");
    let plain = open_bytes(&folder, "newc.cpio", &cpio).unwrap();
    for (name, packed) in [
        ("initrd.img", lz4_tests::legacy(&cpio)),
        ("frame.cpio.lz4", lz4_tests::Writer::default().frame(&cpio)),
        ("initrd-lzo.img", lzop_tests::Writer::default().file(&cpio)),
    ] {
        let snapshot = open_bytes(&folder, name, &packed).unwrap();
        assert_eq!(snapshot.capabilities().format.id, "cpio", "{name}");
        assert!(found(&snapshot) == found(&plain), "{name}");
    }
}

/// Extraction to disk writes what the reference tools do, and leaves the
/// devices, owners and scripts alone.
#[test]
fn extraction_writes_the_files_and_skips_the_devices() {
    let folder = Folder::new();
    let options = ExtractionOptions {
        preserve_metadata: true,
        ..ExtractionOptions::default()
    };
    for (name, prefix) in [
        ("newc.cpio", ""),
        ("bin-swapped.cpio", ""),
        ("odc.cpio", ""),
        ("newc.cpio.zst", ""),
        ("zstd.deb", ""),
        ("v6-zstd.rpm", ""),
        ("v4-stored.rpm", ""),
        ("bzip2-sha512.xar", ""),
        ("libarchive-lzma.xar", ""),
        ("component.pkg", "opt/fixture/"),
        ("component-pbzx.pkg", ""),
    ] {
        let snapshot = open_bytes(&folder, name, &fixture(name)).unwrap();
        let output = folder.0.join(format!("{name}-out"));
        let report = extract_archive_with(
            &snapshot,
            &ExtractionSelection::All,
            &output,
            &options,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(report.error, None, "{name}");
        let at = |path: &str| output.join(format!("{prefix}{path}"));
        assert_eq!(
            fs::read(at("usr/bin/arcforge-fixture")).unwrap(),
            b"#!/bin/sh\necho fixture\n",
            "{name}"
        );
        let share = "usr/share/arcforge-fixture";
        assert_eq!(
            fs::read(at(&format!("{share}/README-hard.txt"))).unwrap(),
            fs::read(at(&format!("{share}/README.txt"))).unwrap(),
            "{name}"
        );
        assert_eq!(
            fs::read_to_string(at(&format!("{share}/Привет.txt"))).unwrap(),
            "Привет из пакета.\n",
            "{name}"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(
                fs::read_link(at("usr/bin/arcforge-fixture-link")).unwrap(),
                std::path::Path::new("arcforge-fixture"),
                "{name}"
            );
            let mode = |path: &str| fs::metadata(at(path)).unwrap().permissions().mode() & 0o7777;
            assert_eq!(mode("usr/bin/arcforge-fixture"), 0o755, "{name}");
            assert_eq!(mode(&format!("{share}/data.bin")), 0o600, "{name}");
        }
        let devices: Vec<_> = report
            .skipped
            .iter()
            .filter(|skipped| skipped.reason == SkipReason::SpecialFile)
            .map(|skipped| skipped.path.as_str())
            .collect();
        // The package scripts make this file.
        assert!(!std::path::Path::new("/tmp/arcforge-fixture-script-ran").exists());
        if snapshot.capabilities().format.id == "cpio" {
            assert_eq!(devices, ["etc/fixture-null", "etc/fixture-pipe"], "{name}");
            assert!(!at("etc/fixture-null").exists(), "{name}");
        } else {
            assert!(devices.is_empty(), "{name}");
        }
    }
}
