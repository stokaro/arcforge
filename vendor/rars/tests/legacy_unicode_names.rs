//! RAR 2.9-4.x names outside ASCII are written with a Unicode name field, as
//! RAR 3 and later write them, so readers that take legacy names in their own
//! code page, as readers on Windows do, agree with readers elsewhere. RAR
//! 1.3-2.0 have no such field; the builder lists the names it cannot store
//! portably.

#![cfg(feature = "write")]
#![cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]

use rars::rar15_40::{write_stored_archive, StoredEntry, WriterOptions};
use rars::{
    Archive, ArchiveMember, ArchiveMemberDetail, ArchiveReadOptions, ArchiveReader, ArchiveVersion,
    Builder, RewriteStaging,
};

#[path = "support/scratch.rs"]
mod scratch;

/// Cyrillic, CJK, a character outside the BMP, and ASCII runs between them.
const NAMES: [&str; 4] = [
    "names/Привет, мир.txt",
    "names/日本語の名前.txt",
    "names/😀 smile.txt",
    "Ελληνικά/café.txt",
];

fn unicode_field(member: &ArchiveMember) -> Option<&[u8]> {
    match &member.detail {
        ArchiveMemberDetail::Rar15To40 { unicode_name, .. } => unicode_name.as_deref(),
        _ => None,
    }
}

fn member<'a>(members: &'a [ArchiveMember], name: &str) -> &'a ArchiveMember {
    members
        .iter()
        .find(|member| member.meta.name == name.as_bytes())
        .unwrap_or_else(|| panic!("no member {name}"))
}

#[test]
fn rar29_names_outside_ascii_get_a_unicode_name_field() {
    for format in [
        ArchiveVersion::Rar29,
        ArchiveVersion::Rar30,
        ArchiveVersion::Rar40,
    ] {
        let mut builder = Builder::new(format).store(true);
        builder
            .add_directory("Ελληνικά".as_bytes().to_vec(), None, None)
            .unwrap();
        for name in NAMES.iter().chain(&["plain.txt"]) {
            builder
                .add_bytes(
                    name.as_bytes().to_vec(),
                    name.as_bytes().to_vec(),
                    None,
                    None,
                )
                .unwrap();
        }
        assert_eq!(builder.non_ascii_legacy_names().count(), 0);
        let archive = ArchiveReader::read_owned(builder.to_bytes().unwrap()).unwrap();
        let members: Vec<_> = archive.members().collect();
        for name in NAMES.iter().chain(&["Ελληνικά"]) {
            let member = member(&members, name);
            assert!(member.name_is_unicode(), "{format:?} {name}");
            let field = unicode_field(member).unwrap();
            // The legacy name is the UTF-8 name, as RAR for Unix writes it.
            assert!(field.starts_with(&[name.as_bytes(), b"\0"].concat()));
        }
        let plain = member(&members, "plain.txt");
        assert!(unicode_field(plain).is_none());
        assert!(!plain.name_is_unicode());

        let mut extracted = Vec::new();
        archive
            .extract_to(None, |meta| {
                if !meta.name.is_ascii() {
                    assert!(meta.name_is_unicode, "{format:?}");
                }
                extracted.push(String::from_utf8(meta.name.clone()).unwrap());
                Ok(Box::new(std::io::sink()))
            })
            .unwrap();
        for name in NAMES {
            assert!(extracted.iter().any(|found| found == name), "{name}");
        }
    }
}

#[test]
fn rar29_unicode_name_fields_match_what_rar_3_93_wrote() {
    // RAR 3.93 for Unix under a UTF-8 locale; see the fixtures' README.
    for (fixture, name) in [
        (
            &include_bytes!("fixtures/rar15_40/encrypted/rar4_unicode_name_encrypted.rar")[..],
            "新建文本文档.txt",
        ),
        (
            include_bytes!("fixtures/rar15_40/encrypted/rar4_encrypted_files_and_dirs.rar"),
            "тест.txt",
        ),
    ] {
        let reference = ArchiveReader::read_owned(fixture.to_vec()).unwrap();
        let reference: Vec<_> = reference.members().collect();
        let mut builder = Builder::new(ArchiveVersion::Rar29).store(true);
        builder
            .add_bytes(
                name.as_bytes().to_vec(),
                b"data".to_vec(),
                None,
                Some(0o644),
            )
            .unwrap();
        let written = ArchiveReader::read_owned(builder.to_bytes().unwrap()).unwrap();
        let written: Vec<_> = written.members().collect();
        assert_eq!(
            unicode_field(member(&written, name)),
            unicode_field(member(&reference, name)),
            "{name}"
        );
    }
}

#[test]
fn rar29_volume_sets_carry_unicode_names_in_every_part() {
    let mut builder = Builder::new(ArchiveVersion::Rar29)
        .store(true)
        .volume_size(Some(1024));
    for (index, name) in NAMES.iter().enumerate() {
        builder
            .add_bytes(
                name.as_bytes().to_vec(),
                vec![index as u8; 3000],
                None,
                None,
            )
            .unwrap();
    }
    let archives: Vec<_> = builder
        .build_volumes(None)
        .unwrap()
        .into_iter()
        .map(|bytes| ArchiveReader::read_owned(bytes).unwrap())
        .collect();
    assert!(archives.len() > NAMES.len());
    for archive in &archives {
        for member in archive.members() {
            assert!(member.name_is_unicode(), "{:?}", member.meta.name);
        }
    }
    let mut extracted = Vec::new();
    rars::extract_volumes_to(&archives, None, |meta| {
        assert!(meta.name_is_unicode);
        extracted.push(String::from_utf8(meta.name.clone()).unwrap());
        Ok(Box::new(std::io::sink()))
    })
    .unwrap();
    assert_eq!(extracted, NAMES);
}

#[test]
fn renaming_to_a_name_outside_ascii_adds_a_unicode_name() {
    let mut builder = Builder::new(ArchiveVersion::Rar29).store(true);
    builder
        .add_bytes(b"plain.txt".to_vec(), b"data".to_vec(), None, None)
        .unwrap();
    builder
        .rename(b"plain.txt", NAMES[2].as_bytes().to_vec())
        .unwrap();
    let archive = ArchiveReader::read_owned(builder.to_bytes().unwrap()).unwrap();
    let member = archive.members().next().unwrap();
    assert_eq!(member.meta.name, NAMES[2].as_bytes());
    assert!(member.name_is_unicode());
}

#[test]
fn formats_without_a_unicode_name_field_list_the_names_they_cannot_store_portably() {
    let name = NAMES[0].as_bytes();
    for format in [
        ArchiveVersion::Rar14,
        ArchiveVersion::Rar15,
        ArchiveVersion::Rar20,
    ] {
        let mut builder = Builder::new(format).store(true);
        for name in [name, b"plain.txt"] {
            builder
                .add_bytes(name.to_vec(), b"data".to_vec(), None, None)
                .unwrap();
        }
        assert_eq!(
            builder.non_ascii_legacy_names().collect::<Vec<_>>(),
            [name],
            "{format:?}"
        );
        // The bytes are still written as given, which readers that take
        // names as UTF-8 show correctly.
        let archive = ArchiveReader::read_owned(builder.to_bytes().unwrap()).unwrap();
        let members: Vec<_> = archive.members().collect();
        let member = member(&members, NAMES[0]);
        assert!(!member.name_is_unicode(), "{format:?}");
        assert!(unicode_field(member).is_none());
    }
    // In RAR 2.9 only names that are not UTF-8 are listed.
    let mut builder = Builder::new(ArchiveVersion::Rar29).store(true);
    for name in [name, b"caf\x82.txt"] {
        builder
            .add_bytes(name.to_vec(), b"data".to_vec(), None, None)
            .unwrap();
    }
    assert_eq!(
        builder.non_ascii_legacy_names().collect::<Vec<_>>(),
        [b"caf\x82.txt"]
    );
    let mut builder = Builder::new(ArchiveVersion::Rar50).store(true);
    builder
        .add_bytes(name.to_vec(), b"data".to_vec(), None, None)
        .unwrap();
    assert_eq!(builder.non_ascii_legacy_names().count(), 0);
}

/// Deletes `drop.txt`, renames `rename.txt` to a name outside ASCII, and
/// returns the members of the archive written.
fn edit(source: &Archive, root: &std::path::Path) -> Vec<ArchiveMember> {
    let options = ArchiveReadOptions::new;
    assert!(source.rewrite_preservation_issues().is_empty());
    let (mut builder, payloads) = source.rewrite_builder(&[], options(), true).unwrap();
    builder.remove(b"drop.txt").unwrap();
    builder
        .rename(b"rename.txt", NAMES[1].as_bytes().to_vec())
        .unwrap();
    let payloads: Vec<_> = payloads
        .into_iter()
        .filter(|payload| builder.member_ids().any(|id| id == payload.id))
        .collect();
    let staging = RewriteStaging {
        directory: root.to_path_buf(),
        max_staged_bytes: rars::rewrite_payload_bytes(&payloads).unwrap(),
    };
    let bytes = source
        .with_rewrite_payloads(
            &[],
            &payloads,
            options(),
            &staging,
            None,
            &mut builder,
            |builder| builder.to_bytes(),
        )
        .unwrap();
    ArchiveReader::read_owned(bytes)
        .unwrap()
        .members()
        .collect()
}

#[test]
fn an_edit_keeps_the_names_of_the_members_it_copies() {
    let root = scratch::case("legacy-unicode-names-edit");
    // UTF-8 bytes without a Unicode name, as rars wrote them before; they
    // could as well be a code page that happens to be valid UTF-8.
    let old = "старое.txt".as_bytes();
    let stored = |name: &'static [u8]| StoredEntry {
        name,
        data: b"data",
        file_time: 0,
        file_attr: 0x20,
        host_os: 0,
        password: None,
        file_comment: None,
    };
    let source = write_stored_archive(
        &[stored(old), stored(b"drop.txt"), stored(b"rename.txt")],
        WriterOptions::new(ArchiveVersion::Rar29, rars::FeatureSet::store_only()),
    )
    .unwrap();
    let edited = edit(&ArchiveReader::read_owned(source).unwrap(), &root);
    let copied = member(&edited, "старое.txt");
    assert!(unicode_field(copied).is_none());
    assert!(!copied.name_is_unicode());
    assert!(member(&edited, NAMES[1]).name_is_unicode());

    // A member with a Unicode name keeps its field byte for byte.
    let mut builder = Builder::new(ArchiveVersion::Rar29).store(true);
    for name in [NAMES[0].as_bytes(), b"drop.txt", b"rename.txt"] {
        builder
            .add_bytes(name.to_vec(), b"data".to_vec(), None, None)
            .unwrap();
    }
    let source = ArchiveReader::read_owned(builder.to_bytes().unwrap()).unwrap();
    let before: Vec<_> = source.members().collect();
    let edited = edit(&source, &root);
    assert_eq!(
        unicode_field(member(&edited, NAMES[0])),
        unicode_field(member(&before, NAMES[0]))
    );
}
