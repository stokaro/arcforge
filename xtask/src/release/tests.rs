use super::*;
use std::io::Write;

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

#[test]
fn failed_native_retry_removes_previous_success_evidence() -> Result<()> {
    let workspace = crate::workspace_root()?;
    let manifest = Manifest::load(&workspace)?;
    let host = crate::package::host_target(&workspace)?;
    let target = manifest.target(&host)?;
    let directory = Directory::new()?;
    let root = directory.0.join("source");
    let dist = directory.0.join("dist");
    fs::create_dir_all(root.join("release"))?;
    fs::create_dir(&dist)?;
    fs::copy(
        workspace.join("rust-toolchain.toml"),
        root.join("rust-toolchain.toml"),
    )?;
    fs::copy(
        workspace.join("release/targets.json"),
        root.join("release/targets.json"),
    )?;
    fs::write(dist.join(target.filename()), b"incomplete bundle")?;
    fs::write(
        dist.join(format!("{}.sha256", target.filename())),
        format!("{}  {}\n", "0".repeat(64), target.filename()),
    )?;
    let evidence = dist.join(target.evidence_filename());
    fs::write(&evidence, b"old successful evidence")?;
    let options = Options {
        target: Some(host),
        directory: Some(dist),
        ..Options::default()
    };
    let error = verify_package(&root, &options).unwrap_err();
    assert!(error.to_string().contains("checksum mismatch"), "{error}");
    assert!(
        !evidence.exists(),
        "failed retry must invalidate earlier success"
    );
    Ok(())
}

fn fixture_root(path: &Path) -> Result<()> {
    fs::create_dir_all(path.join("licenses"))?;
    fs::create_dir_all(path.join("docs"))?;
    for filename in [
        "LICENSE",
        "NOTICE",
        "THIRD_PARTY_NOTICES.md",
        "README.md",
        "licenses/example.txt",
        "docs/example.md",
    ] {
        fs::write(path.join(filename), format!("fixture {filename}\n"))?;
    }
    for target in ["apple", "linux", "windows"] {
        for (source, _) in crate::package::application_icon_files(target) {
            let icon = path.join(source);
            fs::create_dir_all(icon.parent().unwrap())?;
            fs::write(icon, format!("fixture {source}\n"))?;
        }
    }
    Ok(())
}

fn executable(target: &str, path: &Path) -> Vec<u8> {
    let arm = target.starts_with("aarch64");
    let mut bytes = vec![0; 160];
    if target.contains("linux") {
        bytes[..6].copy_from_slice(b"\x7fELF\x02\x01");
        bytes[18..20].copy_from_slice(&(if arm { 183_u16 } else { 62_u16 }).to_le_bytes());
    } else if target.contains("apple") {
        bytes[..4].copy_from_slice(&[0xcf, 0xfa, 0xed, 0xfe]);
        bytes[4..8].copy_from_slice(
            &(if arm {
                0x0100_000c_u32
            } else {
                0x0100_0007_u32
            })
            .to_le_bytes(),
        );
        bytes[16..20].copy_from_slice(&1_u32.to_le_bytes());
        bytes[20..24].copy_from_slice(&24_u32.to_le_bytes());
        bytes[32..36].copy_from_slice(&0x32_u32.to_le_bytes()); // LC_BUILD_VERSION
        bytes[36..40].copy_from_slice(&24_u32.to_le_bytes());
        bytes[40..44].copy_from_slice(&1_u32.to_le_bytes()); // PLATFORM_MACOS
        bytes[48..52].copy_from_slice(&0x001a_0000_u32.to_le_bytes()); // SDK 26.0
    } else {
        bytes[..2].copy_from_slice(b"MZ");
        bytes[60..64].copy_from_slice(&64_u32.to_le_bytes());
        bytes[64..68].copy_from_slice(b"PE\0\0");
        bytes[68..70].copy_from_slice(&(if arm { 0xaa64_u16 } else { 0x8664_u16 }).to_le_bytes());
        bytes[88..90].copy_from_slice(&0x020b_u16.to_le_bytes());
        let subsystem = if path.ends_with("arcforge.exe") {
            2_u16
        } else {
            3_u16
        };
        bytes[156..158].copy_from_slice(&subsystem.to_le_bytes());
    }
    bytes
}

fn bundle_fixture(root: &Path, dist: &Path, target: &Target, build: &Value) -> Result<String> {
    let staging = Directory::new()?;
    for filename in [
        "LICENSE",
        "NOTICE",
        "THIRD_PARTY_NOTICES.md",
        "README.md",
        "licenses/example.txt",
        "docs/example.md",
    ] {
        let destination = staging.0.join(filename);
        fs::create_dir_all(destination.parent().unwrap())?;
        fs::copy(root.join(filename), destination)?;
    }
    for relative in [&target.cli, &target.gui]
        .into_iter()
        .map(String::as_str)
        .chain(target.helpers().iter().copied())
    {
        let destination = staging.0.join(relative);
        fs::create_dir_all(destination.parent().unwrap())?;
        fs::write(&destination, executable(&target.target, &destination))?;
    }
    for library in target.libraries() {
        fs::write(
            staging.0.join(library.file),
            crate::package::library_fixture(
                target.target.starts_with("aarch64"),
                library.exports,
                true,
            ),
        )?;
    }
    fs::write(
        staging.0.join("BUILD-INFO.json"),
        serde_json::to_vec(build)?,
    )?;
    fs::write(staging.0.join("DEPENDENCIES.json"), b"{}")?;
    fs::write(staging.0.join("DEVELOPMENT-BUNDLE.txt"), b"fixture")?;
    for (source, destination) in crate::package::application_icon_files(&target.target) {
        let destination = staging.0.join(destination);
        fs::create_dir_all(destination.parent().unwrap())?;
        fs::copy(root.join(source), destination)?;
    }
    if target.target.contains("apple") {
        let resources = staging.0.join("ArcForge.app/Contents/Resources");
        fs::create_dir_all(resources.join("licenses"))?;
        for filename in [
            "LICENSE",
            "NOTICE",
            "THIRD_PARTY_NOTICES.md",
            "DEPENDENCIES.json",
            "BUILD-INFO.json",
            "licenses/example.txt",
        ] {
            fs::copy(staging.0.join(filename), resources.join(filename))?;
        }
        fs::copy(
            staging.0.join(&target.cli),
            staging.0.join("ArcForge.app/Contents/MacOS/arcforge-cli"),
        )?;
        fs::write(
            staging.0.join("ArcForge.app/Contents/Info.plist"),
            crate::package::macos_bundle_info_plist(),
        )?;
    }
    fs::create_dir_all(dist)?;
    let archive = dist.join(target.filename());
    if target.archive == "zip" {
        crate::package::write_zip(&staging.0, &target.stem(), &archive)?;
    } else {
        crate::package::write_tar(&staging.0, &target.stem(), &archive)?;
    }
    let digest = crate::package::hash_file(&archive)?;
    fs::write(
        dist.join(format!("{}.sha256", target.filename())),
        format!("{digest}  {}\n", target.filename()),
    )?;
    fs::write(
        dist.join(target.evidence_filename()),
        serde_json::to_vec(&evidence_fixture(target, build, &digest))?,
    )?;
    Ok(digest)
}

fn evidence_fixture(target: &Target, build: &Value, digest: &str) -> Value {
    json!({
        "schema_version": 1,
        "evidence_class": EVIDENCE_CLASS,
        "archive": target.filename(),
        "archive_sha256": digest,
        "build": build,
        "host_target": target.target,
        "zip_fixtures": reference_zip_catalog().unwrap(),
        "sevenz_fixture": reference_sevenz_catalog().unwrap(),
        "conformance": conformance_fixture(target, build, digest),
        "checks": smoke_commands(target).iter().map(|(program, arguments)| json!({
            "program": program, "arguments": arguments, "exit_code": 0,
            "empty_path": smoke_uses_empty_path(arguments),
            "reference_zip_variant": reference_zip_variant(arguments),
            "reference_zip_verification": reference_zip_verification(arguments),
            "reference_sevenz_verification": reference_sevenz_verification(arguments),
            "stdout_sha256": "0".repeat(64)
        })).collect::<Vec<_>>()
    })
}

fn conformance_fixture(target: &Target, build: &Value, digest: &str) -> Value {
    let package = json!({
        "schema_version": 1,
        "archive": target.filename(),
        "archive_sha256": digest,
        "build": build,
        "host_target": target.target,
    });
    let split_fixture = reference_zip_catalog().unwrap()["split_zip"].clone();
    let tar_catalog = conformance::tar_fixture_catalog().unwrap();
    let tar_case = |name: &str, capability: &str, checked: bool, rewritable: bool| {
        let (entries, original, renamed) = conformance::tar_fixture(capability);
        let reference = &tar_catalog["uncompressed_layouts"][capability];
        let reference_sha256 = if name.starts_with("tar.") {
            json!(digest)
        } else {
            reference["sha256"].clone()
        };
        json!({
            "capability": capability,
            "preserved_source": true,
            "reference_sha256": reference_sha256,
            "uncompressed_reference": reference,
            "entries": entries,
            "previewed": original,
            "extracted": original,
            "created": original,
            "test": if checked {"verified"} else {"unverified"},
            "truncated_input": "damaged",
            "rename": if rewritable {"verified"} else {"unsupported"},
            "renamed": if rewritable {renamed} else {Value::Null},
        })
    };
    json!({
        "zip": {
            "schema_version": 1,
            "evidence_class": "native-zip-write-conformance",
            "package": package,
            "checks": {
                "classic": "verified",
                "independent_reader": {"name": "Python zipfile", "version": "3.14.10"},
                "portable_cleanup": {"raw_retained_metadata": "verified", "source_archive": "unchanged"},
                "separate": {"late_name_preflight": "verified", "source_inputs": "unchanged"},
                "raw_export": {
                    "operation": "export-entry",
                    "byte_domain": "uncompressed_entry",
                    "empty_path": true,
                    "source_unchanged": true,
                    "source_sha256": digest,
                    "entries": [
                        {"entry_id": 0, "bytes": 9, "crc32_verified": true, "sha256": format!("{:x}", Sha256::digest(b"\xff\x00first\r\n"))},
                        {"entry_id": 1, "bytes": 10, "crc32_verified": true, "sha256": format!("{:x}", Sha256::digest(b"\x80\x00second\r\n"))},
                    ],
                    "rejected": ["source_changed", "destination_exists"],
                },
                "zip64_interop": {
                    "small_replacements": "exact local and central sizes with no unnecessary ZIP64 fields",
                    "retained_locator_shaped_comment": "full ZIP64 footer and comment verified",
                    "signed_and_unsigned_wide_descriptors": {
                        "corruption_refused": ["crc", "compressed-size", "size"],
                        "save_as": "raw headers, descriptor, CRC and payload verified",
                        "in_place": "raw headers, descriptor, CRC and payload verified",
                    },
                },
                "zip64_rewrite_count": {
                    "source_entries": 65536, "zip64_save_as_entries": 65535, "classic_in_place_entries": 65534,
                    "raw_comment_and_extra": "verified",
                },
                "split_zip": {
                    "fixture": split_fixture,
                    "from_every_volume": true,
                    "source_unchanged": true,
                    "preview_and_extract_sha256": split_fixture["entry"]["sha256"],
                    "missing_volume": "missing_sidecar",
                    "invalid_sidecar": "sidecar_denied",
                    "recovered_test": "verified",
                    "duplicate_volume": "broken_archive",
                },
            },
        },
        "7z": {
            "schema_version": 1,
            "evidence_class": "native-sevenz-write-conformance",
            "package": package,
            "created_archive": SMOKE_CREATED_SEVENZ,
            "reader_command": {
                "program": "7z",
                "arguments": ["x", "-so", "-y", SMOKE_CREATED_SEVENZ, SMOKE_SEVENZ_INPUT],
            },
            "checks": {
                "reader_version": "7-Zip 26.06",
                "archive_sha256": digest,
                "member": SMOKE_SEVENZ_INPUT,
                "bytes": SMOKE_CREATE_TEXT.len(),
                "sha256": format!("{:x}", Sha256::digest(SMOKE_CREATE_TEXT.as_bytes())),
            },
            "volume_set": {
                "reference": SMOKE_REFERENCE_SEVENZ,
                "part_lengths": [100, 100, 56],
                "three_volume_listing": "same entries from every part",
                "independent_reader_payload_sha256": format!("{:x}", Sha256::digest(SMOKE_REFERENCE_SEVENZ_ENTRIES[4].2.as_bytes())),
                "missing_middle": "missing_sidecar",
                "refused_sidecar": "sidecar_denied",
                "reassembled_sha256": format!("{:x}", Sha256::digest(decode_smoke_fixture(
                    include_str!("../../../tests/fixtures/7zip-26.06-solid.hex")
                ).unwrap())),
                "unpacked_cli_empty_path": true,
                "source_and_parts_unchanged": true,
            },
        },
        "tar": {
            "schema_version": 1,
            "evidence_class": "native-tar-conformance",
            "package": package,
            "checks": {
                "independent_implementation": "CPython tarfile",
                "empty_cli_path": true,
                "preserved_create_inputs": true,
                "version": "3.14.10",
                "node_version": "v24.16.0",
                "brotli_version": "1.1.0",
                "zstandard_version": "1.5.7",
                "zlib_version": "1.3.1",
                "variants": {
                    "tar": tar_case("tar", "tar-ustar", false, true),
                    "tar.gz": tar_case("tar.gz", "tar-ustar", true, true),
                    "tar.bz2": tar_case("tar.bz2", "tar-ustar", true, true),
                    "tar.xz": tar_case("tar.xz", "tar-ustar", true, true),
                    "tar.zst": tar_case("tar.zst", "tar-ustar", true, true),
                    "tar.lz": tar_case("tar.lz", "tar-ustar", true, true),
                    "tar.br": tar_case("tar.br", "tar-ustar", false, false),
                    "tar.zz": tar_case("tar.zz", "tar-ustar", true, true),
                },
                "extended_headers": {
                    "pax": tar_case("pax", "tar-pax", false, true),
                    "gnu": tar_case("gnu", "tar-gnu", false, true),
                },
            },
        },
    })
}

#[test]
fn release_requires_passing_conformance_reports_for_the_same_package() -> Result<()> {
    let manifest = Manifest::load(&crate::workspace_root()?)?;
    let target = &manifest.targets[0];
    let build = build_info(&manifest, target, Some(COMMIT), false);
    let digest = "a".repeat(64);
    let evidence = evidence_fixture(target, &build, &digest);
    validate_evidence(&evidence, target, &build, &digest)?;
    for (field, replacement) in [
        ("/conformance", json!({})),
        (
            "/conformance/zip/package/archive_sha256",
            json!("b".repeat(64)),
        ),
        (
            "/conformance/tar/package/host_target",
            json!(manifest.targets[1].target),
        ),
        (
            "/conformance/tar/package/build/source_commit",
            json!("b".repeat(40)),
        ),
        (
            "/conformance/zip/checks/split_zip/recovered_test",
            json!("unverified"),
        ),
        (
            "/conformance/zip/checks/raw_export/entries/1/sha256",
            json!("a".repeat(64)),
        ),
        ("/conformance/7z/volume_set", Value::Null),
        ("/conformance/7z/reader_command", Value::Null),
        ("/conformance/tar/checks/node_version", Value::Null),
        (
            "/conformance/tar/checks/variants/tar.gz/uncompressed_reference/sha256",
            json!("b".repeat(64)),
        ),
        (
            "/conformance/tar/checks/extended_headers/pax/uncompressed_reference/bytes",
            json!(10239),
        ),
        (
            "/conformance/tar/checks/variants/tar/reference_sha256",
            json!("b".repeat(64)),
        ),
        (
            "/conformance/tar/checks/variants/tar.gz/entries",
            json!(["unrelated"]),
        ),
        (
            "/conformance/tar/checks/variants/tar.gz/renamed/Field Notes~1Renamed.txt",
            json!("b".repeat(64)),
        ),
        ("/conformance/tar/checks/variants/tar.zz", Value::Null),
        (
            "/conformance/tar/checks/variants/tar.br/rename",
            json!("verified"),
        ),
        (
            "/conformance/tar/checks/extended_headers/gnu/truncated_input",
            json!("unverified"),
        ),
    ] {
        let mut invalid = evidence.clone();
        *invalid.pointer_mut(field).unwrap() = replacement;
        assert!(
            validate_evidence(&invalid, target, &build, &digest).is_err(),
            "accepted an invalid release report at {field}"
        );
    }
    Ok(())
}

#[test]
fn materialized_zip64_release_requires_boundaries_from_every_native_target() -> Result<()> {
    let workspace = crate::workspace_root()?;
    let manifest = Manifest::load(&workspace)?;
    let directory = Directory::new()?;
    let root = directory.0.join("source");
    let dist = directory.0.join("dist");
    fixture_root(&root)?;
    fs::create_dir_all(root.join("release"))?;
    fs::copy(
        workspace.join("release/targets.json"),
        root.join("release/targets.json"),
    )?;
    for target in &manifest.targets {
        let build = build_info(&manifest, target, Some(COMMIT), false);
        bundle_fixture(&root, &dist, target, &build)?;
    }
    let summary_path = directory.0.join("materialized.md");
    let options = Options {
        directory: Some(dist.clone()),
        commit: Some(COMMIT.to_owned()),
        large_zip64: true,
        conformance_summary: Some(summary_path.clone()),
        ..Options::default()
    };
    assert!(
        verify_release(&root, &options)
            .expect_err("the materialized run accepted ordinary smoke evidence")
            .to_string()
            .contains("materialized ZIP64")
    );

    assert!(!summary_path.exists());

    for target in &manifest.targets {
        let path = dist.join(target.evidence_filename());
        let mut evidence: Value = serde_json::from_slice(&fs::read(&path)?)?;
        let checks = &mut evidence["conformance"]["zip"]["checks"];
        checks["zip64_offsets"] = json!({
            "source_archive_bytes": 4_294_967_812u64,
            "created_local_offsets": [0u64, 4_294_967_295u64, 4_294_967_393u64],
            "save_as_local_offsets": [0u64, 4_294_967_295u64, 4_294_967_393u64],
            "in_place_local_offsets": [0u64, 4_294_967_294u64, 4_294_967_392u64],
            "retained_payload_and_raw_metadata": "verified",
            "source_sha256": "a".repeat(64),
            "read_limit_failure": "original bytes preserved and staging removed",
        });
        checks["zip64_count"] = json!({
            "exact_sentinel_entries": 65_535,
            "files": 65_536,
            "entries": 65_537,
            "archive_bytes": 9_699_530,
        });
        fs::write(&path, serde_json::to_vec(&evidence)?)?;
    }
    verify_release(&root, &options)?;
    let summary = fs::read_to_string(&summary_path)?;
    assert!(summary.contains("Materialized ZIP64 offsets past 4 GiB"));
    assert!(!summary.contains("were not required"));
    fs::remove_file(&summary_path)?;

    let target = manifest.targets.last().expect("native targets");
    let path = dist.join(target.evidence_filename());
    let original: Value = serde_json::from_slice(&fs::read(&path)?)?;
    for (field, replacement) in [
        ("zip64_offsets", Value::Null),
        ("zip64_offsets/created_local_offsets/1", json!(65_535)),
        ("zip64_offsets/in_place_local_offsets/2", json!(65_536)),
        ("zip64_offsets/read_limit_failure", json!("unchecked")),
        (
            "zip64_offsets/source_archive_bytes",
            json!(4_294_967_394u64),
        ),
        ("zip64_count/exact_sentinel_entries", json!(65_536)),
        ("zip64_count/archive_bytes", json!(7_471_287)),
    ] {
        let mut invalid = original.clone();
        let pointer = format!("/conformance/zip/checks/{field}");
        *invalid.pointer_mut(&pointer).unwrap() = replacement;
        fs::write(&path, serde_json::to_vec(&invalid)?)?;
        let error = verify_release(&root, &options)
            .expect_err("the materialized run accepted an incorrect boundary")
            .to_string();
        assert!(
            error.contains("materialized ZIP64") && error.contains(&target.target),
            "{error}"
        );
        assert!(!summary_path.exists());
    }

    let mut invalid = original;
    let offsets = &mut invalid["conformance"]["zip"]["checks"]["zip64_offsets"];
    offsets["created_local_offsets"][2] = json!(4_294_967_296u64);
    offsets["save_as_local_offsets"][2] = json!(4_294_967_296u64);
    offsets["in_place_local_offsets"][2] = json!(4_294_967_295u64);
    fs::write(&path, serde_json::to_vec(&invalid)?)?;
    assert!(
        verify_release(&root, &options)
            .expect_err("the post-edit tail must stay above the reserved offset")
            .to_string()
            .contains("materialized ZIP64")
    );
    Ok(())
}

#[test]
fn release_requires_every_asset_and_matching_source_evidence() -> Result<()> {
    let manifest = Manifest::load(&crate::workspace_root()?)?;
    let directory = Directory::new()?;
    let root = directory.0.join("source");
    let dist = directory.0.join("dist");
    fixture_root(&root)?;
    fs::create_dir_all(root.join("release"))?;
    fs::copy(
        crate::workspace_root()?.join("release/targets.json"),
        root.join("release/targets.json"),
    )?;
    for target in &manifest.targets {
        let build = build_info(&manifest, target, Some(COMMIT), false);
        bundle_fixture(&root, &dist, target, &build)?;
    }
    let summary_path = directory.0.join("coverage.md");
    let options = Options {
        directory: Some(dist.clone()),
        commit: Some(COMMIT.to_owned()),
        conformance_summary: Some(summary_path.clone()),
        ..Options::default()
    };
    verify_release(&root, &options)?;
    let summary = fs::read_to_string(&summary_path)?;
    assert!(summary.contains(COMMIT));
    assert!(
        summary.contains("Plain TAR and Brotli-wrapped TAR report payload integrity as unverified")
    );
    assert!(
        summary.contains("optional materialized ZIP64 offset and count checks were not required")
    );
    for target in &manifest.targets {
        let digest = crate::package::hash_file(&dist.join(target.filename()))?;
        assert!(summary.contains(&format!(
            "| `{}` | `{}` | `{digest}` |",
            target.target,
            target.filename()
        )));
    }
    assert!(verify_release(&root, &options).is_err());
    assert_eq!(fs::read_to_string(&summary_path)?, summary);
    fs::remove_file(&summary_path)?;
    let inside_inventory = dist.join("../dist/coverage.md");
    let inside = Options {
        directory: Some(dist.clone()),
        commit: Some(COMMIT.to_owned()),
        conformance_summary: Some(inside_inventory.clone()),
        ..Options::default()
    };
    assert!(
        verify_release(&root, &inside)
            .unwrap_err()
            .to_string()
            .contains("must be outside the release directory")
    );
    assert!(!inside_inventory.exists());
    let signed = Options {
        directory: Some(dist.clone()),
        commit: Some(COMMIT.to_owned()),
        sign_macos: true,
        ..Options::default()
    };
    assert!(
        verify_release(&root, &signed)
            .unwrap_err()
            .to_string()
            .contains("requires Developer ID")
    );
    let target = &manifest.targets[0];
    let evidence_path = dist.join(target.evidence_filename());
    let original = fs::read(&evidence_path)?;
    fs::remove_file(&evidence_path)?;
    assert!(
        verify_release(&root, &options)
            .unwrap_err()
            .to_string()
            .contains("missing")
    );
    assert!(!summary_path.exists());
    fs::write(&evidence_path, &original)?;
    fs::write(dist.join("unexpected.txt"), b"unexpected")?;
    assert!(
        verify_release(&root, &options)
            .unwrap_err()
            .to_string()
            .contains("unexpected")
    );
    fs::remove_file(dist.join("unexpected.txt"))?;
    let mut evidence: Value = serde_json::from_slice(&original)?;
    evidence["archive_sha256"] = json!("0".repeat(64));
    fs::write(&evidence_path, serde_json::to_vec(&evidence)?)?;
    assert!(
        verify_release(&root, &options)
            .unwrap_err()
            .to_string()
            .contains("evidence")
    );
    assert!(!summary_path.exists());
    fs::write(&evidence_path, original)?;
    let other_commit = Options {
        commit: Some("f".repeat(40)),
        ..options
    };
    assert!(
        verify_release(&root, &other_commit)
            .unwrap_err()
            .to_string()
            .contains("metadata mismatch")
    );
    Ok(())
}

#[test]
fn inspection_rejects_tampering_dirty_sources_and_wrong_target() -> Result<()> {
    let manifest = Manifest::load(&crate::workspace_root()?)?;
    let directory = Directory::new()?;
    let root = directory.0.join("source");
    let dist = directory.0.join("dist");
    fixture_root(&root)?;
    let target = &manifest.targets[0];
    let expected = build_info(&manifest, target, Some(COMMIT), false);
    bundle_fixture(&root, &dist, target, &expected)?;
    let (unpacked, _) = inspect_package(&root, &dist, target, &expected)?;
    // The Linux bundle carries the GTK alert helper next to the GUI.
    assert_eq!(target.helpers(), ["arcforge-alert-gtk"]);
    let helper = unpacked.0.join("arcforge-alert-gtk");
    let bytes = fs::read(&helper)?;
    fs::remove_file(&helper)?;
    assert!(verify_bundle_inventory(&root, &unpacked.0, target).is_err());
    fs::write(&helper, bytes)?;
    assert!(verify_bundle_inventory(&root, &unpacked.0, target).is_ok());
    fs::write(unpacked.0.join("unexpected-runtime-file"), b"unexpected")?;
    assert!(verify_bundle_inventory(&root, &unpacked.0, target).is_err());
    fs::OpenOptions::new()
        .append(true)
        .open(dist.join(target.filename()))?
        .write_all(b"tamper")?;
    assert!(
        inspect_package(&root, &dist, target, &expected)
            .err()
            .unwrap()
            .to_string()
            .contains("checksum mismatch")
    );
    let dirty = build_info(&manifest, target, Some(COMMIT), true);
    bundle_fixture(&root, &dist, target, &dirty)?;
    assert!(inspect_package(&root, &dist, target, &expected).is_err());
    let wrong = build_info(&manifest, &manifest.targets[1], Some(COMMIT), false);
    bundle_fixture(&root, &dist, target, &wrong)?;
    assert!(inspect_package(&root, &dist, target, &expected).is_err());
    bundle_fixture(&root, &dist, target, &expected)?;
    fs::write(root.join("LICENSE"), b"changed license")?;
    assert!(inspect_package(&root, &dist, target, &expected).is_err());
    Ok(())
}

#[test]
fn evidence_requires_the_actual_native_command_contract() -> Result<()> {
    let manifest = Manifest::load(&crate::workspace_root()?)?;
    let target = &manifest.targets[0];
    let build = build_info(&manifest, target, Some(COMMIT), false);
    let digest = "a".repeat(64);
    let evidence = evidence_fixture(target, &build, &digest);
    let commands = smoke_commands(target);
    assert_eq!(
        &commands[SMOKE_REFERENCE_SEVENZ_LIST..SMOKE_ZIP64_LIST],
        &[
            (
                target.cli.as_str(),
                vec!["list", "arcforge-smoke-reference.7z", "--json"]
            ),
            (
                target.cli.as_str(),
                vec![
                    "preview",
                    "arcforge-smoke-reference.7z",
                    "--entry",
                    "4",
                    "--json"
                ],
            ),
            (
                target.cli.as_str(),
                vec!["test", "arcforge-smoke-reference.7z", "--json"]
            ),
            (
                target.cli.as_str(),
                vec![
                    "extract",
                    "arcforge-smoke-reference.7z",
                    "--output",
                    "arcforge-smoke-reference-7z-output",
                    "--json",
                ],
            ),
        ]
    );
    validate_evidence(&evidence, target, &build, &digest)?;
    for key in ["host_target", "evidence_class"] {
        let mut invalid = evidence.clone();
        invalid[key] = json!("cross-compiled");
        assert!(validate_evidence(&invalid, target, &build, &digest).is_err());
    }
    let mut incomplete = evidence.clone();
    incomplete["checks"].as_array_mut().unwrap().pop();
    assert!(validate_evidence(&incomplete, target, &build, &digest).is_err());
    for index in SMOKE_SEVENZ_CREATE..=SMOKE_REFERENCE_SEVENZ_EXTRACT {
        let mut inherited_path = evidence.clone();
        inherited_path["checks"][index]["empty_path"] = json!(false);
        assert!(validate_evidence(&inherited_path, target, &build, &digest).is_err());
    }
    assert_eq!(
        &commands[SMOKE_ZIP64_LIST..],
        &[
            (target.cli.as_str(), vec!["list", SMOKE_ZIP64, "--json"]),
            (target.cli.as_str(), vec!["test", SMOKE_ZIP64, "--json"]),
            (
                target.cli.as_str(),
                vec![
                    "extract",
                    SMOKE_ZIP64,
                    "--output",
                    SMOKE_ZIP64_DESTINATION,
                    "--json"
                ]
            ),
        ]
    );
    let mut inherited_path = evidence.clone();
    inherited_path["checks"][SMOKE_ZIP64_LIST]["empty_path"] = json!(false);
    assert!(validate_evidence(&inherited_path, target, &build, &digest).is_err());
    let mut failed = evidence;
    failed["checks"][0]["exit_code"] = json!(1);
    assert!(validate_evidence(&failed, target, &build, &digest).is_err());
    assert!(validate_smoke_output(0, b"wrong version").is_err());
    validate_smoke_output(
        0,
        format!("ArcForge {VERSION} (zip-staged-editing)\n").as_bytes(),
    )?;
    assert!(validate_smoke_output(1, br#"{"kind":"commands","data":[]}"#).is_err());
    let command_rows: Vec<_> = [
        "version",
        "commands",
        "doctor",
        "formats",
        "list",
        "inventory",
        "info",
        "preview",
        "create",
        "extract",
        "export-entry",
        "portable-cleanup",
        "test",
        "update",
        "convert",
        "hash",
        "delete",
        "rename",
        "move",
        "copy",
        "new-folder",
        "comment",
        "export-listing",
        "filename-preview",
        "filename-profile",
        "convert-filenames",
    ]
    .iter()
    .map(|name| {
        json!({
            "name": name,
            "availability": if *name == "convert" { "planned" } else { "implemented" }
        })
    })
    .collect();
    let mut commands = json!({"kind":"commands", "data": command_rows});
    validate_smoke_output(1, &serde_json::to_vec(&commands)?)?;
    for name in [
        "inventory",
        "export-entry",
        "filename-preview",
        "filename-profile",
        "convert-filenames",
        "portable-cleanup",
    ] {
        let mut missing = commands.clone();
        missing["data"]
            .as_array_mut()
            .unwrap()
            .retain(|row| row["name"] != name);
        assert!(validate_smoke_output(1, &serde_json::to_vec(&missing)?).is_err());
        let mut planned = commands.clone();
        let row = planned["data"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|row| row["name"] == name)
            .unwrap();
        row["availability"] = json!("planned");
        assert!(validate_smoke_output(1, &serde_json::to_vec(&planned)?).is_err());
    }
    let mut duplicate = commands.clone();
    duplicate["data"][0] = duplicate["data"][1].clone();
    assert!(validate_smoke_output(1, &serde_json::to_vec(&duplicate)?).is_err());
    let convert = commands["data"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["name"] == "convert")
        .unwrap();
    convert["availability"] = json!("implemented");
    assert!(validate_smoke_output(1, &serde_json::to_vec(&commands)?).is_err());
    assert!(validate_smoke_output(2, br#"{"kind":"doctor","data":{}}"#).is_err());
    assert!(validate_smoke_output(4, br#"{"kind":"list","data":{"entries":[]}}"#).is_err());
    let mut preview = json!({"kind":"preview","data":{"preview":{
        "entry_id":1,"text":"Привет из ZIP.\n","crc32_verified":true
    }}});
    validate_smoke_output(5, &serde_json::to_vec(&preview)?)?;
    preview["data"]["preview"]["crc32_verified"] = json!(false);
    assert!(validate_smoke_output(5, &serde_json::to_vec(&preview)?).is_err());
    preview["data"]["preview"]["crc32_verified"] = json!(true);
    preview["data"]["preview"]["entry_id"] = json!(0);
    validate_smoke_output(8, &serde_json::to_vec(&preview)?)?;
    let mut deletion = json!({"kind":"delete","data":{
        "entries_removed":1,"entries_renamed":0,"entries_retained":1,"bytes_written":100,"retained_crc32_verified":true,
    }});
    validate_smoke_output(7, &serde_json::to_vec(&deletion)?)?;
    deletion["data"]["retained_crc32_verified"] = json!(false);
    assert!(validate_smoke_output(7, &serde_json::to_vec(&deletion)?).is_err());
    let mut rename = json!({"kind":"rename","data":{
        "entries_removed":0,"entries_renamed":1,"entries_retained":2,"bytes_written":120,"retained_crc32_verified":true,
    }});
    validate_smoke_output(9, &serde_json::to_vec(&rename)?)?;
    rename["data"]["entries_renamed"] = json!(0);
    assert!(validate_smoke_output(9, &serde_json::to_vec(&rename)?).is_err());
    let extraction = json!({"kind":"extract","data":{"report":{
        "status":"completed","destination_created":true,"entries_planned":2,
        "completed_entries":[0,1],"files_written":2,"directories_created":1,
        "bytes_written":SMOKE_EXTRACT_BYTES,"incomplete":null,"error":null,
    }}});
    validate_smoke_output(6, &serde_json::to_vec(&extraction)?)?;
    for status in ["failed", "cancelled"] {
        let mut failed = extraction.clone();
        failed["data"]["report"]["status"] = json!(status);
        assert!(validate_smoke_output(6, &serde_json::to_vec(&failed)?).is_err());
    }
    let mut incomplete = extraction;
    incomplete["data"]["report"]["completed_entries"] = json!([0]);
    assert!(validate_smoke_output(6, &serde_json::to_vec(&incomplete)?).is_err());
    assert!(
        validate_smoke_output(
            12,
            br#"{"kind":"test","data":{"report":{"whole_archive":true}}}"#
        )
        .is_err()
    );
    let tested = json!({"kind":"test","data":{"report":{
        "outcome":"verified","whole_archive":true,"verified":2,
        "bytes_verified":SMOKE_EXTRACT_BYTES,
        "entries":[
            {"entry_id":0,"name":"hello.txt","result":"verified","bytes":21},
            {"entry_id":1,"name":"привет.txt","result":"verified","bytes":26}
        ]
    }}});
    validate_smoke_output(12, &serde_json::to_vec(&tested)?)?;
    for (pointer, value) in [
        ("/data/report/outcome", json!("damaged")),
        ("/data/report/entries/1/result", json!("damaged")),
    ] {
        let mut failed = tested.clone();
        *failed.pointer_mut(pointer).unwrap() = value;
        assert!(validate_smoke_output(12, &serde_json::to_vec(&failed)?).is_err());
    }
    let hashed = json!({"kind":"hash","data":{
        "algorithm":"sha256","byte_domain":"uncompressed_entry","matches_expected":true,
        "report":{"entries":[
            {"entry_id":0,"name":"hello.txt","result":"verified","bytes":21,"sha256":SMOKE_SHA256}
        ]}
    }});
    validate_smoke_output(13, &serde_json::to_vec(&hashed)?)?;
    let mut unread = hashed.clone();
    unread["data"]["report"]["entries"][0]["result"] = json!("encrypted");
    assert!(validate_smoke_output(13, &serde_json::to_vec(&unread)?).is_err());
    assert!(
        validate_smoke_output(13, br#"{"kind":"hash","data":{"matches_expected":true}}"#).is_err()
    );
    assert!(validate_smoke_output(14, b"entry_id,path\r\n0,hello.txt\r\n").is_err());
    let mut created = json!({"kind":"create","data":{"report":{
        "format":"zip","files":1,"folders":0,"skipped":0,"bytes_written":134
    }}});
    validate_smoke_output(15, &serde_json::to_vec(&created)?)?;
    created["data"]["report"]["files"] = json!(0);
    assert!(validate_smoke_output(15, &serde_json::to_vec(&created)?).is_err());
    let mut payload = json!({"kind":"preview","data":{"preview":{
        "entry_id":0,"text":SMOKE_CREATE_TEXT,"crc32_verified":true
    }}});
    validate_smoke_output(16, &serde_json::to_vec(&payload)?)?;
    payload["data"]["preview"]["text"] = json!("unexpected input bytes");
    assert!(validate_smoke_output(16, &serde_json::to_vec(&payload)?).is_err());
    Ok(())
}

#[test]
fn signed_macos_inventory_allows_only_the_complete_signature_additions() -> Result<()> {
    let manifest = Manifest::load(&crate::workspace_root()?)?;
    let directory = Directory::new()?;
    let root = directory.0.join("source");
    let dist = directory.0.join("dist");
    fixture_root(&root)?;
    let target = manifest.target("aarch64-apple-darwin")?;
    let expected = build_info(&manifest, target, Some(COMMIT), false);
    bundle_fixture(&root, &dist, target, &expected)?;
    let (unpacked, _) = inspect_package(&root, &dist, target, &expected)?;
    for relative in macos_signing::EXTRA_FILES {
        let path = unpacked.0.join(relative);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, b"fixture")?;
    }
    assert!(verify_bundle_inventory(&root, &unpacked.0, target).is_ok());
    let unexpected = unpacked
        .0
        .join("ArcForge.app/Contents/_CodeSignature/unexpected");
    fs::write(&unexpected, b"must not be allowed by a directory wildcard")?;
    assert!(verify_bundle_inventory(&root, &unpacked.0, target).is_err());
    fs::remove_file(unexpected)?;
    fs::remove_file(unpacked.0.join(macos_signing::EXTRA_FILES[2]))?;
    assert!(verify_bundle_inventory(&root, &unpacked.0, target).is_err());
    Ok(())
}

#[test]
fn packaged_doctor_requires_filename_operations_and_preserves_encryption_limit() -> Result<()> {
    let doctor = json!({"kind":"doctor", "data": {
        "application":{"name":"ArcForge","version":VERSION,"stage":SMOKE_STAGE},
        "ready_for_archive_operations":true,
        "archive_provider_count":5,
        "supported_archive_formats":["zip","zip64","gzip","zlib","bzip2","xz","lzma-alone","zstd",
            "brotli","lzip","compress","rar","7z","tar-ustar","tar-pax","tar-gnu"],
        "providers":[{
            "operations":["list","info","preview","reinterpret_names","convert_filenames","create",
                "extract","delete","rename","copy_entries","new_folder","edit_comment","test","add_files","hash"],
            "extraction_compression":["stored","deflate"],
            "write":true,
            "encrypted_content":false,
        }, {
            "name":"stream-rs",
            "operations":["list","info","preview","create","extract","test","hash"],
            "write":true,
        }, {
            "name":"rars",
            "operations":["list","info","preview","reinterpret_names","create","extract","delete",
                "rename","edit_comment","test","hash"],
            "write":true,
            "encrypted_content":true,
        }, {
            "name":"sevenz-rust2",
            "operations":["list","info","preview","create","extract","test","hash"],
            "extraction_compression":["stored","lzma","lzma2"],
            "write":true,
        }, {
            "name":"tar-rs",
            "operations":["list","info","preview","reinterpret_names","create","extract","delete",
                "rename","test","hash"],
            "write":true,
            "encrypted_content":false,
        }],
    }});
    validate_smoke_output(2, &serde_json::to_vec(&doctor)?)?;
    for operation in ["reinterpret_names", "convert_filenames"] {
        let mut missing = doctor.clone();
        missing["data"]["providers"][0]["operations"]
            .as_array_mut()
            .unwrap()
            .retain(|value| value != operation);
        assert!(validate_smoke_output(2, &serde_json::to_vec(&missing)?).is_err());
    }
    let mut missing_create = doctor.clone();
    missing_create["data"]["providers"][0]["write"] = json!(false);
    assert!(validate_smoke_output(2, &serde_json::to_vec(&missing_create)?).is_err());
    let mut broadened = doctor.clone();
    broadened["data"]["providers"][0]["encrypted_content"] = json!(true);
    assert!(validate_smoke_output(2, &serde_json::to_vec(&broadened)?).is_err());
    // The stream provider takes no edits, and a build without it fails.
    let mut editable = doctor.clone();
    editable["data"]["providers"][1]["operations"]
        .as_array_mut()
        .unwrap()
        .push(json!("delete"));
    assert!(validate_smoke_output(2, &serde_json::to_vec(&editable)?).is_err());
    // A build without the RAR provider, or one whose RAR provider cannot
    // decrypt content, fails.
    let mut without_rar = doctor.clone();
    without_rar["data"]["archive_provider_count"] = json!(2);
    without_rar["data"]["providers"]
        .as_array_mut()
        .unwrap()
        .truncate(2);
    assert!(validate_smoke_output(2, &serde_json::to_vec(&without_rar)?).is_err());
    let mut not_decrypting = doctor.clone();
    not_decrypting["data"]["providers"][2]["encrypted_content"] = json!(false);
    assert!(validate_smoke_output(2, &serde_json::to_vec(&not_decrypting)?).is_err());
    // A build without the TAR provider fails.
    let mut without_tar = doctor.clone();
    without_tar["data"]["archive_provider_count"] = json!(4);
    without_tar["data"]["providers"]
        .as_array_mut()
        .unwrap()
        .truncate(4);
    assert!(validate_smoke_output(2, &serde_json::to_vec(&without_tar)?).is_err());
    let mut zip_only = doctor.clone();
    zip_only["data"]["archive_provider_count"] = json!(1);
    zip_only["data"]["supported_archive_formats"] = json!(["zip", "zip64"]);
    zip_only["data"]["providers"]
        .as_array_mut()
        .unwrap()
        .truncate(1);
    assert!(validate_smoke_output(2, &serde_json::to_vec(&zip_only)?).is_err());
    Ok(())
}

#[test]
fn extraction_smoke_checks_actual_delivered_bytes_and_source_preservation() -> Result<()> {
    let directory = Directory::new()?;
    let catalog = reference_zip_catalog()?;
    let original = b"independent source bytes";
    fs::write(directory.0.join("arcforge-smoke.zip"), original)?;
    assert!(validate_extracted_fixture(&directory.0, original, &catalog).is_err());
    let destination = directory.0.join(SMOKE_EXTRACT_DIRECTORY);
    fs::create_dir_all(destination.join("folder"))?;
    fs::write(destination.join("hello.txt"), b"Hello from ArcForge.\n")?;
    fs::write(destination.join("folder/Привет.txt"), "Привет из ZIP.\n")?;
    validate_extracted_fixture(&directory.0, original, &catalog)?;
    fs::write(destination.join("hello.txt"), b"corrupt")?;
    assert!(validate_extracted_fixture(&directory.0, original, &catalog).is_err());
    fs::write(destination.join("hello.txt"), b"Hello from ArcForge.\n")?;
    fs::write(destination.join("unexpected.txt"), b"unexpected")?;
    assert!(validate_extracted_fixture(&directory.0, original, &catalog).is_err());
    fs::remove_file(destination.join("unexpected.txt"))?;
    fs::write(directory.0.join("arcforge-smoke.zip"), b"changed")?;
    assert!(validate_extracted_fixture(&directory.0, original, &catalog).is_err());
    Ok(())
}

#[test]
fn sevenz_smoke_checks_extracted_bytes_and_source_preservation() -> Result<()> {
    let directory = Directory::new()?;
    let created = b"created 7z fixture bytes";
    let archive = directory.0.join(SMOKE_CREATED_SEVENZ);
    let input = directory.0.join(SMOKE_SEVENZ_INPUT);
    let destination = directory.0.join(SMOKE_SEVENZ_DESTINATION);
    let extracted = destination.join(SMOKE_SEVENZ_INPUT);
    fs::create_dir(&destination)?;
    fs::write(&archive, created)?;
    fs::write(&input, SMOKE_CREATE_TEXT)?;
    fs::write(&extracted, SMOKE_CREATE_TEXT)?;
    validate_sevenz_extraction(&directory.0, created)?;
    fs::write(&extracted, b"wrong bytes")?;
    assert!(validate_sevenz_extraction(&directory.0, created).is_err());
    fs::write(&extracted, SMOKE_CREATE_TEXT)?;
    fs::write(&archive, b"changed")?;
    assert!(validate_sevenz_extraction(&directory.0, created).is_err());
    fs::write(&archive, created)?;
    fs::write(&input, b"changed")?;
    assert!(validate_sevenz_extraction(&directory.0, created).is_err());
    Ok(())
}

#[test]
fn reference_sevenz_smoke_requires_empty_entries_and_an_unchanged_archive() -> Result<()> {
    let directory = Directory::new()?;
    let destination = directory.0.join(SMOKE_REFERENCE_SEVENZ_DESTINATION);
    let source = directory.0.join(SMOKE_REFERENCE_SEVENZ);
    let original =
        decode_smoke_fixture(include_str!("../../../tests/fixtures/7zip-26.06-solid.hex"))?;
    fs::write(&source, &original)?;
    fs::create_dir_all(destination.join("Docs"))?;
    fs::write(
        destination.join("Docs/Guide.txt"),
        b"ArcForge 7z reference fixture\n",
    )?;
    fs::write(
        destination.join("README.txt"),
        b"archive members stay separate\n",
    )?;
    fs::write(destination.join("Blank.txt"), [])?;
    assert!(validate_reference_sevenz_extraction(&directory.0, &original).is_err());
    fs::create_dir(destination.join("Empty"))?;
    validate_reference_sevenz_extraction(&directory.0, &original)?;
    let unexpected = destination.join("Empty/unexpected");
    fs::create_dir(&unexpected)?;
    assert!(validate_reference_sevenz_extraction(&directory.0, &original).is_err());
    fs::remove_dir(unexpected)?;
    fs::remove_file(destination.join("Blank.txt"))?;
    assert!(validate_reference_sevenz_extraction(&directory.0, &original).is_err());
    fs::write(destination.join("Blank.txt"), [])?;
    let mut changed = original.clone();
    changed[0] ^= 1;
    fs::write(source, changed)?;
    assert!(validate_reference_sevenz_extraction(&directory.0, &original).is_err());
    Ok(())
}

#[test]
fn unpack_rejects_zip64_locator_before_allocating_directory() -> Result<()> {
    let directory = Directory::new()?;
    let archive = directory.0.join("locator.zip");
    let mut writer = zip::ZipWriter::new(File::create(&archive)?);
    writer.start_file(
        "bundle/file",
        zip::write::SimpleFileOptions::default()
            .system(zip::System::Unix)
            .compression_method(zip::CompressionMethod::Stored)
            .unix_permissions(0o644),
    )?;
    writer.write_all(b"payload")?;
    writer.finish()?;
    let original = fs::read(&archive)?;
    let position = original
        .windows(4)
        .rposition(|bytes| bytes == b"PK\x05\x06")
        .unwrap();
    let mut invalid = original[..position].to_vec();
    let mut locator = [0; 20];
    locator[..4].copy_from_slice(b"PK\x06\x07");
    locator[16..20].copy_from_slice(&1_u32.to_le_bytes());
    invalid.extend_from_slice(&locator);
    invalid.extend_from_slice(&original[position..]);
    fs::write(&archive, invalid)?;
    assert!(
        unpack::unpack(&archive, "zip", "bundle")
            .err()
            .unwrap()
            .to_string()
            .contains("ZIP directory")
    );
    Ok(())
}

fn zip_name_fixture(path: &Path, names: &[&str]) -> Result<Vec<u8>> {
    let mut writer = zip::ZipWriter::new(File::create(path)?);
    for name in names {
        writer.start_file(
            *name,
            zip::write::SimpleFileOptions::default()
                .system(zip::System::Unix)
                .compression_method(zip::CompressionMethod::Stored)
                .unix_permissions(0o644),
        )?;
        writer.write_all(b"payload")?;
    }
    writer.finish()?;
    Ok(fs::read(path)?)
}

#[test]
fn unpack_rejects_duplicate_raw_zip_names_hidden_by_index() -> Result<()> {
    let directory = Directory::new()?;
    let path = directory.0.join("duplicate.zip");
    let mut bytes = zip_name_fixture(&path, &["bundle/first", "bundle/other"])?;
    let positions: Vec<_> = bytes
        .windows(12)
        .enumerate()
        .filter_map(|(index, bytes)| (bytes == b"bundle/other").then_some(index))
        .collect();
    assert_eq!(positions.len(), 2, "one local and one central filename");
    for index in positions {
        bytes[index..index + 12].copy_from_slice(b"bundle/first");
    }
    fs::write(&path, bytes)?;
    assert!(unpack::unpack(&path, "zip", "bundle").is_err());
    Ok(())
}

#[test]
fn unpack_rejects_disagreement_between_local_and_central_zip_names() -> Result<()> {
    let directory = Directory::new()?;
    let path = directory.0.join("disagreement.zip");
    let mut bytes = zip_name_fixture(&path, &["bundle/first"])?;
    let local = bytes
        .windows(12)
        .position(|bytes| bytes == b"bundle/first")
        .unwrap();
    bytes[local..local + 12].copy_from_slice(b"bundle/other");
    fs::write(&path, bytes)?;
    assert!(unpack::unpack(&path, "zip", "bundle").is_err());
    Ok(())
}

#[test]
fn unpack_preserves_generated_gnu_long_names() -> Result<()> {
    let directory = Directory::new()?;
    let stage = directory.0.join("stage");
    fs::create_dir(&stage)?;
    let name = format!("{}.txt", "long".repeat(30));
    fs::write(stage.join(&name), b"long-name payload")?;
    let path = directory.0.join("long.tar.gz");
    crate::package::write_tar(&stage, "bundle", &path)?;
    let unpacked = unpack::unpack(&path, "tar.gz", "bundle")?;
    assert_eq!(fs::read(unpacked.0.join(name))?, b"long-name payload");
    Ok(())
}

#[test]
fn unpack_rejects_unexpected_pax_metadata() -> Result<()> {
    let directory = Directory::new()?;
    let path = directory.0.join("pax.tar.gz");
    let gzip = flate2::write::GzEncoder::new(File::create(&path)?, flate2::Compression::default());
    let mut writer = tar::Builder::new(gzip);
    let payload = b"16 comment=note\n";
    let mut extension = tar::Header::new_gnu();
    extension.set_path("bundle/metadata")?;
    extension.set_entry_type(tar::EntryType::XHeader);
    extension.set_size(payload.len() as u64);
    extension.set_mode(0o644);
    extension.set_cksum();
    writer.append(&extension, &payload[..])?;
    let mut file = tar::Header::new_gnu();
    file.set_path("bundle/file")?;
    file.set_size(0);
    file.set_mode(0o644);
    file.set_cksum();
    writer.append(&file, std::io::empty())?;
    writer.into_inner()?.finish()?;
    assert!(unpack::unpack(&path, "tar.gz", "bundle").is_err());
    Ok(())
}

#[test]
fn unpack_rejects_paths_links_and_case_collisions() -> Result<()> {
    let directory = Directory::new()?;
    let archive = directory.0.join("test.zip");
    for names in [
        vec!["bundle/../escaped"],
        vec!["/absolute"],
        vec!["bundle/C:/file"],
        vec!["bundle/a\\b"],
        vec!["bundle/NUL.txt"],
        vec!["bundle/name."],
        vec!["bundle/A", "bundle/a"],
    ] {
        let mut writer = zip::ZipWriter::new(File::create(&archive)?);
        for name in names {
            writer.start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .system(zip::System::Unix)
                    .compression_method(zip::CompressionMethod::Stored)
                    .unix_permissions(0o644),
            )?;
            writer.write_all(b"payload")?;
        }
        writer.finish()?;
        assert!(unpack::unpack(&archive, "zip", "bundle").is_err());
    }
    let archive = directory.0.join("test.tar.gz");
    for entry_type in [tar::EntryType::Symlink, tar::EntryType::Link] {
        let gzip =
            flate2::write::GzEncoder::new(File::create(&archive)?, flate2::Compression::default());
        let mut writer = tar::Builder::new(gzip);
        let mut header = tar::Header::new_gnu();
        header.set_path("bundle/link")?;
        header.set_link_name("../../outside")?;
        header.set_entry_type(entry_type);
        header.set_size(0);
        header.set_mode(0o644);
        header.set_cksum();
        writer.append(&header, std::io::empty())?;
        writer.into_inner()?.finish()?;
        assert!(unpack::unpack(&archive, "tar.gz", "bundle").is_err());
    }
    assert!(!directory.0.join("escaped").exists());
    assert!(!directory.0.join("outside").exists());
    Ok(())
}

#[test]
fn sevenz_writer_evidence_is_reserved_for_package_verification() {
    fn parse(arguments: &[&str]) -> Result<crate::Options> {
        crate::parse_options(arguments.iter().map(std::ffi::OsString::from))
    }

    let arguments = ["--sevenz-write-evidence", "sevenz-proof"];
    let options = parse(&arguments).expect("a new output directory is accepted");
    assert!(crate::validate_options("verify-package", &options).is_ok());
    assert!(crate::validate_options("verify-release", &options).is_err());
    assert!(parse(&["--sevenz-write-evidence"]).is_err());
    assert!(parse(&["--sevenz-write-evidence", "--large-zip64"]).is_err());
    assert!(parse(&arguments.repeat(2)).is_err());
}

#[test]
fn sevenz_writer_evidence_checks_the_independent_reader_and_exact_payload() -> Result<()> {
    let version = b"\n7-Zip 26.06 (arm64)\nCodecs:\n";
    let archive = b"archive generated by the unpacked CLI";
    let payload = SMOKE_CREATE_TEXT.as_bytes();
    let checks = sevenz_write_checks(version, payload, archive)?;
    assert_eq!(checks["reader_version"], "7-Zip 26.06 (arm64)");
    assert_eq!(checks["member"], SMOKE_SEVENZ_INPUT);
    assert_eq!(
        checks["archive_sha256"],
        format!("{:x}", Sha256::digest(archive))
    );
    assert_eq!(checks["sha256"], format!("{:x}", Sha256::digest(payload)));
    assert!(sevenz_write_checks(b"ArcForge CLI", payload, archive).is_err());
    assert!(sevenz_write_checks(version, b"wrong bytes", archive).is_err());
    Ok(())
}

#[test]
fn packaged_zip64_rejects_an_unregistered_fixture_and_a_classic_zip_result() -> Result<()> {
    let catalog = reference_zip_catalog()?;
    let fixture = include_str!("../../../tests/fixtures/python-zip64.hex");
    assert_eq!(
        reference_zip_fixture(&catalog, "zip64", fixture)?.len(),
        250
    );
    let different_fixture = include_str!("../../../tests/fixtures/python-zipfile.hex");
    assert!(reference_zip_fixture(&catalog, "zip64", different_fixture).is_err());
    let mut listing = json!({
        "kind": "list",
        "data": {
            "capabilities": {"id": "zip64", "provider": "zip-rs"},
            "entries": [{"id": 0, "name": {"display": "hello.txt"}, "size": 18,
                         "compression_method": 0, "crc32": 0x2295_39d6}]
        }
    });
    validate_zip64_smoke_output(SMOKE_ZIP64_LIST, &listing)?;
    listing["data"]["capabilities"]["id"] = json!("zip");
    assert!(validate_zip64_smoke_output(SMOKE_ZIP64_LIST, &listing).is_err());
    Ok(())
}

#[test]
fn packaged_zip64_rejects_an_extra_empty_directory() -> Result<()> {
    let working = Directory::new()?;
    let catalog = reference_zip_catalog()?;
    let fixture = reference_zip_fixture(
        &catalog,
        "zip64",
        include_str!("../../../tests/fixtures/python-zip64.hex"),
    )?;
    fs::write(working.0.join(SMOKE_ZIP64), &fixture)?;
    let destination = working.0.join(SMOKE_ZIP64_DESTINATION);
    fs::create_dir(&destination)?;
    fs::write(destination.join("hello.txt"), SMOKE_ZIP64_PAYLOAD)?;
    validate_zip64_extraction(&working.0, &fixture, &catalog)?;
    fs::create_dir(destination.join("unexpected"))?;
    assert!(validate_zip64_extraction(&working.0, &fixture, &catalog).is_err());
    Ok(())
}

#[test]
fn native_release_evidence_requires_the_registered_zip_variants_and_operations() -> Result<()> {
    let manifest = Manifest::load(&crate::workspace_root()?)?;
    let target = &manifest.targets[0];
    let build = build_info(&manifest, target, Some(COMMIT), false);
    let digest = "a".repeat(64);
    let evidence = evidence_fixture(target, &build, &digest);
    let catalog = reference_zip_catalog()?;
    let commands = smoke_commands(target);
    validate_reference_zip_operations(&catalog, &commands)?;
    let mut missing_operation = catalog.clone();
    missing_operation["variants"]["zip64"]["operations"]
        .as_object_mut()
        .unwrap()
        .remove("extract");
    assert!(validate_reference_zip_operations(&missing_operation, &commands).is_err());
    let mut inflated_claim = catalog.clone();
    inflated_claim["variants"]["zip64"]["operations"]["list"] = json!("verified-payload");
    assert!(validate_reference_zip_operations(&inflated_claim, &commands).is_err());
    let mut false_provenance = catalog;
    false_provenance["variants"]["zip64"]["fixture"] = json!("tests/fixtures/python-zipfile.hex");
    assert!(validate_reference_zip_operations(&false_provenance, &commands).is_err());
    validate_evidence(&evidence, target, &build, &digest)?;
    let mut wrong_fixture = evidence.clone();
    wrong_fixture["zip_fixtures"]["variants"]["zip64"]["archive_sha256"] = json!("0".repeat(64));
    assert!(validate_evidence(&wrong_fixture, target, &build, &digest).is_err());
    let mut mislabeled_check = evidence.clone();
    mislabeled_check["checks"][SMOKE_ZIP64_LIST]["reference_zip_variant"] = json!("zip");
    assert!(validate_evidence(&mislabeled_check, target, &build, &digest).is_err());
    let mut inflated_check = evidence;
    inflated_check["checks"][SMOKE_ZIP64_LIST]["reference_zip_verification"] =
        json!("verified-payload");
    assert!(validate_evidence(&inflated_check, target, &build, &digest).is_err());
    Ok(())
}

#[test]
fn native_release_evidence_requires_the_registered_sevenz_fixture_and_levels() -> Result<()> {
    let manifest = Manifest::load(&crate::workspace_root()?)?;
    let target = &manifest.targets[0];
    let build = build_info(&manifest, target, Some(COMMIT), false);
    let digest = "a".repeat(64);
    let evidence = evidence_fixture(target, &build, &digest);
    validate_evidence(&evidence, target, &build, &digest)?;

    let catalog = reference_sevenz_catalog()?;
    validate_reference_sevenz_catalog(&catalog, &smoke_commands(target))?;
    reference_sevenz_bytes(&catalog)?;
    let mut missing_producer = catalog.clone();
    missing_producer.as_object_mut().unwrap().remove("producer");
    assert!(validate_reference_sevenz_provenance(&missing_producer).is_err());
    let mut wrong_command = catalog.clone();
    let flags = wrong_command["producer"]["arguments"]
        .as_array_mut()
        .unwrap();
    *flags.iter_mut().find(|arg| *arg == "-ms=on").unwrap() = json!("-ms=off");
    assert!(validate_reference_sevenz_provenance(&wrong_command).is_err());
    let mut wrong_payload = catalog.clone();
    wrong_payload["entries"][4]["sha256"] = json!("f".repeat(64));
    assert!(validate_reference_sevenz_catalog(&wrong_payload, &smoke_commands(target)).is_err());

    let mut inflated = evidence.clone();
    inflated["checks"][SMOKE_REFERENCE_SEVENZ_LIST]["reference_sevenz_verification"] =
        json!("verified-payload");
    assert!(
        validate_evidence(&inflated, target, &build, &digest).is_err(),
        "listing cannot claim that any payload was checked"
    );
    let mut unregistered = evidence;
    unregistered["sevenz_fixture"]["archive_sha256"] = json!("0".repeat(64));
    assert!(reference_sevenz_bytes(&unregistered["sevenz_fixture"]).is_err());
    assert!(
        validate_evidence(&unregistered, target, &build, &digest).is_err(),
        "an unregistered 7z archive cannot supply reference fixture evidence"
    );
    Ok(())
}
