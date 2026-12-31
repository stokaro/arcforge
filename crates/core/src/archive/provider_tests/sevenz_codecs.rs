//! 7z codecs, filters and encryption, against archives 7-Zip 26.04 wrote
//! (#78). The SHA-256 of every source file is the one recorded when the
//! fixture was made; `docs/sevenz.md` has the commands.

use sha2::{Digest, Sha256};

use super::*;
use crate::archive::sevenz::SevenZipWriteOptions;

/// The password of the encrypted fixtures, given to 7-Zip at its prompt.
pub(super) const FIXTURE_PASSWORD: &str = "ArcForge-78-пароль";

pub(super) fn password(text: &str) -> ArchivePassword {
    ArchivePassword::new(text.to_owned()).unwrap()
}

pub(super) fn sevenz_fixture(source: &str) -> TempArchive {
    let hex: String = source.split_whitespace().collect();
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect();
    TempArchive::new(&bytes)
}

pub(super) fn sha256(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

/// Every file of `snapshot` with data, by name: its SHA-256, after a read
/// that checked its CRC.
pub(super) fn contents(snapshot: &ArchiveSnapshot) -> Vec<(String, String)> {
    let cancel = CancellationToken::new();
    let mut stream = begin_stream(snapshot, &StreamLimits::user_started(), &cancel).unwrap();
    let mut found = Vec::new();
    for entry in &snapshot.entries {
        if entry.is_directory {
            continue;
        }
        let mut data = Vec::new();
        let output = stream.copy_entry(entry.id, &mut data, &mut |_| {}).unwrap();
        assert!(
            output.crc32_verified || entry.size == 0,
            "{}",
            entry.name.display
        );
        found.push((entry.name.display.clone(), sha256(&data)));
    }
    stream.finish().unwrap();
    found
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(name, digest)| ((*name).to_owned(), (*digest).to_owned()))
        .collect()
}

const TREE_GUIDE: &str = "318477710948919817deead903b09eae1a7c20bcb99f2b8d9cd920dbb67c02e7";
const TREE_README: &str = "79a0c76ba078e5e48f36975acc512a07f4eca9160b0291829e06f4cf9237bc0e";
const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
const TEXT_01: &str = "133ea43d606aea962bd6d6728f944c0a3116d4c74ab12ffc06f6f36c913238a6";
const TEXT_02: &str = "47ef817633a9029e6eacfd99a7ea289f1e0179ee533ef4b699a03107239b06c7";

#[test]
fn every_filter_and_method_7zip_writes_and_arcforge_reads_extracts_to_its_source() {
    let cases: [(&str, &str, [&str; 2]); 12] = [
        (
            "BCJ ARM",
            include_str!("../../../../../tests/fixtures/7zip-26.04-bcj-arm.hex"),
            [
                "91f9098b793eb1dcc3d3931fbd698372a9b14d920a1187875d4aaddd8ec4a529",
                "f60bd9757525f28caf038ec026f249a39420edaf75776a92bd034fe119b8df24",
            ],
        ),
        (
            "BCJ ARM Thumb",
            include_str!("../../../../../tests/fixtures/7zip-26.04-bcj-armt.hex"),
            [
                "7fd5a1988a01c6c68b3788a7ceb7cb43557677091b62b708949a3b7036b43b71",
                "5097311b5a577304e545426e963c32204bbddf7fd5f8a1f8c060106215cf288a",
            ],
        ),
        (
            "BCJ PowerPC",
            include_str!("../../../../../tests/fixtures/7zip-26.04-bcj-ppc.hex"),
            [
                "41c29bd7ebfae22f32364f30813f1aad5be09a087cd9b3765bd46136634f969c",
                "6480b54e2f3fb098a56c066ec54143a6532d8c48e255782566e4ad688faaba18",
            ],
        ),
        (
            "BCJ SPARC",
            include_str!("../../../../../tests/fixtures/7zip-26.04-bcj-sparc.hex"),
            [
                "5a1be938a360821f8217f3c8072ce42aa18bbaeb4aa3788d4963b820f8cdbda8",
                "55e6067e397fd60d44160af773dd6cd47dc7e9f3d6822ef6dd6502eb021e3765",
            ],
        ),
        (
            "BCJ IA-64",
            include_str!("../../../../../tests/fixtures/7zip-26.04-bcj-ia64.hex"),
            [
                "5739bd071ccebeaabe06d7a226abbdda6944eab01bdf7a7371ab2c613a036a7a",
                "0bc61d559475b6da83673a7a2c46cb10a07364d8f57ab13702b47a079ac40247",
            ],
        ),
        (
            "BCJ RISC-V",
            include_str!("../../../../../tests/fixtures/7zip-26.04-bcj-riscv.hex"),
            [
                "5169da6cc4f822482a8b27c3a4581cb56041d548c3da1c96ecdbd43379830c27",
                "7719001b92359fabf0710f6f7782f231620d9ec1bf771a2dd77161fc12439b4d",
            ],
        ),
        (
            "BZip2",
            include_str!("../../../../../tests/fixtures/7zip-26.04-bzip2.hex"),
            [TEXT_01, TEXT_02],
        ),
        (
            "Deflate",
            include_str!("../../../../../tests/fixtures/7zip-26.04-deflate.hex"),
            [TEXT_01, TEXT_02],
        ),
        (
            "LZMA, solid",
            include_str!("../../../../../tests/fixtures/7zip-26.04-lzma-solid.hex"),
            [TEXT_01, TEXT_02],
        ),
        (
            "PPMd",
            include_str!("../../../../../tests/fixtures/7zip-26.04-ppmd.hex"),
            [TEXT_01, TEXT_02],
        ),
        (
            "Deflate64",
            include_str!("../../../../../tests/fixtures/7zip-26.04-deflate64.hex"),
            [TEXT_01, TEXT_02],
        ),
        (
            "BCJ2",
            include_str!("../../../../../tests/fixtures/7zip-26.06-bcj2.hex"),
            [
                "f45f7ee68974eabee280533bf14f95cb3455284aadd351319e4ee6667db0dbf7",
                "abac8e9c62f25ec7f6782f11047ef0716e52452f99d0b8aa294da949de939ffe",
            ],
        ),
    ];
    for (case, fixture, [first, second]) in cases {
        let archive = sevenz_fixture(fixture);
        let snapshot = archive.open();
        assert_eq!(
            contents(&snapshot),
            pairs(&[("01.dat", first), ("02.dat", second)]),
            "{case}"
        );
        // A preview decodes the same data.
        let preview = preview_entry_payload(
            &snapshot,
            1,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        assert!(preview.crc32_verified, "{case}");
        assert_eq!(sha256(&preview.bytes), second, "{case}");
    }
}

#[test]
fn encrypted_content_lists_without_a_password_and_reads_with_the_right_one() {
    let archive = sevenz_fixture(include_str!(
        "../../../../../tests/fixtures/7zip-26.04-aes-content.hex"
    ));
    let snapshot = archive.open();
    let names: Vec<_> = snapshot
        .entries
        .iter()
        .map(|entry| (entry.name.display.as_str(), entry.encrypted))
        .collect();
    assert_eq!(
        names,
        [
            ("Docs/", false),
            ("Empty/", false),
            ("Blank.txt", false),
            ("Docs/Guide.txt", true),
            ("README.txt", true),
        ]
    );
    assert_eq!(snapshot.password_status(), PasswordStatus::Missing);
    assert!(matches!(
        snapshot.check_entry(EntryAccess::Extract, 3),
        Err(ArchiveError::PasswordRequired { entry_id: Some(3) })
    ));
    // An entry without data needs no password.
    snapshot.check_entry(EntryAccess::Extract, 2).unwrap();

    let cancel = CancellationToken::new();
    snapshot
        .unlock(&password("not the password"), Some(3), &cancel)
        .unwrap();
    assert_eq!(snapshot.password_status(), PasswordStatus::Unchecked);
    let mut stream = begin_stream(&snapshot, &StreamLimits::user_started(), &cancel).unwrap();
    let error = stream
        .copy_entry(3, &mut Vec::new(), &mut |_| {})
        .unwrap_err();
    assert!(
        matches!(
            error,
            ArchiveError::WrongPassword {
                entry_id: Some(3),
                evidence: PasswordEvidence::Checksum
            }
        ),
        "{error:?}"
    );
    drop(stream);
    snapshot.forget_password();
    assert_eq!(snapshot.password_status(), PasswordStatus::Missing);

    snapshot
        .unlock(&password(FIXTURE_PASSWORD), Some(3), &cancel)
        .unwrap();
    assert_eq!(
        contents(&snapshot),
        pairs(&[
            ("Blank.txt", EMPTY),
            ("Docs/Guide.txt", TREE_GUIDE),
            ("README.txt", TREE_README),
        ])
    );
    assert_eq!(snapshot.password_status(), PasswordStatus::Checked);
    // The source is never written.
    assert_eq!(
        sha256(&fs::read(&archive.path).unwrap()),
        sha256(&fixture_bytes_of(include_str!(
            "../../../../../tests/fixtures/7zip-26.04-aes-content.hex"
        )))
    );
}

fn fixture_bytes_of(source: &str) -> Vec<u8> {
    let hex: String = source.split_whitespace().collect();
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

#[test]
fn an_encrypted_header_needs_the_password_to_list_and_a_wrong_one_is_named() {
    let archive = sevenz_fixture(include_str!(
        "../../../../../tests/fixtures/7zip-26.04-aes-headers.hex"
    ));
    let cancel = CancellationToken::new();
    let open = |secret: Option<&ArchivePassword>| {
        open_archive_with_password(
            &archive.path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &cancel,
            secret,
        )
    };
    assert!(matches!(
        open(None),
        Err(ArchiveError::PasswordRequired { entry_id: None })
    ));
    assert!(matches!(
        open(Some(&password("not the password"))),
        Err(ArchiveError::WrongPassword {
            entry_id: None,
            evidence: PasswordEvidence::Checksum
        })
    ));
    let snapshot = open(Some(&password(FIXTURE_PASSWORD))).unwrap();
    assert_eq!(snapshot.password_status(), PasswordStatus::Checked);
    assert_eq!(
        contents(&snapshot),
        pairs(&[
            ("Blank.txt", EMPTY),
            ("Docs/Guide.txt", TREE_GUIDE),
            ("README.txt", TREE_README),
        ])
    );
    let properties = entry_properties(&snapshot, &snapshot.entries[3]);
    assert!(
        properties
            .format_details
            .iter()
            .any(|detail| detail.value.contains("AES-256")),
        "{properties:?}"
    );
}

#[test]
fn an_encrypted_bcj_block_decrypts_then_filters() {
    let archive = sevenz_fixture(include_str!(
        "../../../../../tests/fixtures/7zip-26.04-aes-bcj.hex"
    ));
    let snapshot = archive.open();
    let cancel = CancellationToken::new();
    snapshot
        .unlock(&password(FIXTURE_PASSWORD), None, &cancel)
        .unwrap();
    assert_eq!(
        contents(&snapshot),
        pairs(&[
            (
                "01.dat",
                "3e94687dd8614680d08013ad35630d8f37cc493c805a99d1904cb1f53cf4c916"
            ),
            (
                "02.dat",
                "b49a33938bdc81f12169f8e19200601b45f5e748f71c880bcc4e66fa05d47178"
            ),
        ])
    );
}

/// Create the same inputs as 7z in each mode and read them back: solid or
/// not, encrypted or not, with the names encrypted or not.
#[test]
fn created_7z_archives_round_trip_in_every_mode() {
    let place = TempArchive::new(b"");
    let input = place.directory.join("input");
    fs::create_dir_all(input.join("docs/empty")).unwrap();
    fs::write(input.join("docs/guide.txt"), b"guide text\n".repeat(300)).unwrap();
    fs::write(input.join("docs/blank.txt"), b"").unwrap();
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let noise: Vec<u8> = (0..70_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u8
        })
        .collect();
    fs::write(input.join("noise.bin"), &noise).unwrap();
    let cancel = CancellationToken::new();
    let inputs = plan_new_archive_inputs(
        std::slice::from_ref(&input),
        &InputLimits::default(),
        &cancel,
    )
    .unwrap();
    let expected = pairs(&[
        ("input/docs/blank.txt", EMPTY),
        (
            "input/docs/guide.txt",
            &sha256(&b"guide text\n".repeat(300)),
        ),
        ("input/noise.bin", &sha256(&noise)),
    ]);
    for (index, (solid, encrypt_names, encrypted)) in [
        (false, false, false),
        (true, false, false),
        (false, false, true),
        (true, false, true),
        (true, true, true),
    ]
    .into_iter()
    .enumerate()
    {
        let case = format!("solid {solid}, encrypted {encrypted}, names {encrypt_names}");
        let destination = place.directory.join(format!("new-{index}.7z"));
        let encryption = encrypted.then(|| NewArchiveEncryption {
            password: password(FIXTURE_PASSWORD),
            encrypt_names,
        });
        let created = create_archive_encrypted(
            &inputs,
            &destination,
            &CreateOptions {
                format: CreateFormat::SevenZip(SevenZipWriteOptions {
                    solid,
                    ..SevenZipWriteOptions::level(3)
                }),
                ..CreateOptions::default()
            },
            encryption.as_ref(),
            &StreamLimits::user_started(),
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        let mut found = contents(&created.snapshot);
        found.sort();
        assert_eq!(found, expected, "{case}");

        let reopened = open_archive_with_password(
            &destination,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &cancel,
            None,
        );
        if encrypt_names {
            assert!(
                matches!(
                    reopened,
                    Err(ArchiveError::PasswordRequired { entry_id: None })
                ),
                "{case}"
            );
            continue;
        }
        let reopened = reopened.unwrap();
        let encrypted_files = reopened
            .entries
            .iter()
            .filter(|entry| entry.encrypted)
            .count();
        assert_eq!(encrypted_files, if encrypted { 2 } else { 0 }, "{case}");
        if encrypted {
            reopened
                .unlock(&password(FIXTURE_PASSWORD), None, &cancel)
                .unwrap();
        }
        let mut found = contents(&reopened);
        found.sort();
        assert_eq!(found, expected, "{case}");
    }
}

/// 7z has no value to check a password with. Before an extraction makes its
/// outputs, a short read tells a wrong one, and leaves in doubt only stored
/// data that is longer than the read.
#[test]
fn a_wrong_7z_password_is_found_before_an_extraction_writes() {
    let place = TempArchive::new(b"");
    let input = place.directory.join("input");
    fs::create_dir(&input).unwrap();
    fs::write(input.join("a-small.txt"), b"alpha\n").unwrap();
    fs::write(input.join("b-large.bin"), vec![7_u8; 3 * 1024 * 1024]).unwrap();
    let cancel = CancellationToken::new();
    let inputs = plan_new_archive_inputs(
        std::slice::from_ref(&input),
        &InputLimits::default(),
        &cancel,
    )
    .unwrap();
    let write = |name: &str, level: u8, encrypted: bool| {
        let destination = place.directory.join(name);
        let encryption = NewArchiveEncryption {
            password: password(FIXTURE_PASSWORD),
            encrypt_names: false,
        };
        create_archive_encrypted(
            &inputs,
            &destination,
            &CreateOptions {
                format: CreateFormat::SevenZip(SevenZipWriteOptions::level(level)),
                ..CreateOptions::default()
            },
            encrypted.then_some(&encryption),
            &StreamLimits::user_started(),
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        destination
    };
    let open = |path: &Path, held: Option<&str>| {
        let snapshot = open_archive(
            path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &cancel,
        )
        .unwrap();
        if let Some(held) = held {
            snapshot.unlock(&password(held), None, &cancel).unwrap();
            assert_eq!(snapshot.password_status(), PasswordStatus::Unchecked);
        }
        snapshot
    };
    let id = |snapshot: &ArchiveSnapshot, leaf: &str| {
        let entry = snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display.ends_with(leaf));
        entry.unwrap().id
    };
    let check = |snapshot: &ArchiveSnapshot, entries: &[EntryId]| {
        snapshot.check_held_password(entries, &StreamLimits::user_started(), &cancel)
    };
    let all = |snapshot: &ArchiveSnapshot| -> Vec<EntryId> {
        snapshot.entries.iter().map(|entry| entry.id).collect()
    };
    let packed = write("packed.7z", 3, true);
    let stored = write("stored.7z", 0, true);

    for path in [&packed, &stored] {
        let right = open(path, Some(FIXTURE_PASSWORD));
        check(&right, &all(&right)).unwrap();
        assert_eq!(right.password_status(), PasswordStatus::Checked);

        let wrong = open(path, Some("earlier"));
        let small = id(&wrong, "a-small.txt");
        assert!(
            matches!(
                check(&wrong, &all(&wrong)),
                Err(ArchiveError::WrongPassword { entry_id: Some(found), .. }) if found == small
            ),
            "{path:?}"
        );
        // The caller decides what happens to the password.
        assert_eq!(wrong.password_status(), PasswordStatus::Unchecked);
        let canceled = CancellationToken::new();
        canceled.cancel();
        assert_eq!(
            wrong.check_held_password(&all(&wrong), &StreamLimits::user_started(), &canceled),
            Err(ArchiveError::Cancelled)
        );
    }

    // Each file is a block of its own, and only the selected one is read.
    let wrong = open(&packed, Some("earlier"));
    let large = id(&wrong, "b-large.bin");
    assert!(matches!(
        check(&wrong, &[large]),
        Err(ArchiveError::WrongPassword { entry_id: Some(found), .. }) if found == large
    ));
    // Stored data tells it at its end, which is beyond the short read.
    let wrong = open(&stored, Some("earlier"));
    check(&wrong, &[id(&wrong, "b-large.bin")]).unwrap();
    assert_eq!(wrong.password_status(), PasswordStatus::Unchecked);

    // Without a password, or without encryption, there is nothing to check.
    let locked = open(&packed, None);
    check(&locked, &all(&locked)).unwrap();
    let plain = open(&write("plain.7z", 3, false), None);
    check(&plain, &all(&plain)).unwrap();

    // The extraction checks it only when asked to, and makes no folder then.
    let out = place.directory.join("out");
    let extract = |snapshot: &ArchiveSnapshot, options: &ExtractionOptions| {
        extract_archive_with(
            snapshot,
            &ExtractionSelection::All,
            &out,
            options,
            &ExtractionLimits::default(),
            &cancel,
            &mut |_| {},
        )
    };
    let checked = ExtractionOptions {
        check_password: true,
        ..ExtractionOptions::default()
    };
    assert!(matches!(
        extract(&open(&packed, Some("earlier")), &checked),
        Err(ArchiveError::WrongPassword { .. })
    ));
    assert!(!out.exists());
    assert!(matches!(
        preview_extraction(
            &open(&packed, Some("earlier")),
            &ExtractionSelection::All,
            &out,
            &checked,
            &ExtractionLimits::default(),
            &cancel,
        ),
        Err(ArchiveError::WrongPassword { .. })
    ));
    let report = extract(
        &open(&packed, Some("earlier")),
        &ExtractionOptions::default(),
    );
    assert_eq!(report.unwrap().status, ExtractionStatus::Failed);
    fs::remove_dir_all(&out).unwrap();
    let report = extract(&open(&packed, Some(FIXTURE_PASSWORD)), &checked);
    assert_eq!(report.unwrap().status, ExtractionStatus::Completed);

    // A file that exists and is skipped is never read, so its damage does
    // not make a right password look wrong.
    let mut bytes = fs::read(&packed).unwrap();
    bytes[32] ^= 0xff;
    let damaged = place.directory.join("damaged.7z");
    fs::write(&damaged, &bytes).unwrap();
    fs::remove_file(out.join("input/b-large.bin")).unwrap();
    let skipping = ExtractionOptions {
        placement: Placement::ExistingDirectory,
        files: ConflictChoice::Skip,
        ..checked.clone()
    };
    let snapshot = open(&damaged, Some(FIXTURE_PASSWORD));
    assert!(matches!(
        check(&snapshot, &all(&snapshot)),
        Err(ArchiveError::WrongPassword { .. })
    ));
    let report = extract(&snapshot, &skipping).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    assert_eq!(report.files_written, 1);
    assert_eq!(
        fs::read(out.join("input/b-large.bin")).unwrap(),
        vec![7_u8; 3 * 1024 * 1024]
    );
}

/// The number at the start of a 7z header's `bytes`, and what follows it.
fn header_number(bytes: &[u8]) -> (u64, &[u8]) {
    let extra = bytes[0].leading_ones() as usize;
    let mut value = [0; 8];
    value[..extra].copy_from_slice(&bytes[1..=extra]);
    if extra < value.len() {
        value[extra] = bytes[0] & (0x7f >> extra);
    }
    (u64::from_le_bytes(value), &bytes[1 + extra..])
}

/// A new 7z keeps the CRC-32 of its packed header with the header's block,
/// in the unpack info, and writes no substreams info for it, as 7-Zip
/// does. KArchive 6, which Dolphin and Ark read 7z with, adds the size of
/// such a substream to the sizes it gives the files, so the first file
/// with data was read with the header's size and every other one with the
/// size and offset of the file before it. The parser checks the header
/// against the CRC only where it now is.
#[test]
fn a_created_7z_keeps_its_packed_header_crc_with_its_block() {
    let place = TempArchive::new(b"");
    let input = place.directory.join("input");
    fs::create_dir_all(input.join("sub/empty")).unwrap();
    fs::write(input.join("a.txt"), b"alpha\n".repeat(4)).unwrap();
    fs::write(input.join("b.txt"), b"bravo\n".repeat(6)).unwrap();
    fs::write(input.join("blank.txt"), b"").unwrap();
    fs::write(input.join("sub/c.txt"), b"charlie\n").unwrap();
    let cancel = CancellationToken::new();
    let inputs = plan_new_archive_inputs(
        std::slice::from_ref(&input),
        &InputLimits::default(),
        &cancel,
    )
    .unwrap();
    for solid in [true, false] {
        let destination = place.directory.join(format!("solid-{solid}.7z"));
        create_archive_encrypted(
            &inputs,
            &destination,
            &CreateOptions {
                format: CreateFormat::SevenZip(SevenZipWriteOptions {
                    solid,
                    ..SevenZipWriteOptions::level(5)
                }),
                ..CreateOptions::default()
            },
            None,
            &StreamLimits::user_started(),
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        let mut bytes = fs::read(&destination).unwrap();
        let start = super::sevenz::next_header(&bytes);
        let size = u64::from_le_bytes(bytes[20..28].try_into().unwrap()) as usize;
        let descriptor = &bytes[start..start + size];

        // kEncodedHeader, and the pack info of its one packed stream, with
        // the stream's CRC, which this writer adds and 7-Zip leaves out.
        let rest = descriptor
            .strip_prefix(&[0x17, 0x06])
            .expect("a packed header");
        let (_, rest) = header_number(rest);
        let (streams, rest) = header_number(rest);
        assert_eq!(streams, 1);
        let (_, rest) = header_number(rest.strip_prefix(&[0x09]).unwrap());
        let rest = rest.strip_prefix(&[0x0a, 0x01]).unwrap();
        let rest = rest[4..].strip_prefix(&[0x00]).unwrap();
        // The unpack info: one block of one LZMA coder with five bytes of
        // properties, and its decoded size.
        let rest = rest
            .strip_prefix(&[0x07, 0x0b, 0x01, 0x00, 0x01, 0x23, 0x03, 0x01, 0x01, 0x05])
            .unwrap();
        let (decoded, rest) = header_number(rest[5..].strip_prefix(&[0x0c]).unwrap());
        assert!(decoded > 0);
        // Then the block's CRC, defined, the ends of the unpack info and the
        // streams info, and nothing else: no kSubStreamsInfo (0x08).
        assert_eq!(rest.len(), 2 + 4 + 2, "solid {solid}: {rest:02x?}");
        assert_eq!(rest[..2], [0x0a, 0x01], "solid {solid}");
        assert_eq!(rest[6..], [0x00, 0x00], "solid {solid}");

        // The CRC is checked: the header no longer opens with another.
        let at = start + size - 6;
        bytes[at] ^= 1;
        let damaged = TempArchive::new(&super::sevenz::with_start_header_crcs(bytes));
        let error = open_archive_with_password(
            &damaged.path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &cancel,
            None,
        )
        .unwrap_err();
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "solid {solid}: {error:?}"
        );
    }
}

#[test]
fn compression_controls_retain_raw_chunks_when_a_small_dictionary_slides() {
    let place = TempArchive::new(b"");
    let input = place.directory.join("sample.bin");
    // Incompressible input makes the encoder fall back to copying the
    // pending chunk even after its small match window has moved.
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let noise: Vec<u8> = (0..(2 * 1024 * 1024 + 431))
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u8
        })
        .collect();
    fs::write(&input, &noise).unwrap();
    let cancel = CancellationToken::new();
    let inputs = plan_new_archive_inputs(&[input], &InputLimits::default(), &cancel).unwrap();
    for threads in [1, 2] {
        let options = CreateOptions {
            format: CreateFormat::SevenZip(SevenZipWriteOptions {
                threads: Some(threads),
                dictionary_size: Some(4096),
                ..SevenZipWriteOptions::level(1)
            }),
            ..CreateOptions::default()
        };
        let destination = place.directory.join(format!("small-{threads}.7z"));
        let created = create_archive_encrypted(
            &inputs,
            &destination,
            &options,
            None,
            &StreamLimits::user_started(),
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(
            contents(&created.snapshot),
            pairs(&[("sample.bin", &sha256(&noise))])
        );
    }
}

/// A dictionary under 64 KiB is written only for data that fits in it: the
/// encoder has no room for the raw chunks of anything longer.
#[test]
fn files_of_every_small_size_get_a_dictionary_that_can_store_them() {
    let place = TempArchive::new(b"");
    let input = place.directory.join("noise");
    fs::create_dir(&input).unwrap();
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    for size in [
        1, 4095, 4096, 4097, 8191, 8193, 32768, 40000, 65535, 65536, 65537, 131_073,
    ] {
        let noise: Vec<u8> = (0..size)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 32) as u8
            })
            .collect();
        fs::write(input.join(format!("{size}.bin")), noise).unwrap();
    }
    let cancel = CancellationToken::new();
    let inputs = plan_new_archive_inputs(&[input], &InputLimits::default(), &cancel).unwrap();
    for (solid, dictionary_size) in [(false, None), (false, Some(4096)), (true, Some(4096))] {
        let options = SevenZipWriteOptions {
            solid,
            dictionary_size,
            ..SevenZipWriteOptions::level(1)
        };
        assert_eq!(options.dictionary_bytes(1), 4096);
        assert_eq!(options.dictionary_bytes(1 << 20), 64 * 1024);
        let destination = place
            .directory
            .join(format!("{solid}-{}.7z", dictionary_size.is_some()));
        // Creation reads the new archive back and compares every checksum.
        create_archive_encrypted(
            &inputs,
            &destination,
            &CreateOptions {
                format: CreateFormat::SevenZip(options),
                ..CreateOptions::default()
            },
            None,
            &StreamLimits::user_started(),
            &cancel,
            &mut |_| {},
        )
        .unwrap();
    }
}

#[test]
fn compression_controls_stop_parallel_writing_without_publishing_or_leaving_a_stage() {
    let place = TempArchive::new(b"");
    let input = place.directory.join("sample.bin");
    fs::File::create(&input).unwrap().set_len(3 << 20).unwrap();
    let inputs =
        plan_new_archive_inputs(&[input], &InputLimits::default(), &CancellationToken::new())
            .unwrap();
    let items = || {
        let mut files = fs::read_dir(&place.directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<Vec<_>>();
        files.sort();
        files
    };
    let before = items();
    for solid in [false, true] {
        let options = CreateOptions {
            format: CreateFormat::SevenZip(SevenZipWriteOptions {
                threads: Some(2),
                solid,
                ..SevenZipWriteOptions::level(1)
            }),
            ..CreateOptions::default()
        };
        let cancel = CancellationToken::new();
        let destination = place.directory.join("stopped.7z");
        let result = create_archive_encrypted(
            &inputs,
            &destination,
            &options,
            None,
            &StreamLimits::user_started(),
            &cancel,
            &mut |p| {
                if p.bytes_done >= 2 << 20 {
                    cancel.cancel();
                }
            },
        );
        assert!(matches!(result, Err(ArchiveError::Cancelled)));
        assert_eq!(items(), before);
    }
}
