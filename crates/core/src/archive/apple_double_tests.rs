use super::*;

/// `Notes/._a.txt` as macOS tar 3.5.3 (libarchive 3.7.4) wrote it on
/// macOS 27: Finder info `TEXTttxt` and two extended attributes.
const MACOS_MEMBER: &str = "00051607000200004d6163204f5320582020202020202020000200000009000000320000009b00000002000000cd00000000544558547474787400000000000000000000000000000000000000000000000000004154545200000000000000cd000000b40000001900000000000000000000000000000002000000b40000000b000015636f6d2e6170706c652e70726f76656e616e636500000000bf0000000e000011636f6d2e6578616d706c652e6e6f746500010200ccca343f349bb0387461676765642062792074657374";

fn unhex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn finder(text: &[u8]) -> [u8; 32] {
    let mut info = [0; 32];
    info[..text.len()].copy_from_slice(text);
    info
}

#[test]
fn a_member_from_macos_tar_holds_finder_info_and_attributes() {
    let data = unhex(MACOS_MEMBER);
    let metadata = parse(&data).unwrap();
    assert_eq!(metadata.finder_info, Some(&finder(b"TEXTttxt")[..]));
    assert_eq!(metadata.resource_fork, None);
    assert_eq!(
        metadata.attributes,
        vec![
            Attribute {
                name: "com.apple.provenance",
                value: &[
                    0x01, 0x02, 0x00, 0xcc, 0xca, 0x34, 0x3f, 0x34, 0x9b, 0xb0, 0x38
                ],
            },
            Attribute {
                name: "com.example.note",
                value: b"tagged by test",
            },
        ]
    );
    assert!(metadata.other_records.is_empty());
    // The portable cleanup recognizes the same member as metadata only.
    assert_eq!(metadata_only_records(&data), Some(vec![2, 9]));
}

#[test]
fn the_built_layout_reads_back_with_every_part() {
    let data = build(
        finder(b"TEXTttxt"),
        &[("com.example.a", b"one"), ("com.example.longer-name", b"")],
        b"resource bytes",
    );
    let metadata = parse(&data).unwrap();
    assert_eq!(metadata.finder_info, Some(&finder(b"TEXTttxt")[..]));
    assert_eq!(metadata.resource_fork, Some(&b"resource bytes"[..]));
    assert_eq!(metadata.attributes.len(), 2);
    assert_eq!(metadata.attributes[0].value, b"one");
    assert_eq!(metadata.attributes[1].name, "com.example.longer-name");
    assert_eq!(metadata.attributes[1].value, b"");
    // Zero Finder info is nothing to set.
    let plain = build([0; 32], &[], b"");
    assert_eq!(parse(&plain).unwrap(), Metadata::default());
}

/// What ditto -c -k --sequesterRsrc wrote on macOS 27.2.1 for a file with
/// Finder info and a resource fork and no extended attributes: the empty
/// ATTR header is still there.
#[test]
fn the_built_layout_matches_copyfile_without_attributes() {
    let ditto: String = [
        "00051607000200004d6163204f53205820202020202020200002000000090000",
        "0032000000460000000200000078000000045445585474747874000000000000",
        "0000000000000000000000000000000000000000415454520000000000000078",
        "00000078000000000000000000000000000000000000000052535243",
    ]
    .concat();
    let bytes: Vec<u8> = (0..ditto.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&ditto[i..i + 2], 16).unwrap())
        .collect();
    assert_eq!(build(finder(b"TEXTttxt"), &[], b"RSRC"), bytes);
}

#[test]
fn malformed_members_say_what_is_wrong() {
    let good = build(finder(b"TEXT"), &[("com.example.a", b"one")], b"");
    let with = |at: usize, bytes: &[u8]| {
        let mut data = good.clone();
        data[at..at + bytes.len()].copy_from_slice(bytes);
        data
    };
    let cases: Vec<(Vec<u8>, &str)> = vec![
        (Vec::new(), "header is missing"),
        (b"not appledouble at all".to_vec(), "header is missing"),
        (with(4, &[0, 1, 0, 0]), "version 2"),
        (with(24, &[0, 33]), "too many records"),
        (with(24, &[0, 20]), "runs past the end"),
        // The Finder info record's length points past the end.
        (with(34, &[0xff, 0xff, 0xff, 0xff]), "outside the member"),
        // Its offset points into the record table.
        (with(30, &[0, 0, 0, 0]), "overlaps the record table"),
        // Both records claim ID 9.
        (with(38, &[0, 0, 0, 9]), "appears twice"),
        (with(26, &[0, 0, 0, 0]), "invalid ID 0"),
        (with(34, &[0, 0, 0, 16]), "shorter than 32 bytes"),
        // The attribute name loses its terminating NUL.
        (with(50 + 34 + 36 + 11 + 13, b"x"), "not terminated"),
        // Its value's offset points past the end.
        (with(50 + 34 + 36, &[0x7f, 0, 0, 0]), "value lies outside"),
        // Data after the Finder info that is not an attribute header.
        (with(50 + 34, b"XTTR"), "not an attribute header"),
    ];
    for (data, expected) in cases {
        let error = parse(&data).expect_err(expected);
        assert!(error.contains(expected), "{error:?} for {expected:?}");
    }
    let named = build([0; 32], &[(FINDER_INFO_NAME, b"x")], b"");
    assert!(
        parse(&named)
            .unwrap_err()
            .contains("repeats the Finder info")
    );
    let twice = build(
        [0; 32],
        &[("com.example.a", b"1"), ("com.example.a", b"2")],
        b"",
    );
    assert!(parse(&twice).unwrap_err().contains("appears twice"));
    let invalid = build([0; 32], &[("com.example.\u{e9}", b"1")], b"");
    let mut invalid = invalid;
    let at = invalid
        .windows(2)
        .position(|pair| pair == "\u{e9}".as_bytes())
        .unwrap();
    invalid[at] = 0xff;
    assert!(parse(&invalid).unwrap_err().contains("not UTF-8"));
}

/// The cases the portable cleanup keeps because they may hold a user's
/// data are not metadata to extraction either (#494 review): a data fork,
/// a record of unknown kind, records that overlap, bytes after or between
/// the records, and bytes in the Finder info record that no attribute
/// accounts for.
#[test]
fn members_that_hold_more_than_metadata_are_refused() {
    for (data, expected) in more_than_metadata() {
        let error = parse(&data).expect_err(expected);
        assert!(error.contains(expected), "{error:?} for {expected:?}");
    }
    // The cleanup keeps each of them too, except bytes hidden inside the
    // Finder info record, whose content it does not read.
    let kept = more_than_metadata()
        .into_iter()
        .filter(|(data, _)| metadata_only_records(data).is_none())
        .count();
    assert_eq!(kept, more_than_metadata().len() - 1);
}

/// A small deterministic generator, so the cases are the same on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// Untrusted bytes never panic: every truncation, every single-byte change
/// and random changes of a valid member either read or fail with a reason.
#[test]
fn damaged_and_random_members_never_panic() {
    let seeds = [
        unhex(MACOS_MEMBER),
        build(
            finder(b"TEXTttxt"),
            &[("com.example.a", b"one"), ("com.example.b", &[7; 300])],
            &[9; 64],
        ),
    ];
    for seed in &seeds {
        for length in 0..=seed.len() {
            let _ = parse(&seed[..length]);
            let _ = metadata_only_records(&seed[..length]);
        }
        for at in 0..seed.len() {
            for value in [0x00, 0x01, 0x7f, 0x80, 0xff] {
                let mut data = seed.clone();
                data[at] = value;
                if let Ok(metadata) = parse(&data) {
                    // Whatever reads must lie within the member.
                    for attribute in &metadata.attributes {
                        assert!(attribute.value.len() <= data.len());
                        assert!(attribute.name.len() <= 127);
                    }
                }
            }
        }
    }
    let mut rng = Rng(0x5eed_1740);
    for round in 0..20_000 {
        let seed = &seeds[round % seeds.len()];
        let mut data = seed.clone();
        for _ in 0..(rng.next() % 8 + 1) {
            let at = (rng.next() as usize) % data.len();
            data[at] = rng.next() as u8;
        }
        if rng.next().is_multiple_of(4) {
            data.truncate((rng.next() as usize) % (data.len() + 1));
        }
        if rng.next().is_multiple_of(4) {
            let byte = rng.next() as u8;
            data.extend(std::iter::repeat_n(byte, (rng.next() % 64) as usize));
        }
        // What extraction applies, the portable cleanup also counts as
        // metadata only.
        if parse(&data).is_ok() {
            assert!(metadata_only_records(&data).is_some(), "round {round}");
        }
    }
    // Pure noise behind a valid header, with counts and offsets at their
    // extremes.
    for round in 0..5_000 {
        let length = 8 + (rng.next() as usize) % 600;
        let mut data: Vec<u8> = (0..length).map(|_| rng.next() as u8).collect();
        data[..8].copy_from_slice(&HEADER);
        if round % 2 == 0 && data.len() >= 26 {
            data[24..26].copy_from_slice(&[0, (rng.next() % 4) as u8]);
        }
        let _ = parse(&data);
    }
}

#[test]
fn apply_sets_what_it_may_and_names_the_rest() {
    let data = build(
        finder(b"TEXTttxt"),
        &[
            ("com.example.note", b"kept"),
            ("com.apple.quarantine", b"0083;"),
            ("com.apple.acl.text", b"!#acl"),
            ("com.apple.provenance", b"\x01"),
            ("com.example.refused", b"x"),
        ],
        b"fork",
    );
    let metadata = parse(&data).unwrap();
    let mut set = Vec::new();
    let (applied, not_applied) = apply(&metadata, false, |name, value| {
        if name == "com.example.refused" {
            return Err(std::io::Error::other("no space"));
        }
        set.push((name.to_owned(), value.to_vec()));
        Ok(())
    });
    assert_eq!(
        applied,
        ["com.example.note", FINDER_INFO_NAME, RESOURCE_FORK_NAME]
    );
    assert_eq!(set[1].1, finder(b"TEXTttxt"));
    assert_eq!(set[2].1, b"fork");
    let reasons: Vec<_> = not_applied
        .iter()
        .map(|item| (item.name.as_str(), item.reason.as_str()))
        .collect();
    assert_eq!(
        reasons,
        [
            ("com.example.refused", "could not be set: no space"),
            (
                "com.apple.quarantine",
                "the download mark comes only from the archive file"
            ),
            ("com.apple.acl.text", "ACLs are never applied"),
            ("com.apple.provenance", "the system manages it"),
        ]
    );
    // A folder takes the Finder info but has no resource fork.
    let (applied, not_applied) = apply(&metadata, true, |_, _| Ok(()));
    assert!(!applied.iter().any(|name| name == RESOURCE_FORK_NAME));
    assert!(
        not_applied
            .iter()
            .any(|item| item.name == RESOURCE_FORK_NAME && item.reason.contains("folder"))
    );
}
