use std::path::{Path, PathBuf};

use super::*;
use crate::archive::{ArchiveCapabilities, builtin_registry};

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn compiled() -> Vec<ProviderDescriptor> {
    let mut descriptors: Vec<_> = builtin_registry().descriptors().cloned().collect();
    descriptors.push(crate::archive::recovery::descriptor());
    descriptors
}

fn problems() -> Vec<String> {
    validate(RECORDS, PROVIDERS, &compiled(), MATRIX_ROWS)
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[test]
fn shipped_records_are_complete_and_match_the_compiled_providers() {
    let mut problems = problems();
    // A run that records evidence has no current record of it yet.
    if std::env::var_os("ARCFORGE_RECORDING_EVIDENCE").is_some() {
        problems.retain(|problem| {
            !["has no CI record", "is stale since", "was recorded without"]
                .iter()
                .any(|refreshed| problem.contains(refreshed))
        });
    }
    assert_eq!(problems, Vec::<String>::new());
}

#[test]
fn every_matrix_row_has_a_record_and_aliases_are_not_formats() {
    assert_eq!(MATRIX_ROWS.len(), 47);
    for row in MATRIX_ROWS {
        assert!(
            RECORDS
                .iter()
                .any(|record| record.matrix_rows().any(|known| known == *row)),
            "{row}"
        );
    }
    let aliases: usize = RECORDS.iter().map(|record| record.aliases.len()).sum();
    assert!(aliases > 0);
    // The serialized report counts records, never aliases or extensions.
    let report = serde_json::to_value(support_report()).unwrap();
    assert_eq!(report["formats"].as_array().unwrap().len(), RECORDS.len());
}

#[test]
fn evidence_names_existing_fixtures_tests_cases_and_release_targets() {
    let root = repository();
    let targets = std::fs::read_to_string(root.join("release/targets.json")).unwrap();
    for target in records::SIX_TARGETS {
        assert!(targets.contains(&format!("\"{target}\"")), "{target}");
    }
    for evidence in inputs::all_evidence() {
        for fixture in evidence.fixtures {
            assert!(root.join(fixture).is_file(), "{fixture}");
        }
        for test in evidence.tests {
            if let Err(problem) = inputs::test_source(&root, test) {
                panic!("evidence {}: {problem}", evidence.id);
            }
        }
        if let Err(problem) = inputs::case_entries(&root, evidence.cases) {
            panic!("evidence {}: {problem}", evidence.id);
        }
        for target in evidence.recorded().map_or(&[][..], |set| &set.targets) {
            assert!(targets.contains(&format!("\"{target}\"")), "{target}");
        }
    }
    // The same name for other inputs would share one CI record.
    let mut sets = std::collections::BTreeMap::new();
    for record in RECORDS {
        let named = record
            .operations
            .iter()
            .filter_map(|item| item.evidence)
            .chain(record.features.iter().filter_map(|item| item.evidence))
            .chain(record.codecs.iter().filter_map(|item| item.evidence));
        for evidence in named {
            let known = sets.entry(evidence.id).or_insert(evidence);
            assert_eq!(
                *known, evidence,
                "two evidence sets are named {}",
                evidence.id
            );
        }
    }
}

#[test]
fn a_test_is_found_by_its_attribute_and_not_by_its_name_in_text() {
    let root = std::env::temp_dir().join(format!("arcforge-evidence-{}", std::process::id()));
    std::fs::create_dir_all(root.join("tests")).unwrap();
    std::fs::write(
        root.join("tests/a.rs"),
        "// fn mentioned() is only a comment\n\
         fn helper() {}\n\
         \n\
         /// Documented.\n\
         #[test]\n\
         fn real() {\n    helper();\n}\n\
         \n\
         #[test]\n\
         #[ignore]\n\
         fn ignored() {}\n\
         \n\
         mod inner {\n    #[test]\n    fn nested() {\n        assert!(true);\n    }\n}\n",
    )
    .unwrap();
    let source = inputs::test_source(&root, "tests/a.rs::real").unwrap();
    assert_eq!(
        source,
        "/// Documented.\n#[test]\nfn real() {\n    helper();\n}"
    );
    assert!(
        inputs::test_source(&root, "tests/a.rs::nested")
            .unwrap()
            .ends_with("    }")
    );
    for (test, problem) in [
        ("tests/a.rs::mentioned", "0 functions"),
        ("tests/a.rs::helper", "not a #[test]"),
        ("tests/a.rs::ignored", "#[ignore]"),
        ("tests/a.rs::missing", "0 functions"),
    ] {
        let error = inputs::test_source(&root, test).unwrap_err();
        assert!(error.contains(problem), "{test}: {error}");
    }
    std::fs::remove_dir_all(&root).unwrap();
}

/// A test that some target skips is no evidence for it, however the gate
/// is written: on the function, on a module around it, on the declaration
/// of its file, or at the top of the file. Text that only looks like a
/// gate, in a comment or a string, changes nothing.
#[test]
fn a_gated_or_ignored_test_is_refused_however_it_is_written() {
    let root = std::env::temp_dir().join(format!("arcforge-gates-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let write = |path: &str, text: &str| {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "src/lib.rs",
        "#[cfg(test)]\nmod plain;\n\
         #[cfg(windows)]\nmod system;\n\
         #[cfg(test)]\n#[path = \"elsewhere.rs\"]\nmod renamed;\n\
         #[cfg(unix)]\n#[path = \"one_system.rs\"]\nmod another;\n",
    );
    write(
        "src/plain.rs",
        "#[cfg(unix)]\n\
         mod unix {\n    #[test]\n    fn in_a_gated_module() {}\n}\n\
         #[cfg(all(test, not(target_os = \"macos\")))]\n\
         mod outer {\n    mod inner {\n        #[test]\n        fn deep_in_one() {}\n    }\n}\n\
         #[test]\n\
         #[ignore = \"slow\"]\n\
         // It takes a minute.\n\
         fn ignored_above_a_comment() {}\n\
         #[test]\n\
         #[cfg(any(\n    target_os = \"linux\",\n    target_os = \"macos\",\n))]\n\
         fn gated_over_several_lines() {}\n\
         #[ignore = \"slow\"]\n\
         // It takes a minute.\n\
         #[test]\n\
         fn ignored_above_the_test_attribute() {}\n\
         #[cfg(any(\n    target_os = \"linux\",\n    target_os = \"macos\",\n))]\n\
         #[test]\n\
         fn gated_above_the_test_attribute() {}\n\
         #[test]\n\
         #[cfg_attr(windows, ignore)]\n\
         fn ignored_on_one_system() {}\n\
         #[test]\n\
         #[cfg_attr(windows, allow(unused), ignore)]\n\
         fn ignored_beside_a_lint() {}\n\
         #[cfg(test)]\n\
         mod tests {\n\
         \x20   // #[cfg(windows)] mod quoted {\n\
         \x20   const TEXT: &str = \"#[ignore] { fn runs() {\";\n\
         \x20   const RAW: &str = r#\"} #[cfg(unix)] \"{\" \"#;\n\
         \x20   const BRACE: char = '{';\n\
         \x20   /// Runs everywhere.\n\
         \x20   #[test]\n\
         \x20   // A note between the attribute and the function.\n\
         \x20   fn runs() {\n        assert_ne!('}', BRACE);\n    }\n}\n",
    );
    write("src/system.rs", "#[test]\nfn on_one_system() {}\n");
    write(
        "src/elsewhere.rs",
        "#![cfg_attr(unix, expect(dead_code, reason = \"x\"))]\n#[test]\nfn in_a_renamed_file() {}\n",
    );
    write("src/one_system.rs", "#[test]\nfn in_a_gated_file() {}\n");
    write("src/orphan.rs", "#[test]\nfn in_no_module() {}\n");
    write(
        "tests/whole_file.rs",
        "#![cfg(windows)]\n#[test]\nfn in_a_gated_crate() {}\n",
    );

    let mut unexpected = Vec::new();
    for (test, problem) in [
        ("src/plain.rs::in_a_gated_module", "#[cfg(unix)]"),
        ("src/plain.rs::deep_in_one", "#[cfg(all(test, not("),
        ("src/plain.rs::ignored_above_a_comment", "#[ignore"),
        ("src/plain.rs::gated_over_several_lines", "#[cfg(any("),
        ("src/plain.rs::ignored_above_the_test_attribute", "#[ignore"),
        ("src/plain.rs::gated_above_the_test_attribute", "#[cfg(any("),
        ("src/plain.rs::ignored_on_one_system", "#[cfg_attr(windows"),
        ("src/plain.rs::ignored_beside_a_lint", "#[cfg_attr(windows"),
        ("src/system.rs::on_one_system", "#[cfg(windows)]"),
        ("src/one_system.rs::in_a_gated_file", "#[cfg(unix)]"),
        ("src/orphan.rs::in_no_module", "no module declares"),
        ("tests/whole_file.rs::in_a_gated_crate", "#![cfg(windows)]"),
    ] {
        match inputs::test_source(&root, test) {
            Ok(_) => unexpected.push(format!("{test} is accepted")),
            Err(error) if error.contains(problem) => {}
            Err(error) => unexpected.push(format!("{test}: {error}, expected {problem}")),
        }
    }
    match inputs::test_source(&root, "src/plain.rs::runs") {
        Ok(source) => assert_eq!(
            source,
            "    /// Runs everywhere.\n    #[test]\n    // A note between the attribute and the \
             function.\n    fn runs() {\n        assert_ne!('}', BRACE);\n    }"
        ),
        Err(error) => unexpected.push(format!("runs is refused: {error}")),
    }
    if let Err(error) = inputs::test_source(&root, "src/elsewhere.rs::in_a_renamed_file") {
        unexpected.push(format!("in_a_renamed_file is refused: {error}"));
    }
    std::fs::remove_dir_all(&root).unwrap();
    assert!(unexpected.is_empty(), "{unexpected:#?}");
}

/// The files a `create` case archives are the manifest's shared inputs, so
/// they are in the digest of every set that names such a case.
#[test]
fn the_shared_inputs_are_in_the_digest_of_a_create_case() {
    let root = std::env::temp_dir().join(format!("arcforge-inputs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("tests/fixtures")).unwrap();
    let path = "tests/fixtures/conformance-manifest.json";
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(repository().join(path)).unwrap()).unwrap();
    let digest = |manifest: &serde_json::Value, cases: &'static [&'static str]| {
        std::fs::write(root.join(path), serde_json::to_vec(manifest).unwrap()).unwrap();
        let evidence = Evidence {
            id: "inputs",
            fixtures: &[],
            tests: &[],
            cases,
        };
        inputs::inputs_sha256(&evidence, &root).unwrap()
    };
    let create = &["zip/manifest-inputs/create"];
    let rewrite = &["zip/cpython-zipfile/rewrite"];
    let before = (digest(&manifest, create), digest(&manifest, rewrite));
    manifest["inputs"]["tree"]
        .as_array_mut()
        .unwrap()
        .truncate(1);
    let after = (digest(&manifest, create), digest(&manifest, rewrite));
    std::fs::remove_dir_all(&root).unwrap();
    assert_ne!(before.0, after.0, "the created archive has other contents");
    assert_eq!(before.1, after.1, "a rewrite does not use them");
}

#[test]
fn recorded_evidence_is_well_formed_and_each_set_is_named() {
    let file: RecordedEvidenceFile = serde_json::from_str(RECORDED_EVIDENCE).unwrap();
    assert_eq!(file.schema, EVIDENCE_SCHEMA);
    assert_eq!(file.version, EVIDENCE_SCHEMA_VERSION);
    assert_eq!(file.sets, recorded_evidence());
    let named: BTreeSet<&str> = inputs::all_evidence()
        .iter()
        .map(|evidence| evidence.id)
        .collect();
    let mut seen = BTreeSet::new();
    for set in &file.sets {
        assert!(seen.insert(set.id.as_str()), "{} is recorded twice", set.id);
        assert!(
            named.contains(set.id.as_str()),
            "{} is recorded but no record names it",
            set.id
        );
    }
}

/// Whether a verified claim names the set. Only those fail when it is
/// missing or stale; a partial or experimental claim shows it on the page.
fn backs_verified(id: &str) -> bool {
    let verified = SupportStatus::Verified;
    let named = |evidence: Option<&Evidence>| evidence.is_some_and(|item| item.id == id);
    RECORDS.iter().any(|record| {
        record
            .operations
            .iter()
            .any(|item| item.status == verified && named(item.evidence))
            || record
                .features
                .iter()
                .any(|item| item.status == verified && named(item.evidence))
            || record.codecs.iter().any(|item| {
                (item.decode == verified || item.encode == verified) && named(item.evidence)
            })
    }) || PREVIEW_HOSTS
        .iter()
        .any(|host| host.status == verified && named(host.evidence))
}

/// The recorded sets whose inputs differ now, with a line for each.
fn stale_now() -> Vec<(&'static Evidence, String)> {
    let root = repository();
    inputs::all_evidence()
        .into_iter()
        .filter_map(|evidence| {
            let recorded = evidence.recorded()?;
            let now = inputs::inputs_sha256(evidence, &root).unwrap();
            (now != recorded.inputs_sha256).then(|| {
                (
                    evidence,
                    format!(
                        "{}: recorded at {} for inputs {}, which are now {now}",
                        evidence.id, recorded.revision, recorded.inputs_sha256
                    ),
                )
            })
        })
        .collect()
}

/// Evidence is about the inputs CI ran. When a named fixture, test or
/// conformance case changes, the record no longer says anything about it:
/// record it again from a passing run (docs/conformance.md). A run that
/// records evidence sets `ARCFORGE_RECORDING_EVIDENCE`, so the stale set
/// does not fail the run that refreshes it.
///
/// Only a set a verified claim names fails here. A stale set behind a
/// partial or experimental claim is a warning, and `docs/formats.md` says
/// "stale since" for it (see `format_support_page`).
#[test]
fn recorded_evidence_is_current() {
    let recording = std::env::var_os("ARCFORGE_RECORDING_EVIDENCE").is_some();
    let (failures, warnings) = stale_verdict(stale_now(), recording);
    for line in warnings {
        eprintln!("warning: {line}");
    }
    assert!(
        failures.is_empty(),
        "stale evidence behind a verified claim; record it again (docs/conformance.md):\n{}",
        failures.join("\n")
    );
}

/// What the stale sets fail and what they only warn about.
fn stale_verdict(stale: Vec<(&Evidence, String)>, recording: bool) -> (Vec<String>, Vec<String>) {
    let mut failures = Vec::new();
    let mut warnings = Vec::new();
    for (evidence, line) in stale {
        if recording {
            warnings.push(format!("stale evidence, being recorded again: {line}"));
        } else if backs_verified(evidence.id) {
            failures.push(line);
        } else {
            warnings.push(format!(
                "stale evidence behind a claim that is not verified: {line}"
            ));
        }
    }
    (failures, warnings)
}

/// Changing a named test's body, or a named fixture, changes the set's
/// digest; changing another function in the same file does not. A stale
/// set behind a verified claim fails, behind a partial one it warns, and a
/// recording run lets both through.
#[test]
fn a_changed_input_makes_its_set_stale_and_the_gate_fails() {
    let root = std::env::temp_dir().join(format!("arcforge-stale-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("fixture.bin"), b"reference bytes").unwrap();
    let source = "#[test]\nfn named() {\n    assert!(true);\n}\n\nfn other() {}\n";
    std::fs::write(root.join("src/lib.rs"), source).unwrap();
    let evidence = |id| Evidence {
        id,
        fixtures: &["fixture.bin"],
        tests: &["src/lib.rs::named"],
        cases: &[],
    };
    let zip = evidence("zip");
    let recorded = inputs::inputs_sha256(&zip, &root).unwrap();

    std::fs::write(
        root.join("src/lib.rs"),
        source.replace("fn other() {}", "fn other() { }"),
    )
    .unwrap();
    assert_eq!(inputs::inputs_sha256(&zip, &root).unwrap(), recorded);
    std::fs::write(
        root.join("src/lib.rs"),
        source.replace(
            "    assert!(true);\n",
            "    assert!(true);\n    assert!(1 == 1);\n",
        ),
    )
    .unwrap();
    let after_test = inputs::inputs_sha256(&zip, &root).unwrap();
    assert_ne!(after_test, recorded);
    std::fs::write(root.join("fixture.bin"), b"other bytes").unwrap();
    assert_ne!(inputs::inputs_sha256(&zip, &root).unwrap(), after_test);
    let _ = std::fs::remove_dir_all(&root);

    let partial = evidence("partial-only");
    let stale = || {
        vec![
            (&zip, "zip changed".to_owned()),
            (&partial, "partial changed".to_owned()),
        ]
    };
    let (failures, warnings) = stale_verdict(stale(), false);
    assert_eq!(failures, ["zip changed"]);
    assert_eq!(
        warnings,
        ["stale evidence behind a claim that is not verified: partial changed"]
    );
    let (failures, warnings) = stale_verdict(stale(), true);
    assert!(failures.is_empty());
    assert_eq!(warnings.len(), 2);
}

#[test]
fn a_set_behind_a_verified_claim_is_told_apart_from_a_partial_one() {
    assert!(backs_verified("zip"));
    assert!(backs_verified("split-zip"));
    assert!(!backs_verified("never-recorded"));
    let partial = Evidence {
        id: "partial-only",
        fixtures: &["tests/fixtures/python-zipfile.hex"],
        tests: &[],
        cases: &["zip/cpython-zipfile/"],
    };
    let mut problems = Vec::new();
    check_evidence(
        "zip",
        "list",
        SupportStatus::Partial,
        Some(&partial),
        None,
        &mut |_, problem| problems.push(problem),
    );
    assert_eq!(
        problems,
        Vec::<String>::new(),
        "a partial claim without a CI record"
    );
    check_evidence(
        "zip",
        "list",
        SupportStatus::Verified,
        Some(&partial),
        None,
        &mut |_, problem| problems.push(problem),
    );
    assert_eq!(
        problems,
        ["list evidence partial-only has no CI record in support/evidence.json"]
    );
}

/// A verified claim is about every target the provider is built for, so a
/// record of one target does not back it. A partial claim may have less.
#[test]
fn a_verified_claim_needs_evidence_from_every_target_of_its_provider() {
    let provider = PROVIDERS.iter().find(|item| item.id == "zip-rs").unwrap();
    let zip = inputs::all_evidence()
        .into_iter()
        .find(|evidence| evidence.id == "zip")
        .unwrap();
    let problems = |status, targets: &[&str]| {
        let recorded = RecordedEvidence {
            id: "zip".into(),
            revision: "0".repeat(40),
            inputs_sha256: "0".repeat(64),
            targets: targets.iter().map(|&target| target.into()).collect(),
            translated: Default::default(),
            runs: Vec::new(),
        };
        let mut problems = Vec::new();
        check_recorded(
            "zip",
            "list",
            status,
            (zip, &recorded),
            Some(provider),
            &mut |_, problem| problems.push(problem),
        );
        // Whether the set is stale in this checkout is another question.
        problems.retain(|problem| !problem.contains("is stale since"));
        problems
    };
    let one = &provider.targets[..1];
    assert!(provider.targets.len() > 1);
    assert_eq!(
        problems(SupportStatus::Verified, provider.targets),
        Vec::<String>::new()
    );
    assert_eq!(problems(SupportStatus::Partial, one), Vec::<String>::new());
    let problems = problems(SupportStatus::Verified, one).join("\n");
    for target in &provider.targets[1..] {
        assert!(problems.contains(target), "{target} in {problems:?}");
    }
}

#[test]
fn the_page_marks_stale_evidence_with_its_revision() {
    let zip = inputs::all_evidence()
        .into_iter()
        .find(|evidence| evidence.id == "zip")
        .unwrap();
    let Some(recorded) = zip.recorded() else {
        eprintln!("no CI record of the zip set here");
        return;
    };
    let page = render_markdown_with(&|evidence| evidence.id == "zip");
    assert!(
        page.contains(&format!(
            "`zip`, stale since `{}`",
            &recorded.revision[..12]
        )),
        "{page}"
    );
    assert!(page.contains("stale: its inputs changed since"));
    assert!(!render_markdown_with(&|_| false).contains("stale since"));
}

#[test]
fn provider_dependencies_match_the_lockfile() {
    let lock = std::fs::read_to_string(repository().join("Cargo.lock")).unwrap();
    for provider in PROVIDERS {
        for dependency in provider.dependencies {
            assert!(
                lock.contains(&format!(
                    "name = \"{}\"\nversion = \"{}\"",
                    dependency.name, dependency.version
                )),
                "{} {}",
                dependency.name,
                dependency.version
            );
        }
    }
}

/// The page for a checkout whose stale sets are `stale`.
fn format_page(stale: &[String]) -> String {
    render_markdown_with(&|evidence| stale.iter().any(|id| id == evidence.id))
}

/// Which of the two generated files are out of date: `page`, the text of
/// `docs/formats.md`, and `listed`, the sets `support/stale-evidence.json`
/// lists, where the sets in `stale` are the stale ones now.
///
/// A run that records evidence is started from a checkout whose sets are
/// stale, and what it records makes them current again, so it does not ask
/// for the markers in between. The rest of the page must be current there
/// too.
fn out_of_date(
    page: &str,
    listed: &[String],
    stale: &[String],
    recording: bool,
) -> Vec<&'static str> {
    let mut files = Vec::new();
    if listed != stale && !recording {
        files.push("crates/core/src/archive/support/stale-evidence.json");
    }
    if page.replace("\r\n", "\n") != format_page(if recording { listed } else { stale }) {
        files.push("docs/formats.md");
    }
    files
}

/// The page and `support/stale-evidence.json` say which recorded sets
/// changed since CI ran them; both are regenerated together.
#[test]
fn format_support_page() {
    let path = repository().join("docs/formats.md");
    let stale_path = repository().join("crates/core/src/archive/support/stale-evidence.json");
    let mut stale: Vec<String> = stale_now()
        .into_iter()
        .map(|(evidence, _)| evidence.id.to_owned())
        .collect();
    stale.sort();
    let mut listed: StaleEvidenceFile = serde_json::from_str(STALE_EVIDENCE).unwrap();
    if std::env::var_os("ARCFORGE_UPDATE_FORMAT_DOCS").is_some() {
        listed.stale = stale.clone();
        std::fs::write(&path, format_page(&stale)).unwrap();
        std::fs::write(
            &stale_path,
            serde_json::to_string_pretty(&listed).unwrap() + "\n",
        )
        .unwrap();
    }
    let problems = out_of_date(
        &std::fs::read_to_string(&path).unwrap_or_default(),
        &listed.stale,
        &stale,
        std::env::var_os("ARCFORGE_RECORDING_EVIDENCE").is_some(),
    );
    assert!(
        problems.is_empty(),
        "{} out of date; run ARCFORGE_UPDATE_FORMAT_DOCS=1 cargo test -p arcforge-core --lib format_support_page",
        problems.join(" and ")
    );
}

/// The documented way to record evidence starts a CI run from a checkout
/// with a stale set whose page is not regenerated yet. That run lets the
/// missing markers through and nothing else; every other run asks for them.
#[test]
fn a_recording_run_accepts_a_page_without_the_new_stale_markers() {
    let none: Vec<String> = Vec::new();
    let stale = vec!["zip".to_owned()];
    let before = format_page(&none);
    let files = [
        "crates/core/src/archive/support/stale-evidence.json",
        "docs/formats.md",
    ];
    assert_eq!(out_of_date(&before, &none, &stale, false), files);
    assert_eq!(out_of_date(&before, &none, &stale, true), none);
    // Regenerated before the run starts, it is accepted as well.
    let marked = format_page(&stale);
    for recording in [false, true] {
        assert_eq!(out_of_date(&marked, &stale, &stale, recording), none);
    }
    let edited = format!("{before}A line no record has.\n");
    assert_eq!(out_of_date(&edited, &none, &stale, true), files[1..]);
}

/// The page says which target's build ran translated, and a record may say
/// so only about a target it names.
#[test]
fn a_target_that_ran_translated_is_named_so() {
    let mut recorded = RecordedEvidence {
        id: "zip".into(),
        revision: "0".repeat(40),
        inputs_sha256: "0".repeat(64),
        targets: vec!["aarch64-apple-darwin".into(), "x86_64-apple-darwin".into()],
        translated: BTreeMap::from([("x86_64-apple-darwin".into(), "rosetta-2".into())]),
        runs: Vec::new(),
    };
    assert_eq!(
        recorded.target_names(),
        [
            "aarch64-apple-darwin",
            "x86_64-apple-darwin (under Rosetta 2)"
        ]
    );
    let zip = inputs::all_evidence()
        .into_iter()
        .find(|evidence| evidence.id == "zip")
        .unwrap();
    let problems = |recorded: &RecordedEvidence| {
        let mut problems = Vec::new();
        let partial = SupportStatus::Partial;
        check_recorded(
            "zip",
            "list",
            partial,
            (zip, recorded),
            None,
            &mut |_, problem| {
                problems.push(problem);
            },
        );
        problems
    };
    assert_eq!(problems(&recorded), Vec::<String>::new());
    recorded.targets.pop();
    assert_eq!(
        problems(&recorded),
        ["list evidence zip ran translated on x86_64-apple-darwin, which it does not name"]
    );
}

fn zip_record() -> FormatRecord {
    *format_record("zip").unwrap()
}

fn validate_one(record: FormatRecord) -> Vec<String> {
    let records = [record];
    let descriptors = compiled();
    validate(
        &records,
        PROVIDERS,
        &descriptors,
        &record.matrix_rows().collect::<Vec<_>>(),
    )
    .iter()
    .filter(|problem| problem.record == record.id)
    .map(|problem| problem.problem.clone())
    .collect()
}

fn with_operation(operation: OperationRecord) -> FormatRecord {
    let mut operations = zip_record().operations.to_vec();
    let slot = operations
        .iter_mut()
        .find(|item| item.operation == operation.operation)
        .unwrap();
    *slot = operation;
    FormatRecord {
        operations: operations.leak(),
        ..zip_record()
    }
}

#[test]
fn contradictory_or_incomplete_assertions_are_rejected() {
    // A claimed repair that the compiled provider does not declare.
    let repair = validate_one(with_operation(OperationRecord {
        operation: SupportOperation::Repair,
        status: SupportStatus::Experimental,
        provider: Some("zip-rs"),
        evidence: None,
        pending: &[],
        note: "",
    }));
    assert!(
        repair.iter().any(
            |problem| problem.contains("repair is experimental in the record but not declared")
        ),
        "{repair:?}"
    );

    // Verified without evidence.
    let unproven = validate_one(with_operation(OperationRecord {
        evidence: None,
        ..*zip_record().operation(SupportOperation::List).unwrap()
    }));
    assert!(
        unproven
            .iter()
            .any(|problem| problem.contains("verified without evidence")),
        "{unproven:?}"
    );

    // Planned without an owner, and a static run-time status.
    let orphan = validate_one(with_operation(OperationRecord {
        operation: SupportOperation::Repair,
        status: SupportStatus::Planned,
        provider: None,
        evidence: None,
        pending: &[],
        note: "",
    }));
    assert!(
        orphan
            .iter()
            .any(|problem| problem.contains("planned without a linked issue")),
        "{orphan:?}"
    );
    let runtime = validate_one(with_operation(OperationRecord {
        operation: SupportOperation::Repair,
        status: SupportStatus::Unavailable,
        provider: None,
        evidence: None,
        pending: &[],
        note: "",
    }));
    assert!(
        runtime
            .iter()
            .any(|problem| problem.contains("run-time status")),
        "{runtime:?}"
    );

    // A missing operation and a codec the compiled provider cannot decode.
    let missing = validate_one(FormatRecord {
        operations: &zip_record().operations[1..],
        codecs: &[CodecRecord {
            id: "ppmd",
            decode: SupportStatus::Experimental,
            encode: SupportStatus::Experimental,
            evidence: None,
            pending: &[],
            note: "",
        }],
        ..zip_record()
    });
    assert!(
        missing
            .iter()
            .any(|problem| problem.contains("detect has 0 records")),
        "{missing:?}"
    );
    assert!(
        missing
            .iter()
            .any(|problem| problem.contains("decoded codecs")),
        "{missing:?}"
    );

    // Duplicate identities, aliases that are formats, an unknown row, and a
    // compiled variant without a record.
    let alias = FormatRecord {
        id: "zip-copy",
        aliases: &["ZIP"],
        extensions: &[],
        ..zip_record()
    };
    let duplicate = [zip_record(), zip_record(), alias];
    let problems: Vec<_> = validate(&duplicate, PROVIDERS, &compiled(), &["other row"])
        .iter()
        .map(ToString::to_string)
        .collect();
    for expected in [
        "duplicate format identity",
        "alias \"ZIP\" is also a format identity",
        "is not in epic #6",
        "zip64: a compiled variant has no record",
        "other row: an epic #6 matrix row has no record",
    ] {
        assert!(
            problems.iter().any(|problem| problem.contains(expected)),
            "{expected}: {problems:?}"
        );
    }
}

#[test]
fn provider_versions_and_targets_are_checked() {
    let mut descriptor = compiled().remove(0);
    descriptor.version = "0.0.0".into();
    let problems: Vec<_> = validate(RECORDS, PROVIDERS, &[descriptor], MATRIX_ROWS)
        .iter()
        .map(ToString::to_string)
        .collect();
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("differs from the compiled")),
        "{problems:?}"
    );
}

#[test]
fn an_operation_whose_provider_does_not_work_is_unavailable_not_unsupported() {
    let failed = || ProviderAvailability::Missing("the codec failed its self-check".into());
    let operation = OperationRecord {
        operation: SupportOperation::List,
        status: SupportStatus::Experimental,
        provider: Some("fixture"),
        evidence: None,
        pending: &[],
        note: "",
    };
    let (status, reason) = effective_status(&operation, |_| failed());
    assert_eq!(status, SupportStatus::Unavailable);
    assert_eq!(reason.as_deref(), Some("the codec failed its self-check"));

    // A provider outside its targets is not built, not missing.
    let provider = PROVIDERS[0];
    let elsewhere = provider.availability_on(Some("riscv64gc-unknown-linux-gnu"));
    assert_eq!(elsewhere, ProviderAvailability::NotBuilt);
    let (status, reason) = effective_status(&operation, |_| elsewhere.clone());
    assert_eq!(status, SupportStatus::Unavailable);
    assert_eq!(
        reason.as_deref(),
        Some("fixture is not built for this target")
    );
    assert_eq!(
        provider.availability_on(Some("aarch64-apple-darwin")),
        ProviderAvailability::Available
    );
}

/// ArcForge reads every format by itself (#1056).
#[test]
fn every_provider_is_part_of_arcforge() {
    let report = serde_json::to_value(support_report()).unwrap();
    for provider in report["providers"].as_array().unwrap() {
        assert_eq!(provider["distribution"], "bundled", "{}", provider["id"]);
    }
}

#[test]
fn disabled_commands_explain_themselves_from_the_records() {
    let descriptor = compiled().remove(0);
    let zip64 = descriptor.variants[1].clone();
    let capabilities =
        ArchiveCapabilities::new(&descriptor, zip64).with_disabled(&[ArchiveCapability::SaveCopy]);
    assert_eq!(
        capabilities.unavailable_reason(ArchiveCapability::List),
        None
    );
    let reason = capabilities
        .unavailable_reason(ArchiveCapability::Delete)
        .unwrap();
    assert!(
        reason.contains("cannot save this ZIP64 archive"),
        "{reason}"
    );

    let recovered = crate::archive::recovery::descriptor();
    let format = recovered.variants[0].clone();
    let capabilities = ArchiveCapabilities::new(&recovered, format);
    let reason = capabilities
        .unavailable_reason(ArchiveCapability::SaveCopy)
        .unwrap();
    assert!(
        reason.starts_with("ArcForge does not support saving for ZIP (recovered entries)."),
        "{reason}"
    );
    assert!(reason.contains("unconfirmed metadata"), "{reason}");

    // The record offers metadata, but this variant does not declare
    // filename reinterpretation: not "planned".
    let reason = capabilities
        .unavailable_reason(ArchiveCapability::ReinterpretNames)
        .unwrap();
    assert_eq!(
        reason,
        "Changing the filename encoding is not offered for ZIP (recovered entries)."
    );
    // A provider missing on this machine is named as unavailable.
    let descriptor = compiled().remove(0);
    let zip = descriptor.variants[0].clone();
    let capabilities = ArchiveCapabilities::new(&descriptor, zip)
        .with_disabled(&[])
        .without_declared(ArchiveCapability::Preview);
    let reason = unavailable_reason_with(&capabilities, ArchiveCapability::Preview, |_| {
        ProviderAvailability::Missing("zip-rs is not installed".into())
    })
    .unwrap();
    assert_eq!(
        reason,
        "Preview for ZIP is not available on this computer. zip-rs is not installed."
    );
}

#[test]
fn offered_claims_need_a_compiled_provider_and_complete_evidence() {
    // Offered operations on a record that names no provider.
    let orphan = FormatRecord {
        id: "zip-aliases",
        provider: None,
        ..zip_record()
    };
    let problems: Vec<_> = validate(&[orphan], PROVIDERS, &compiled(), MATRIX_ROWS)
        .iter()
        .filter(|problem| problem.record == "zip-aliases")
        .map(ToString::to_string)
        .collect();
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("names no provider")),
        "{problems:?}"
    );

    // A verified feature without evidence, a duplicate feature, a
    // duplicate codec, an encoder the provider does not have, evidence CI
    // never recorded, and evidence on a planned operation.
    let mut features = zip_record().features.to_vec();
    features.push(features[0]);
    let comments = features
        .iter_mut()
        .find(|item| item.feature == SupportFeature::Comments)
        .unwrap();
    comments.evidence = None;
    let mut codecs = zip_record().codecs.to_vec();
    codecs.push(codecs[0]);
    let deflate64 = codecs
        .iter_mut()
        .find(|codec| codec.id == "deflate64")
        .unwrap();
    deflate64.encode = SupportStatus::Experimental;
    static UNRECORDED: Evidence = Evidence {
        id: "never-recorded",
        fixtures: &["tests/fixtures/python-zipfile.hex"],
        tests: &["a.rs::b"],
        cases: &[],
    };
    let mut operations = zip_record().operations.to_vec();
    operations[1].evidence = Some(&UNRECORDED);
    let planned = operations
        .iter_mut()
        .find(|item| item.operation == SupportOperation::Repair)
        .unwrap();
    planned.status = SupportStatus::Planned;
    planned.provider = None;
    planned.pending = &[1];
    planned.evidence = zip_record().operations[0].evidence;
    let broken = validate_one(FormatRecord {
        features: features.leak(),
        codecs: codecs.leak(),
        operations: operations.leak(),
        ..zip_record()
    });
    for expected in [
        "feature comments is verified without evidence",
        "feature content_encryption has 2 records",
        "codec stored is listed twice",
        "encoded codecs",
        "never-recorded has no CI record",
        "repair has evidence but is planned",
    ] {
        assert!(
            broken.iter().any(|problem| problem.contains(expected)),
            "{expected}: {broken:?}"
        );
    }

    // A pending record may not list features, and an extension may not be
    // a format identity in another case.
    let pending = FormatRecord {
        features: zip_record().features,
        extensions: &["GZIP"],
        ..*format_record("hxs").unwrap()
    };
    let problems: Vec<_> = validate(
        &[pending, *format_record("gzip").unwrap()],
        PROVIDERS,
        &[],
        MATRIX_ROWS,
    )
    .iter()
    .map(ToString::to_string)
    .collect();
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("lists features or codecs")),
        "{problems:?}"
    );
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("\"GZIP\" is also a format identity")),
        "{problems:?}"
    );

    // A bundled provider that claims formats without a compiled descriptor.
    let problems: Vec<_> = validate(RECORDS, PROVIDERS, &[], MATRIX_ROWS)
        .iter()
        .map(ToString::to_string)
        .collect();
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("claims formats but is not compiled")),
        "{problems:?}"
    );
}

#[test]
fn the_report_is_versioned_and_states_every_status_meaning() {
    let report = serde_json::to_value(support_report()).unwrap();
    assert_eq!(report["schema"], SUPPORT_SCHEMA);
    assert_eq!(report["version"], SUPPORT_SCHEMA_VERSION);
    assert_eq!(report["statuses"].as_array().unwrap().len(), 6);
    let zip = report["formats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|format| format["id"] == "zip")
        .unwrap();
    assert_eq!(zip["summary"], "verified");
    assert_eq!(zip["provider"], "zip-rs");
    let gzip = report["formats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|format| format["id"] == "gzip")
        .unwrap();
    assert_eq!(gzip["summary"], "partial");
    assert_eq!(gzip["provider"], "stream-rs");
    let seven = report["formats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|format| format["id"] == "7z")
        .unwrap();
    assert_eq!(seven["summary"], "partial");
    assert_eq!(seven["provider"], "sevenz-rust2");
    assert!(seven.get("pending").is_none());
}

#[test]
fn files_with_the_extension_of_a_listed_format_open() {
    for extension in [
        "zip", "ZIP", "rar", "Rar", "gz", "bz2", "xz", "zst", "lzma", "7z", "7Z", "tar", "tgz",
        "TXZ", "a", "cpio", "cpgz", "xar", "deb", "rpm", "pkg", "cab", "CAB", "iso", "nrg", "cue",
        "mds", "isz",
    ] {
        assert!(opens_extension(extension), "{extension}");
    }
    assert!(opens_extension("W3X"));
    // Planned formats, other names of a format, documents that are ZIP
    // inside, and OBB files, which can hold anything, stay out.
    for extension in [
        "hdr", "bin", "mdf", "docx", "epub", "obb", "rar5", "txt", "",
    ] {
        assert!(!opens_extension(extension), "{extension}");
    }
}

/// Packages, comics and game archives are shown (#1053). The system is told
/// only of those in `PACKAGES`.
#[test]
fn packages_and_shared_names_are_shown_and_not_among_the_extensions_of_a_format() {
    for extension in [
        "xapk", "apks", "apkm", "APK", "aab", "aar", "jar", "war", "ear", "ipa", "cbz", "cbr",
        "cb7", "cbt",
    ] {
        assert!(opens_extension(extension), "{extension}");
        assert!(
            crate::settings::DEFAULT_NOT_ARCHIVES
                .iter()
                .all(|document| !document.eq_ignore_ascii_case(extension)),
            "{extension}"
        );
    }
    let packages = PACKAGES
        .iter()
        .map(|package| (package.format, package.extensions));
    let mut names = BTreeSet::new();
    let shared = (SHARED_EXTENSIONS.iter()).map(|shared| (shared.format, shared.extensions));
    for (id, extensions) in packages.chain(shared) {
        let record = format_record(id).unwrap();
        for extension in extensions {
            assert!(opens_extension(extension), "{extension}");
            assert!(names.insert(*extension), "{extension} is there twice");
            assert!(!record.extensions.contains(extension), "{extension}");
        }
    }
    for package in PACKAGES {
        for extension in package.extensions {
            assert!(
                RECORDS
                    .iter()
                    .all(|record| !record.extensions.contains(extension)),
                "{extension} belongs to a format"
            );
        }
    }
    let json = serde_json::to_value(support_report()).unwrap();
    assert_eq!(json["packages"][0]["id"], "android-packages");
    assert_eq!(
        json["packages"][0]["extensions"],
        serde_json::json!(["apk", "xapk", "apks", "apkm"])
    );
}

/// Only names that no other program normally opens are plain archives, and
/// each of them opens in this build.
#[test]
fn a_name_is_a_plain_archive_or_the_one_of_another_program() {
    for id in PLAIN_FORMATS {
        let record = format_record(id).unwrap_or_else(|| panic!("{id} has a record"));
        for extension in record.extensions {
            assert!(plain_archive_extension(extension), "{extension}");
        }
    }
    for shared in SHARED_EXTENSIONS {
        for extension in shared.extensions {
            // Apple Archive files and the libraries of Android have one name.
            let plain = !shared.owned || *extension == "aar";
            assert_eq!(plain_archive_extension(extension), plain, "{extension}");
        }
    }
    for package in PACKAGES {
        for extension in package.extensions {
            assert!(!plain_archive_extension(extension), "{extension}");
        }
    }
}

#[test]
fn a_volume_is_named_as_its_format_names_it() {
    use crate::archive::{ace, arj, members::volumes::SetName};
    for (format, scheme) in [("arj", &arj::NAMES), ("ace", &ace::NAMES)] {
        let (_, letter) = (VOLUME_LETTERS.iter())
            .find(|(id, _)| *id == format)
            .expect("its volumes open");
        assert_eq!(*letter, scheme.letter, "{format}");
        for digits in 0..100 {
            let extension = format!("{letter}{digits:02}");
            let number = SetName::parse(scheme, &format!("set.{extension}"));
            assert_eq!(
                volume_extension(&extension),
                number.is_some_and(|(_, number)| number > 0),
                "{extension}"
            );
        }
    }
    for other in [
        "a1", "a001", "b01", "e01", "r00", "z01", "001", "100", "a", "",
    ] {
        assert!(!volume_extension(other), "{other}");
    }
    assert!(plain_archive_extension("A01") && plain_archive_extension("c00"));
}

#[test]
fn preview_host_records_are_truthful() {
    let problems: Vec<_> = validate_preview_hosts(PREVIEW_HOSTS, RECORDS)
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(problems, Vec::<String>::new());
    for host in PREVIEW_HOSTS {
        for target in host.targets {
            assert!(
                records::SIX_TARGETS.contains(target),
                "{} names {target}, which is not a release target",
                host.id
            );
        }
    }
    let report = support_report();
    assert_eq!(report.preview_hosts, PREVIEW_HOSTS);
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["preview_hosts"][0]["id"], "quicklook");
    assert_eq!(json["preview_hosts"][1]["source"], "stream");
}

/// The formats a preview host reads that have an extension in `accepted`.
fn read_by_hosts(accepted: &dyn Fn(&str) -> bool) -> Vec<&'static str> {
    RECORDS
        .iter()
        .filter(|record| {
            read_by_preview_hosts(record)
                && record.status(SupportOperation::List).offered()
                && record
                    .extensions
                    .iter()
                    .any(|extension| accepted(extension))
        })
        .map(|record| record.id)
        .collect()
}

/// The records name what the extensions register with the system. File
/// Explorer gets every extension of the formats a host reads (`extensions`
/// in `crates/preview-windows/src/registration.rs`), Quick Look the types
/// in `xtask/src/package/quicklook.rs`.
#[test]
fn preview_host_records_name_the_formats_that_are_registered() {
    let read = |path: &str| std::fs::read_to_string(repository().join(path)).unwrap();
    let source = read("xtask/src/package/quicklook.rs");
    let declared = source
        .split_once("const CONTENT_TYPES")
        .and_then(|(_, rest)| rest.split_once("];"))
        .unwrap()
        .0;
    let types = read("assets/brand/mac-document-types.txt");
    let quick_look: Vec<_> = types
        .lines()
        .filter_map(|line| line.split_once(' '))
        .filter(|(_, id)| declared.contains(&format!("\"{id}\"")))
        .map(|(extension, _)| extension)
        .collect();
    assert!(quick_look.contains(&"zip"));
    let formats = |id| {
        PREVIEW_HOSTS
            .iter()
            .find(|host| host.id == id)
            .unwrap()
            .formats
    };
    assert_eq!(formats("explorer-preview"), read_by_hosts(&|_| true));
    assert_eq!(
        formats("quicklook"),
        read_by_hosts(&|extension| quick_look.contains(&extension))
    );
}

#[test]
fn preview_host_records_that_overclaim_are_rejected() {
    let mut host = PREVIEW_HOSTS[0];
    host.status = SupportStatus::Verified;
    host.formats = &["zip", "no-such-format"];
    let problems: Vec<_> = validate_preview_hosts(&[host, host], RECORDS)
        .iter()
        .map(ToString::to_string)
        .collect();
    for expected in [
        "duplicate preview host record",
        "no-such-format is not a format whose listing ArcForge offers",
        "a verified preview host has no evidence",
    ] {
        assert!(
            problems.iter().any(|problem| problem.contains(expected)),
            "{expected}: {problems:?}"
        );
    }
    let mut planned = PREVIEW_HOSTS[1];
    planned.status = SupportStatus::Planned;
    planned.formats = &["zip"];
    planned.pending = &[];
    let problems: Vec<_> = validate_preview_hosts(&[planned], RECORDS)
        .iter()
        .map(ToString::to_string)
        .collect();
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("not offered lists formats"))
    );
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("names no issue"))
    );
}
