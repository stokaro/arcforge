use super::*;

#[test]
fn cp850_is_selectable_without_changing_the_cp437_fallback() {
    let encoding = FilenameEncoding::parse("cp850").expect("CP850 is an explicit codec");
    let raw = b"\x9b\x9d\xa9.txt";
    let result = resolve_name(raw, 0, &[], choice(encoding));
    assert_eq!(result.display, "øØ®.txt");
    assert_eq!(result.state, NameState::Resolved);
    assert_eq!(result.provenance, NameProvenance::UserFallback);
    let automatic = resolve_name(raw, 0, &[], FilenameChoice::default());
    assert_eq!(automatic.display, "¢¥⌐.txt");
    assert_eq!(automatic.state, NameState::Provisional);
}

#[test]
fn cp850_matches_the_complete_published_unicode_mapping() {
    let mut seen = [false; 256];
    for line in include_str!("../../../../tests/fixtures/unicode-cp850.txt").lines() {
        if !line.starts_with("0x") {
            continue;
        }
        let mut fields = line.split_whitespace();
        let byte = u8::from_str_radix(&fields.next().unwrap()[2..], 16).unwrap();
        let scalar = u32::from_str_radix(&fields.next().unwrap()[2..], 16).unwrap();
        let expected = char::from_u32(scalar).unwrap().to_string();
        assert!(
            !seen[usize::from(byte)],
            "duplicate fixture byte {byte:02x}"
        );
        seen[usize::from(byte)] = true;
        assert_eq!(decode(&[byte], FilenameEncoding::Cp850), Some(expected));
    }
    assert!(seen.into_iter().all(|present| present));
}

#[test]
fn single_byte_codecs_match_independent_vectors_for_every_byte() {
    let raw: Vec<_> = (0..=u8::MAX).collect();
    let mut tested = Vec::new();
    for line in include_str!("../../../../tests/fixtures/filename-single-byte-vectors.txt").lines()
    {
        if line.starts_with('#') {
            continue;
        }
        let mut fields = line.split_whitespace();
        let label = fields.next().unwrap();
        let encoding = FilenameEncoding::parse(label).unwrap();
        let expected: String = fields
            .map(|value| char::from_u32(u32::from_str_radix(value, 16).unwrap()).unwrap())
            .collect();
        assert_eq!(expected.chars().count(), 256, "{label}");
        assert_eq!(decode(&raw, encoding), Some(expected.clone()), "{label}");
        for (byte, scalar) in raw.iter().zip(expected.chars()) {
            assert_eq!(
                decode(&[*byte], encoding),
                Some(scalar.to_string()),
                "{label} {byte:02x}"
            );
        }
        tested.push(encoding);
    }
    assert_eq!(
        tested,
        [
            FilenameEncoding::Cp437,
            FilenameEncoding::Cp850,
            FilenameEncoding::Cp866,
            FilenameEncoding::Windows1251,
            FilenameEncoding::Windows1252,
            FilenameEncoding::Koi8R,
            FilenameEncoding::Koi8U,
        ]
    );
}

#[test]
fn registry_names_and_aliases_identify_one_exact_mapping() {
    let mut labels = std::collections::BTreeSet::new();
    for encoding in FilenameEncoding::ALL {
        let codec = encoding.codec();
        assert!(!codec.label.is_empty());
        assert!(!codec.mapping.is_empty());
        for label in std::iter::once(codec.canonical_name).chain(codec.aliases.iter().copied()) {
            assert!(labels.insert(label), "ambiguous alias {label}");
            assert_eq!(FilenameEncoding::parse(label), Some(*encoding));
            assert_eq!(
                FilenameEncoding::parse(&label.to_ascii_uppercase()),
                Some(*encoding)
            );
        }
    }
    for unverified in [
        "iso-8859-1",
        "latin1",
        "cp932",
        "windows-932",
        "cp936",
        "windows-936",
        "cp949",
        "windows-949",
        "cp950",
        "windows-950",
        "auto",
        " cp850 ",
    ] {
        assert_eq!(FilenameEncoding::parse(unverified), None, "{unverified}");
    }
}

#[test]
fn web_mapping_differences_and_invalid_sequences_are_explicit() {
    assert_eq!(
        decode(&[0xae, 0xbe], FilenameEncoding::Koi8U),
        Some("ўЎ".into())
    );
    // These historical Windows holes have defined C1 mappings in WHATWG.
    assert_eq!(
        decode(&[0x98], FilenameEncoding::Windows1251),
        Some("\u{98}".into())
    );
    for byte in [0x81, 0x8d, 0x8f, 0x90, 0x9d] {
        assert_eq!(
            decode(&[byte], FilenameEncoding::Windows1252),
            Some(char::from(byte).to_string())
        );
    }
    // WHATWG Windows-1252 is not ISO-8859-1.
    assert_eq!(
        decode(&[0x80], FilenameEncoding::Windows1252),
        Some("€".into())
    );
    // Independent WHATWG index/algorithm examples, including a two-scalar Big5 result.
    assert_eq!(
        decode(&[0x95, 0x5c], FilenameEncoding::ShiftJis),
        Some("表".into())
    );
    assert_eq!(
        decode(&[0x81, 0x60], FilenameEncoding::ShiftJis),
        Some("～".into())
    );
    assert_eq!(
        decode(&[0xc4, 0xe3, 0xba, 0xc3], FilenameEncoding::Gbk),
        Some("你好".into())
    );
    assert_eq!(
        decode(&[0x88, 0x62], FilenameEncoding::Big5),
        Some("Ê\u{304}".into())
    );
    assert_eq!(
        decode(&[0x81, 0x41], FilenameEncoding::EucKr),
        Some("갂".into())
    );
    // Witnesses retained from the separate CP850 proposal (#127). Similar
    // Windows code-page labels must not silently select these web mappings.
    for (encoding, raw, expected) in [
        (FilenameEncoding::ShiftJis, &[0x80][..], "\u{0080}"),
        (
            FilenameEncoding::Gbk,
            &[0x81, 0x30, 0x81, 0x30][..],
            "\u{0080}",
        ),
        (FilenameEncoding::Big5, &[0xf9, 0xfe][..], "\u{ffed}"),
    ] {
        assert_eq!(decode(raw, encoding).as_deref(), Some(expected));
    }
    for (encoding, invalid) in [
        (FilenameEncoding::Utf8, &[0xff][..]),
        (FilenameEncoding::Utf8, &[0xc0, 0xaf][..]),
        (FilenameEncoding::ShiftJis, &[0x82][..]),
        (FilenameEncoding::ShiftJis, &[0xa0][..]),
        (FilenameEncoding::Gbk, &[0x81][..]),
        (FilenameEncoding::Big5, &[0x81][..]),
        (FilenameEncoding::EucKr, &[0x81][..]),
        (FilenameEncoding::ShiftJis, &[0x82, 0x20][..]),
        (FilenameEncoding::Gbk, &[0x81, 0x20][..]),
        (FilenameEncoding::Big5, &[0x81, 0x20][..]),
        (FilenameEncoding::EucKr, &[0x81, 0x20][..]),
        (FilenameEncoding::EucKr, &[0xc9, 0xa1][..]),
    ] {
        assert_eq!(decode(invalid, encoding), None, "{encoding:?}: {invalid:?}");
        assert_eq!(
            resolve_name(invalid, 0, &[], choice(encoding)).state,
            NameState::Invalid
        );
    }
}

fn choice(encoding: FilenameEncoding) -> FilenameChoice {
    FilenameChoice {
        encoding: Some(encoding),
        recovery: false,
    }
}

fn unicode(raw: &[u8], name: &[u8], version: u8, crc: u32) -> Vec<u8> {
    let _ = raw;
    let mut field = vec![0x75, 0x70];
    field.extend(u16::try_from(name.len() + 5).unwrap().to_le_bytes());
    field.push(version);
    field.extend(crc.to_le_bytes());
    field.extend(name);
    field
}

#[test]
fn ambiguous_valid_utf8_is_provisional_until_an_explicit_choice() {
    let raw = b"\xc3\xa9.txt";
    let automatic = resolve_name(raw, 0, &[], FilenameChoice::default());
    assert_eq!(automatic.display, "├⌐.txt");
    assert_eq!(automatic.state, NameState::Provisional);
    assert_eq!(automatic.provenance, NameProvenance::ProvisionalCp437);
    assert_eq!(
        resolve_name(raw, 0, &[], choice(FilenameEncoding::Utf8)).display,
        "é.txt"
    );
    assert_eq!(
        resolve_name(raw, 0, &[], choice(FilenameEncoding::Windows1252)).display,
        "Ã©.txt"
    );
    assert_eq!(raw, b"\xc3\xa9.txt");
}

#[test]
fn declarations_survive_fallback_but_explicit_recovery_uses_original_bytes() {
    let raw = "Привет.txt".as_bytes();
    let normal = resolve_name(raw, 0x800, &[], choice(FilenameEncoding::Cp866));
    assert_eq!(normal.display, "Привет.txt");
    assert_eq!(normal.provenance, NameProvenance::DeclaredUtf8);
    let recovery = resolve_name(
        raw,
        0x800,
        &[],
        FilenameChoice {
            recovery: true,
            ..choice(FilenameEncoding::Cp866)
        },
    );
    assert_eq!(recovery.provenance, NameProvenance::Recovery);
    assert_ne!(recovery.display, normal.display);
    let broken = resolve_name(b"\xff.txt", 0x800, &[], choice(FilenameEncoding::Cp866));
    assert_eq!(broken.state, NameState::Invalid);
    assert_eq!(broken.display, "\\xff\\x2e\\x74\\x78\\x74");
    let repaired = resolve_name(
        b"\xff.txt",
        0x800,
        &[],
        FilenameChoice {
            recovery: true,
            ..choice(FilenameEncoding::Cp866)
        },
    );
    assert_eq!(repaired.state, NameState::Resolved);
    assert_eq!(repaired.provenance, NameProvenance::Recovery);
}

#[test]
fn unicode_fields_require_supported_version_crc_bounds_and_strict_utf8() {
    let raw = b"legacy.txt";
    let crc = crc32fast::hash(raw);
    let valid = unicode(raw, "日本語.txt".as_bytes(), 1, crc);
    let decoded = resolve_name(raw, 0, &valid, choice(FilenameEncoding::Cp866));
    assert_eq!(decoded.display, "日本語.txt");
    assert_eq!(decoded.provenance, NameProvenance::UnicodePath);
    for malformed in [
        unicode(raw, b"other.txt", 2, crc),
        unicode(raw, b"other.txt", 1, crc ^ 1),
        unicode(raw, b"\xff.txt", 1, crc),
        vec![0x75, 0x70, 0xff, 0xff, 1],
        vec![0x75],
    ] {
        let result = resolve_name(raw, 0, &malformed, FilenameChoice::default());
        assert_eq!(result.display, "legacy.txt");
        assert_eq!(result.provenance, NameProvenance::Ascii);
        assert!(!result.diagnostics.is_empty());
    }
}

#[test]
fn contradictory_valid_names_remain_conflicts_until_recovery() {
    let raw = b"original.txt";
    let mut fields = unicode(raw, b"one.txt", 1, crc32fast::hash(raw));
    fields.extend(unicode(raw, b"two.txt", 1, crc32fast::hash(raw)));
    let result = resolve_name(raw, 0, &fields, FilenameChoice::default());
    assert_eq!(result.state, NameState::Conflict);
    let declared = resolve_name(raw, 0x800, &fields, choice(FilenameEncoding::Cp437));
    assert_eq!(declared.state, NameState::Conflict);
    assert_eq!(declared.display, "original.txt");
    let recovered = resolve_name(
        raw,
        0,
        &fields,
        FilenameChoice {
            recovery: true,
            ..choice(FilenameEncoding::Cp437)
        },
    );
    assert_eq!(recovered.display, "original.txt");
    assert_eq!(recovered.state, NameState::Resolved);
}

#[test]
fn mixed_archive_policies_are_scoped_by_ordinal_and_preserve_declarations() {
    let mut policy = FilenamePolicy {
        archive: choice(FilenameEncoding::Cp866),
        ..Default::default()
    };
    policy
        .entries
        .insert(7, choice(FilenameEncoding::Windows1251));
    assert_eq!(
        resolve_name(
            b"\x8f\xe0\xa8\xa2\xa5\xe2.txt",
            0,
            &[],
            policy.choice_for(0)
        )
        .display,
        "Привет.txt"
    );
    assert_eq!(
        resolve_name(
            b"\xcf\xf0\xe8\xe2\xe5\xf2.txt",
            0,
            &[],
            policy.choice_for(7)
        )
        .display,
        "Привет.txt"
    );
    assert_eq!(
        resolve_name("世界.txt".as_bytes(), 0x800, &[], policy.choice_for(7)).display,
        "世界.txt"
    );
    policy.archive = FilenameChoice {
        encoding: None,
        recovery: true,
    };
    assert!(policy.validate().is_err());
}

#[test]
fn strict_decoding_does_not_split_multibyte_names_switch_bom_or_normalize() {
    let japanese = resolve_name(b"\x95\x5c.txt", 0, &[], choice(FilenameEncoding::ShiftJis));
    assert_eq!(japanese.display, "表.txt");
    assert_eq!(
        resolve_name(b"\x95", 0, &[], choice(FilenameEncoding::ShiftJis)).state,
        NameState::Invalid
    );
    assert_eq!(
        resolve_name(
            b"\xef\xbb\xbf.txt",
            0,
            &[],
            choice(FilenameEncoding::Windows1252)
        )
        .display,
        "ï»¿.txt"
    );
    assert_eq!(
        resolve_name(b"\xef\xbb\xbf.txt", 0, &[], choice(FilenameEncoding::Utf8)).display,
        "\u{feff}.txt"
    );
    for name in ["é.txt", "e\u{301}.txt"] {
        assert_eq!(
            resolve_name(name.as_bytes(), 0x800, &[], FilenameChoice::default()).display,
            name
        );
    }
    assert!(FilenameEncoding::parse("iso-8859-1").is_none());
    assert!(FilenameEncoding::parse("cp932").is_none());
}

#[test]
fn raw_byte_inspection_and_terminal_labels_do_not_emit_controls() {
    assert_eq!(
        escape_display("a\n\x1b[31m\t世界\u{202e}\\b"),
        "a\\n\\u{1b}[31m\\t世界\\u{202e}\\\\b"
    );
    let malformed = resolve_name(b"\xff\0\n", 0x800, &[], FilenameChoice::default());
    assert_eq!(malformed.display, "\\xff\\x00\\x0a");
}

#[test]
fn repeated_metadata_keeps_diagnostics_and_conflict_memory_bounded() {
    let malformed = [0x75, 0x70, 0, 0].repeat(16_000);
    let result = resolve_name(b"name.txt", 0, &malformed, FilenameChoice::default());
    assert!(result.diagnostics.len() <= 33);
    let field = unicode(b"name.txt", b"same.txt", 1, crc32fast::hash(b"name.txt"));
    let repeated = field.repeat(1000);
    let result = resolve_name(b"name.txt", 0, &repeated, FilenameChoice::default());
    assert_eq!(result.display, "same.txt");
    assert_eq!(result.state, NameState::Resolved);
}
