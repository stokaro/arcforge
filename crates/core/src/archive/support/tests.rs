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
    // A run that records evidence for a new set has no record of it yet.
    if std::env::var_os("ARCFORGE_RECORDING_EVIDENCE").is_some() {
        problems.retain(|problem| !problem.contains("has no CI record"));
    }
    assert_eq!(problems, Vec::<String>::new());
}

#[test]
fn every_matrix_row_has_a_record_and_aliases_are_not_formats() {
    assert_eq!(MATRIX_ROWS.len(), 47);
    for row in MATRIX_ROWS {
        assert!(
            RECORDS.iter().any(|record| record.matrix_row == *row),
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
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("a.rs"),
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
    let source = inputs::test_source(&root, "a.rs::real").unwrap();
    assert_eq!(
        source,
        "/// Documented.\n#[test]\nfn real() {\n    helper();\n}"
    );
    assert!(
        inputs::test_source(&root, "a.rs::nested")
            .unwrap()
            .ends_with("    }")
    );
    for (test, problem) in [
        ("a.rs::mentioned", "0 functions"),
        ("a.rs::helper", "not a #[test]"),
        ("a.rs::ignored", "#[ignore]"),
        ("a.rs::missing", "0 functions"),
    ] {
        let error = inputs::test_source(&root, test).unwrap_err();
        assert!(error.contains(problem), "{test}: {error}");
    }
    std::fs::remove_dir_all(&root).unwrap();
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

fn git(arguments: &[&str]) -> Option<String> {
    let output = std::process::Command::new("git")
        .args(arguments)
        .current_dir(repository())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// A recorded revision is a commit of this history, so it cannot be typed
/// in from another branch. A shallow or missing history cannot tell; the
/// full checks in `cargo xtask check` and on main can.
#[test]
fn recorded_revisions_are_ancestors_of_this_checkout() {
    if git(&["rev-parse", "--is-shallow-repository"]).as_deref() != Some("false") {
        eprintln!("no full git history here: revisions not checked");
        return;
    }
    for set in recorded_evidence() {
        let ancestor = std::process::Command::new("git")
            .args(["merge-base", "--is-ancestor", &set.revision, "HEAD"])
            .current_dir(repository())
            .status()
            .unwrap();
        assert!(
            ancestor.success(),
            "evidence {}: {} is not a commit of this history",
            set.id,
            set.revision
        );
    }
}

/// Evidence is about the inputs CI ran. When a named fixture, test or
/// conformance case changes, the record no longer says anything about it:
/// record it again from a passing run (docs/conformance.md). A run that
/// records evidence sets `ARCFORGE_RECORDING_EVIDENCE`, so the stale set
/// does not fail the run that refreshes it.
#[test]
fn recorded_evidence_is_current() {
    let root = repository();
    let mut stale = Vec::new();
    for evidence in inputs::all_evidence() {
        let Some(recorded) = evidence.recorded() else {
            continue;
        };
        let now = inputs::inputs_sha256(evidence, &root).unwrap();
        if now != recorded.inputs_sha256 {
            stale.push(format!(
                "{}: recorded at {} for inputs {}, which are now {now}",
                evidence.id, recorded.revision, recorded.inputs_sha256
            ));
        }
    }
    if std::env::var_os("ARCFORGE_RECORDING_EVIDENCE").is_some() {
        for line in &stale {
            eprintln!("stale evidence, being recorded again: {line}");
        }
        return;
    }
    assert!(
        stale.is_empty(),
        "stale evidence; record it again with scripts/update_support_evidence.py:\n{}",
        stale.join("\n")
    );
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

#[test]
fn format_support_page() {
    let path = repository().join("docs/formats.md");
    let generated = render_markdown();
    if std::env::var_os("ARCFORGE_UPDATE_FORMAT_DOCS").is_some() {
        std::fs::write(&path, &generated).unwrap();
    }
    let committed = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        committed == generated,
        "docs/formats.md is stale; run ARCFORGE_UPDATE_FORMAT_DOCS=1 cargo test -p arcforge-core format_support_page"
    );
}

fn zip_record() -> FormatRecord {
    *format_record("zip").unwrap()
}

fn validate_one(record: FormatRecord) -> Vec<String> {
    let records = [record];
    let descriptors = compiled();
    validate(&records, PROVIDERS, &descriptors, &[record.matrix_row])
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
fn a_missing_optional_helper_is_unavailable_not_unsupported() {
    let helper = ProviderRecord {
        id: "fixture-helper",
        version: "1.0",
        route: ProviderRoute::Worker,
        distribution: Distribution::Optional,
        dependencies: &[Dependency {
            name: "fixture-helper",
            version: "1.0",
            features: &[],
        }],
        targets: records::SIX_TARGETS,
        entry_point: "test",
    };
    let missing =
        helper.availability_with(|_| Some("fixture-helper is not installed".into()), None);
    assert_eq!(
        missing,
        ProviderAvailability::Missing("fixture-helper is not installed".into())
    );
    assert_eq!(
        helper.availability_with(|_| None, None),
        ProviderAvailability::Available
    );
    let operation = OperationRecord {
        operation: SupportOperation::List,
        status: SupportStatus::Experimental,
        provider: Some("fixture-helper"),
        evidence: None,
        pending: &[],
        note: "",
    };
    let (status, reason) = effective_status(&operation, |_| missing.clone());
    assert_eq!(status, SupportStatus::Unavailable);
    assert_eq!(reason.as_deref(), Some("fixture-helper is not installed"));

    // A bundled provider outside its targets is not built, not missing.
    let bundled = PROVIDERS[0];
    assert_eq!(
        bundled.availability_with(|_| None, Some("riscv64gc-unknown-linux-gnu")),
        ProviderAvailability::NotBuilt
    );
    assert_eq!(
        bundled.availability_with(|_| None, Some("aarch64-apple-darwin")),
        ProviderAvailability::Available
    );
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
    assert!(reason.contains("does not support saving"), "{reason}");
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
    assert!(
        reason.contains("not available on this computer: zip-rs is not installed"),
        "{reason}"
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
        ..*format_record("ar").unwrap()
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
    assert_eq!(seven["pending"], serde_json::json!([78]));
}

#[test]
fn files_with_the_extension_of_a_listed_format_open() {
    for extension in [
        "zip", "ZIP", "rar", "Rar", "gz", "bz2", "xz", "zst", "lzma", "7z", "7Z", "tar", "tgz",
        "TXZ",
    ] {
        assert!(opens_extension(extension), "{extension}");
    }
    // Planned formats, other names of a format, and file types that are
    // ZIP inside but are not offered as archives stay out.
    for extension in ["iso", "cab", "docx", "jar", "rar5", "txt", ""] {
        assert!(!opens_extension(extension), "{extension}");
    }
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
