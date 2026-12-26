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
        let expected: Vec<_> = fields
            .map(|value| {
                (value != "----")
                    .then(|| char::from_u32(u32::from_str_radix(value, 16).unwrap()).unwrap())
            })
            .collect();
        assert_eq!(expected.len(), 256, "{label}");
        let whole: Option<String> = expected.iter().copied().collect();
        assert_eq!(decode(&raw, encoding), whole, "{label}");
        for (byte, scalar) in raw.iter().zip(expected) {
            assert_eq!(
                decode(&[*byte], encoding),
                scalar.map(String::from),
                "{label} {byte:02x}"
            );
        }
        tested.push(encoding);
    }
    let single_byte: Vec<_> = FilenameEncoding::ALL
        .iter()
        .copied()
        .filter(|encoding| {
            !matches!(
                encoding,
                FilenameEncoding::Utf8
                    | FilenameEncoding::ShiftJis
                    | FilenameEncoding::Gbk
                    | FilenameEncoding::Big5
                    | FilenameEncoding::EucKr
            )
        })
        .collect();
    assert_eq!(tested, single_byte);
}

#[test]
fn a_menu_of_the_encodings_keeps_related_ones_together() {
    let names: Vec<_> = FilenameEncoding::ALL
        .iter()
        .map(|encoding| encoding.as_str())
        .collect();
    assert_eq!(
        names.join(" "),
        "utf-8 cp437 cp737 cp775 cp850 cp852 cp857 cp862 cp866 \
         windows-874 windows-1250 windows-1251 windows-1252 windows-1253 windows-1254 \
         windows-1255 windows-1256 windows-1257 windows-1258 \
         koi8-r koi8-u shift-jis gbk big5 euc-kr"
    );
}

/// A byte that the code page does not define is not replaced: the name is
/// invalid and shows its bytes.
#[test]
fn an_undefined_byte_of_a_code_page_makes_the_name_invalid() {
    for (encoding, raw, shown) in [
        (FilenameEncoding::Cp857, b"a\xd5", "\\x61\\xd5"),
        (FilenameEncoding::Windows874, b"a\xdb", "\\x61\\xdb"),
        (FilenameEncoding::Windows1253, b"a\xd2", "\\x61\\xd2"),
        (FilenameEncoding::Windows1255, b"a\xd9", "\\x61\\xd9"),
        (FilenameEncoding::Windows1257, b"a\xa5", "\\x61\\xa5"),
    ] {
        let found = resolve_name(raw, 0, &[], choice(encoding));
        assert_eq!(found.state, NameState::Invalid, "{encoding:?}");
        assert_eq!(found.provenance, NameProvenance::EscapedBytes);
        assert_eq!(found.display, shown);
    }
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
        ..Default::default()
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
fn a_name_that_is_utf8_by_its_bytes_needs_no_mark() {
    let raw = b"\xc3\xa9.txt";
    let automatic = resolve_name(raw, 0, &[], FilenameChoice::default());
    assert_eq!(automatic.display, "é.txt");
    assert_eq!(automatic.state, NameState::Resolved);
    assert_eq!(automatic.provenance, NameProvenance::UndeclaredUtf8);
    assert_eq!(automatic.encoding, Some(FilenameEncoding::Utf8));
    assert!(automatic.diagnostics.is_empty());
    // The user can still choose another encoding.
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
        ..Default::default()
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
    assert_eq!(result.state, NameState::Conflict);
    assert_eq!(result.candidates.len(), 64);
}

fn header<'a>(raw: &'a [u8], flags: u16, extra: &'a [u8]) -> HeaderNameEvidence<'a> {
    HeaderNameEvidence { raw, flags, extra }
}

fn select(id: NameCandidateId) -> FilenameChoice {
    FilenameChoice {
        representation: Some(id),
        ..Default::default()
    }
}

#[test]
fn local_only_unicode_is_validated_against_local_bytes_and_resolved() {
    let raw = b"legacy.txt";
    let extra = unicode(raw, "日本語.txt".as_bytes(), 1, crc32fast::hash(raw));
    let result = resolve_names(
        header(raw, 0, &[]),
        Some(header(raw, 0, &extra)),
        FilenameChoice::default(),
    );
    assert_eq!(result.display, "日本語.txt");
    assert_eq!(result.state, NameState::Resolved);
    assert_eq!(result.provenance, NameProvenance::UnicodePath);
    assert_eq!(result.candidates.len(), 1);
    assert_eq!(result.candidates[0].id, NameCandidateId::LocalUnicode(0));
    assert_eq!(result.selected_candidate, None);
}

#[test]
fn agreeing_efs_and_unicode_declarations_keep_header_qualified_candidates() {
    let raw = "表.txt".as_bytes();
    let extra = unicode(raw, raw, 1, crc32fast::hash(raw));
    let result = resolve_names(
        header(raw, 0x800, &extra),
        Some(header(raw, 0x800, &extra)),
        FilenameChoice::default(),
    );
    assert_eq!(result.state, NameState::Resolved);
    assert_eq!(result.display, "表.txt");
    assert_eq!(
        result
            .candidates
            .iter()
            .map(|candidate| candidate.id)
            .collect::<Vec<_>>(),
        vec![
            NameCandidateId::CentralEfs,
            NameCandidateId::CentralUnicode(0),
            NameCandidateId::LocalEfs,
            NameCandidateId::LocalUnicode(0)
        ]
    );
}

#[test]
fn conflicting_headers_require_explicit_candidate_and_selection_is_not_recovery() {
    let raw = b"legacy.txt";
    let central = unicode(raw, b"Central.txt", 1, crc32fast::hash(raw));
    let local = unicode(raw, b"Local.txt", 1, crc32fast::hash(raw));
    let automatic = resolve_names(
        header(raw, 0, &central),
        Some(header(raw, 0, &local)),
        choice(FilenameEncoding::Cp437),
    );
    assert_eq!(automatic.state, NameState::Conflict);
    assert_eq!(automatic.selected_candidate, None);
    let selected = resolve_names(
        header(raw, 0, &central),
        Some(header(raw, 0, &local)),
        select(NameCandidateId::LocalUnicode(0)),
    );
    assert_eq!(selected.display, "Local.txt");
    assert_eq!(selected.state, NameState::Resolved);
    assert_eq!(
        selected.selected_candidate,
        Some(NameCandidateId::LocalUnicode(0))
    );
    assert_eq!(selected.provenance, NameProvenance::UnicodePath);
    assert_eq!(selected.candidates.len(), 2);
    let recovered = resolve_names(
        header(raw, 0, &central),
        Some(header(raw, 0, &local)),
        FilenameChoice {
            recovery: true,
            ..choice(FilenameEncoding::Cp437)
        },
    );
    assert_eq!(recovered.display, "legacy.txt");
    assert_eq!(recovered.provenance, NameProvenance::Recovery);
    assert_eq!(recovered.selected_candidate, None);
}

#[test]
fn raw_header_mismatch_survives_fallback_and_recovery_until_header_qualified_selection() {
    let central = b"central.txt";
    let local = b"local.txt";
    for policy in [
        FilenameChoice::default(),
        choice(FilenameEncoding::Cp437),
        FilenameChoice {
            recovery: true,
            ..choice(FilenameEncoding::Cp437)
        },
    ] {
        let result = resolve_names(header(central, 0, &[]), Some(header(local, 0, &[])), policy);
        assert_eq!(result.state, NameState::Conflict);
        assert_eq!(result.selected_candidate, None);
    }
    let selected = resolve_names(
        header(central, 0, &[]),
        Some(header(local, 0, &[])),
        select(NameCandidateId::LocalRaw(FilenameEncoding::Cp437)),
    );
    assert_eq!(selected.state, NameState::Resolved);
    assert_eq!(selected.display, "local.txt");
    assert_eq!(
        selected.selected_candidate,
        Some(NameCandidateId::LocalRaw(FilenameEncoding::Cp437))
    );
}

#[test]
fn invalid_local_unicode_is_diagnosed_without_displacing_valid_central_evidence() {
    let raw = b"legacy.txt";
    let central = unicode(raw, b"Valid.txt", 1, crc32fast::hash(raw));
    for local in [
        unicode(raw, b"Other.txt", 2, crc32fast::hash(raw)),
        unicode(raw, b"Other.txt", 1, crc32fast::hash(raw) ^ 1),
        unicode(raw, b"\xff.txt", 1, crc32fast::hash(raw)),
    ] {
        let result = resolve_names(
            header(raw, 0, &central),
            Some(header(raw, 0, &local)),
            FilenameChoice::default(),
        );
        assert_eq!(result.state, NameState::Resolved);
        assert_eq!(result.display, "Valid.txt");
        assert_eq!(result.candidates.len(), 1);
        assert!(!result.diagnostics.is_empty());
    }
}

#[test]
fn invalid_efs_in_either_header_requires_selection_or_raw_recovery() {
    let raw = b"\xff.txt";
    let extra = unicode(raw, b"Valid.txt", 1, crc32fast::hash(raw));
    for (central_flags, local_flags) in [(0x800, 0), (0, 0x800)] {
        let result = resolve_names(
            header(raw, central_flags, &extra),
            Some(header(raw, local_flags, &[])),
            FilenameChoice::default(),
        );
        assert_eq!(result.state, NameState::Invalid);
        assert_eq!(result.candidates[0].id, NameCandidateId::CentralUnicode(0));
        let selected = resolve_names(
            header(raw, central_flags, &extra),
            Some(header(raw, local_flags, &[])),
            select(NameCandidateId::CentralUnicode(0)),
        );
        assert_eq!(selected.state, NameState::Resolved);
        assert_eq!(selected.display, "Valid.txt");
    }
}

#[test]
fn repeated_unicode_fields_keep_offsets_and_distinguish_agreement_from_conflict() {
    let raw = b"legacy.txt";
    let one = unicode(raw, b"Same.txt", 1, crc32fast::hash(raw));
    let second_offset = u16::try_from(one.len()).unwrap();
    let mut fields = one.clone();
    fields.extend(&one);
    let agreeing = resolve_name(raw, 0, &fields, FilenameChoice::default());
    assert_eq!(agreeing.state, NameState::Resolved);
    assert_eq!(agreeing.candidates.len(), 2);
    assert_eq!(
        agreeing.candidates[1].id,
        NameCandidateId::CentralUnicode(second_offset)
    );
    assert!(!agreeing.diagnostics.is_empty());
    fields.extend(unicode(raw, b"Other.txt", 1, crc32fast::hash(raw)));
    assert_eq!(
        resolve_name(raw, 0, &fields, FilenameChoice::default()).state,
        NameState::Conflict
    );
}

#[test]
fn candidate_overflow_blocks_automatic_resolution_and_retains_requested_late_candidate() {
    let raw = b"legacy.txt";
    let field = unicode(raw, b"Same.txt", 1, crc32fast::hash(raw));
    let fields = field.repeat(100);
    let automatic = resolve_name(raw, 0, &fields, FilenameChoice::default());
    assert_eq!(automatic.state, NameState::Conflict);
    assert_eq!(automatic.candidates.len(), 64);
    assert!(automatic.diagnostics.len() <= 33);
    let id = NameCandidateId::CentralUnicode(u16::try_from(field.len() * 99).unwrap());
    let selected = resolve_name(raw, 0, &fields, select(id));
    assert_eq!(selected.state, NameState::Resolved);
    assert_eq!(selected.selected_candidate, Some(id));
    assert_eq!(selected.candidates.len(), 64);
    assert!(
        selected
            .candidates
            .iter()
            .any(|candidate| candidate.id == id)
    );
}

#[test]
fn nonexistent_invalid_and_incompatible_candidate_choices_never_fall_back() {
    let raw = b"legacy.txt";
    for id in [
        NameCandidateId::LocalUnicode(0),
        NameCandidateId::CentralEfs,
        NameCandidateId::LocalEfs,
    ] {
        let result = resolve_names(header(raw, 0, &[]), Some(header(raw, 0, &[])), select(id));
        assert_ne!(result.state, NameState::Resolved);
        assert_eq!(result.selected_candidate, None);
        assert!(!result.diagnostics.is_empty());
    }
    let mut policy = FilenamePolicy {
        archive: select(NameCandidateId::CentralEfs),
        ..Default::default()
    };
    assert!(policy.validate().is_err());
    policy.archive = FilenameChoice::default();
    policy.entries.insert(
        0,
        FilenameChoice {
            representation: Some(NameCandidateId::CentralEfs),
            ..choice(FilenameEncoding::Utf8)
        },
    );
    assert!(policy.validate().is_err());
    policy.entries.insert(
        0,
        FilenameChoice {
            recovery: true,
            ..select(NameCandidateId::CentralEfs)
        },
    );
    assert!(policy.validate().is_err());
    policy
        .entries
        .insert(0, select(NameCandidateId::CentralEfs));
    assert!(policy.validate().is_ok());
}

#[test]
fn candidate_ids_round_trip_canonical_tokens_and_reject_invalid_provenance() {
    for (id, token) in [
        (NameCandidateId::CentralEfs, "central-efs"),
        (NameCandidateId::LocalEfs, "local-efs"),
        (NameCandidateId::CentralUnicode(0), "central-unicode:0"),
        (NameCandidateId::LocalUnicode(65535), "local-unicode:65535"),
        (
            NameCandidateId::CentralRaw(FilenameEncoding::Cp437),
            "central-raw:cp437",
        ),
        (
            NameCandidateId::LocalRaw(FilenameEncoding::ShiftJis),
            "local-raw:shift-jis",
        ),
    ] {
        assert_eq!(id.to_string(), token);
        assert_eq!(NameCandidateId::parse(token), Some(id));
    }
    for token in [
        "unicode:0",
        "local-unicode:-1",
        "local-unicode:65536",
        "central-raw:cp932",
        "local-efs:0",
        "local-unicode:",
    ] {
        assert_eq!(NameCandidateId::parse(token), None);
    }
}

#[test]
fn explicit_raw_candidates_decode_whole_multibyte_names_strictly() {
    let raw = b"\x95\x5c.txt";
    let selected = resolve_names(
        header(raw, 0, &[]),
        Some(header(raw, 0, &[])),
        select(NameCandidateId::LocalRaw(FilenameEncoding::ShiftJis)),
    );
    assert_eq!(selected.display, "表.txt");
    assert_eq!(selected.state, NameState::Resolved);
    assert_eq!(
        selected.selected_candidate,
        Some(NameCandidateId::LocalRaw(FilenameEncoding::ShiftJis))
    );
    let invalid = resolve_names(
        header(b"\x95", 0, &[]),
        Some(header(b"\x95", 0, &[])),
        select(NameCandidateId::LocalRaw(FilenameEncoding::ShiftJis)),
    );
    assert_ne!(invalid.state, NameState::Resolved);
    assert_eq!(invalid.selected_candidate, None);
}

#[test]
fn undefined_language_extension_and_oversized_public_inputs_remain_bounded() {
    let unknown = [0x08, 0x00, 0x05, 0x00, b'o', b't', b'h', b'e', b'r'];
    let result = resolve_name(b"name.txt", 0, &unknown, FilenameChoice::default());
    assert_eq!(result.display, "name.txt");
    assert!(result.candidates.is_empty());
    assert!(!result.diagnostics.is_empty());
    let oversized = vec![b'a'; 100_000];
    let result = resolve_names(header(&oversized, 0, &[]), None, FilenameChoice::default());
    assert_eq!(result.state, NameState::Invalid);
    assert!(result.display.len() < 4 * 65_535 + 100);
    assert!(result.display.contains("omitted"));
    assert!(result.diagnostics.len() <= 33);
}

#[test]
fn a_short_name_from_dos_is_utf8_only_provisionally() {
    let resolve = |raw: &[u8], code_page_system, other_encoding| {
        let header = HeaderNameEvidence {
            raw,
            flags: 0,
            extra: &[],
        };
        let origin = NameOrigin {
            code_page_system,
            other_encoding,
        };
        let name = resolve_names_from(header, Some(header), FilenameChoice::default(), origin);
        (name.display, name.state)
    };
    let resolved = |text: &str| (text.to_owned(), NameState::Resolved);
    let provisional = |text: &str| (text.to_owned(), NameState::Provisional);
    // The Russian word for a crayfish in CP866 is one character in UTF-8.
    let short = b"\xe0\xa0\xaa.txt";
    assert_eq!(resolve(short, false, false), resolved("\u{82a}.txt"));
    assert_eq!(resolve(short, false, true), resolved("\u{82a}.txt"));
    assert_eq!(resolve(short, true, false), provisional("\u{82a}.txt"));
    assert_eq!(resolve(short, true, true), provisional("αá¬.txt"));
    // Three characters can be an accident, and four are not.
    for (text, sure) in [
        ("жук.txt", false),
        ("жуки.txt", true),
        ("日本語版.txt", true),
    ] {
        let expected = if sure { resolved } else { provisional };
        assert_eq!(resolve(text.as_bytes(), true, false), expected(text));
    }
    assert_eq!(resolve("жуки".as_bytes(), true, true), resolved("жуки"));
    assert_eq!(resolve(b"\xa6\xe3\xaa", false, false), provisional("ªπ¬"));
}

#[test]
fn a_name_in_a_code_page_is_one_that_nothing_describes() {
    let check =
        |raw: &[u8], flags, extra: &[u8]| in_code_page(HeaderNameEvidence { raw, flags, extra });
    let raw = b"caf\x82.txt";
    assert!(check(raw, 0, &[]));
    assert!(!check(raw, 0x800, &[]));
    assert!(!check(
        raw,
        0,
        &unicode(raw, "café.txt".as_bytes(), 1, crc32fast::hash(raw))
    ));
    assert!(!check(b"cafe.txt", 0, &[]) && !check("café.txt".as_bytes(), 0, &[]));
}
