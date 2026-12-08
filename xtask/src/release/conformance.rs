//! Conformance recorded by the independently checked native package runs.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{
    SMOKE_CREATE_TEXT, SMOKE_CREATED_SEVENZ, SMOKE_REFERENCE_SEVENZ,
    SMOKE_REFERENCE_SEVENZ_ENTRIES, SMOKE_SEVENZ_INPUT, Target, reference_sevenz_bytes,
    reference_sevenz_catalog,
};
use crate::Result;

pub(super) const ZIP_CLASS: &str = "native-zip-write-conformance";
pub(super) const SEVENZ_CLASS: &str = "native-sevenz-write-conformance";
pub(super) const TAR_CLASS: &str = "native-tar-conformance";

pub(super) fn package_identity(target: &Target, build: &Value, digest: &str) -> Value {
    json!({
        "schema_version": 1,
        "archive": target.filename(),
        "archive_sha256": digest,
        "build": build,
        "host_target": target.target,
    })
}

pub(super) fn validate(reports: &Value, package: &Value, zip_fixtures: &Value) -> Result<()> {
    for (name, class) in [("zip", ZIP_CLASS), ("7z", SEVENZ_CLASS), ("tar", TAR_CLASS)] {
        let report = &reports[name];
        if report["schema_version"] != 1
            || report["evidence_class"] != class
            || &report["package"] != package
        {
            return Err(format!("missing or mismatched {name} conformance report").into());
        }
    }

    validate_zip(&reports["zip"]["checks"], &zip_fixtures["split_zip"])?;
    validate_sevenz(&reports["7z"])?;
    validate_tar(&reports["tar"]["checks"])
}

pub(super) fn summary_path(path: &Path, dist: &Path) -> Result<PathBuf> {
    let path = std::path::absolute(path)?;
    let name = path
        .file_name()
        .ok_or("the conformance summary requires a file name")?;
    let parent = fs::canonicalize(
        path.parent()
            .ok_or("the conformance summary requires a parent directory")?,
    )?;
    if parent.starts_with(fs::canonicalize(dist)?) {
        return Err("the conformance summary must be outside the release directory".into());
    }
    Ok(parent.join(name))
}

/// Render the claims shared by the exact bundles that passed the release gate.
pub(super) fn write_summary(
    path: &Path,
    commit: &str,
    packages: &[(&Target, String)],
    large_zip64: bool,
) -> Result<()> {
    let mut report = format!(
        "# Packaged archive conformance\n\nSource `{commit}`\n\n| Target | Package | SHA-256 |\n| --- | --- | --- |\n"
    );
    for (target, digest) in packages {
        writeln!(
            report,
            "| `{}` | `{}` | `{digest}` |",
            target.target,
            target.filename()
        )?;
    }
    report.push_str(
        "\n## Checks passed on every listed target\n\n\
         - ZIP and ZIP64 structure from listing, with payload checks in Test and Extract. ZIP also covers byte-exact same-name exports and staged creation and rewriting. Split ZIP opens from every volume and resumes when the original missing volume is supplied.\n\
         - Solid LZMA2 7z reference. Listing checks structure. Preview, test, and extraction check member payloads. An independent 7-Zip reader checks the package's created archive.\n\
         - USTAR in plain TAR and seven compressed variants. Plain PAX and GNU cases exercise long Unicode names. Independent readers check written and rewritten payloads.\n",
    );
    if large_zip64 {
        report.push_str("- Materialized ZIP64 offsets past 4 GiB, the exact 65,535-entry boundary, and preservation after a read-budget refusal.\n");
    }
    report.push_str(
        "\n## Coverage limits\n\n\
         - Plain TAR and Brotli-wrapped TAR report payload integrity as unverified. Preview and extraction compare payload bytes against the reference in both cases.\n\
         - Brotli-wrapped TAR refuses Rename.\n",
    );
    if !large_zip64 {
        report.push_str("- The optional materialized ZIP64 offset and count checks were not required for this report.\n");
    }
    let mut file = File::create_new(path)?;
    let written = file
        .write_all(report.as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = written {
        if let Err(cleanup) = fs::remove_file(path) {
            return Err(format!(
                "could not write the conformance summary: {error}; cleanup failed: {cleanup}"
            )
            .into());
        }
        return Err(error.into());
    }
    Ok(())
}

fn is_sha256(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|text| text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

fn validate_zip(checks: &Value, split_fixture: &Value) -> Result<()> {
    if checks["classic"] != "verified"
        || checks["independent_reader"]["name"] != "Python zipfile"
        || checks["independent_reader"]["version"]
            .as_str()
            .is_none_or(str::is_empty)
        || checks["portable_cleanup"]["raw_retained_metadata"] != "verified"
        || checks["portable_cleanup"]["source_archive"] != "unchanged"
        || checks["separate"]["late_name_preflight"] != "verified"
        || checks["separate"]["source_inputs"] != "unchanged"
    {
        return Err("incomplete classic ZIP conformance".into());
    }
    let raw = &checks["raw_export"];
    let expected_exports = [b"\xff\x00first\r\n".as_slice(), b"\x80\x00second\r\n"]
        .into_iter()
        .enumerate()
        .map(|(entry_id, bytes)| {
            json!({
                "entry_id": entry_id,
                "bytes": bytes.len(),
                "crc32_verified": true,
                "sha256": format!("{:x}", Sha256::digest(bytes)),
            })
        })
        .collect::<Vec<_>>();
    if raw["operation"] != "export-entry"
        || raw["byte_domain"] != "uncompressed_entry"
        || raw["empty_path"] != true
        || raw["source_unchanged"] != true
        || !is_sha256(&raw["source_sha256"])
        || raw["entries"] != json!(expected_exports)
        || raw["rejected"] != json!(["source_changed", "destination_exists"])
    {
        return Err("incomplete byte-exact ZIP export conformance".into());
    }

    let zip64 = &checks["zip64_interop"];
    let wide = &zip64["signed_and_unsigned_wide_descriptors"];
    let count = &checks["zip64_rewrite_count"];
    if wide["corruption_refused"] != json!(["crc", "compressed-size", "size"])
        || wide["save_as"] != "raw headers, descriptor, CRC and payload verified"
        || wide["in_place"] != "raw headers, descriptor, CRC and payload verified"
        || zip64["small_replacements"]
            != "exact local and central sizes with no unnecessary ZIP64 fields"
        || zip64["retained_locator_shaped_comment"] != "full ZIP64 footer and comment verified"
        || count["source_entries"] != 65_536
        || count["zip64_save_as_entries"] != 65_535
        || count["classic_in_place_entries"] != 65_534
        || count["raw_comment_and_extra"] != "verified"
    {
        return Err("incomplete ZIP64 rewrite conformance".into());
    }

    let split = &checks["split_zip"];
    if &split["fixture"] != split_fixture
        || split["preview_and_extract_sha256"] != split_fixture["entry"]["sha256"]
        || split["from_every_volume"] != true
        || split["source_unchanged"] != true
        || split["missing_volume"] != "missing_sidecar"
        || split["invalid_sidecar"] != "sidecar_denied"
        || split["duplicate_volume"] != "broken_archive"
        || split["recovered_test"] != "verified"
    {
        return Err("incomplete split ZIP conformance".into());
    }
    Ok(())
}

pub(super) fn validate_materialized_zip64(checks: &Value, required: bool) -> Result<()> {
    if !required && checks.get("zip64_offsets").is_none() && checks.get("zip64_count").is_none() {
        return Ok(());
    }

    let offsets = &checks["zip64_offsets"];
    let created: [u64; 3] = serde_json::from_value(offsets["created_local_offsets"].clone())
        .map_err(|_| "missing or invalid materialized ZIP64 offsets")?;
    let sentinel = u64::from(u32::MAX);
    const LOCAL_HEADER_BYTES: u64 = 30;
    const CENTRAL_HEADER_BYTES: u64 = 46;
    const ZIP64_FOOTER_BYTES: u64 = 56 + 20 + 22;
    // The creation fixture has three central records and ends with c-tail.txt.
    // These are lower bounds before extra fields and descriptors.
    const MINIMUM_TAIL: u64 = LOCAL_HEADER_BYTES
        + "c-tail.txt".len() as u64
        + b"Entry after the reserved offset\n".len() as u64
        + 3 * CENTRAL_HEADER_BYTES
        + "a-large.binb-boundary.txtc-tail.txt".len() as u64
        + ZIP64_FOOTER_BYTES;
    if created[0] != 0
        || created[1] != sentinel
        || created[2] <= sentinel + 1
        || offsets["source_archive_bytes"]
            .as_u64()
            .and_then(|size| size.checked_sub(created[2]))
            .is_none_or(|tail_bytes| tail_bytes < MINIMUM_TAIL)
        || offsets["save_as_local_offsets"] != json!(created)
        || offsets["in_place_local_offsets"] != json!([0, sentinel - 1, created[2] - 1])
        || offsets["retained_payload_and_raw_metadata"] != "verified"
        || offsets["read_limit_failure"] != "original bytes preserved and staging removed"
        || !is_sha256(&offsets["source_sha256"])
    {
        return Err("invalid materialized ZIP64 offset or source-preservation evidence".into());
    }

    let count = &checks["zip64_count"];
    const RECORD_HEADERS_BYTES: u64 = LOCAL_HEADER_BYTES + CENTRAL_HEADER_BYTES;
    const MINIMUM_COUNT_ARCHIVE: u64 = 65_536
        * (RECORD_HEADERS_BYTES + 2 * "many/item-00000.txt".len() as u64)
        + RECORD_HEADERS_BYTES
        + 2 * "many/".len() as u64
        + ZIP64_FOOTER_BYTES;
    if count["exact_sentinel_entries"] != 65_535
        || count["files"] != 65_536
        || count["entries"] != 65_537
        || count["archive_bytes"]
            .as_u64()
            .is_none_or(|size| size < MINIMUM_COUNT_ARCHIVE)
    {
        return Err("missing or invalid materialized ZIP64 entry-count evidence".into());
    }
    Ok(())
}

fn validate_sevenz(report: &Value) -> Result<()> {
    let checks = &report["checks"];
    let reader = &report["reader_command"];
    if reader["program"].as_str().is_none_or(str::is_empty)
        || reader["arguments"]
            != json!(["x", "-so", "-y", SMOKE_CREATED_SEVENZ, SMOKE_SEVENZ_INPUT])
        || report["created_archive"] != SMOKE_CREATED_SEVENZ
        || checks["reader_version"]
            .as_str()
            .is_none_or(|version| !version.starts_with("7-Zip "))
        || checks["member"] != SMOKE_SEVENZ_INPUT
        || checks["bytes"] != SMOKE_CREATE_TEXT.len()
        || checks["sha256"] != format!("{:x}", Sha256::digest(SMOKE_CREATE_TEXT.as_bytes()))
        || !is_sha256(&checks["archive_sha256"])
    {
        return Err("incomplete independently read 7z creation conformance".into());
    }

    let volume = &report["volume_set"];
    let fixture = reference_sevenz_bytes(&reference_sevenz_catalog()?)?;
    let payload = SMOKE_REFERENCE_SEVENZ_ENTRIES[4].2.as_bytes();
    if volume["reference"] != SMOKE_REFERENCE_SEVENZ
        || volume["part_lengths"] != json!([100, 100, 56])
        || volume["three_volume_listing"] != "same entries from every part"
        || volume["independent_reader_payload_sha256"] != format!("{:x}", Sha256::digest(payload))
        || volume["reassembled_sha256"] != format!("{:x}", Sha256::digest(fixture))
        || volume["missing_middle"] != "missing_sidecar"
        || volume["refused_sidecar"] != "sidecar_denied"
        || volume["unpacked_cli_empty_path"] != true
        || volume["source_and_parts_unchanged"] != true
    {
        return Err("incomplete numbered 7z volume conformance".into());
    }
    Ok(())
}

pub(super) fn tar_fixture_catalog() -> Result<Value> {
    let catalog: Value = serde_json::from_str(include_str!("../../../release/tar-fixtures.json"))?;
    if catalog["schema_version"] != 1
        || catalog["provider"] != "tar"
        || catalog["producer"]["name"] != "CPython tarfile"
        || catalog["producer"]["generator"] != "scripts/verify_tar_bundle.py"
        || catalog["producer"]["recorded_version"]
            .as_str()
            .is_none_or(str::is_empty)
    {
        return Err("invalid TAR fixture catalog".into());
    }
    Ok(catalog)
}

pub(super) fn validate_tar(checks: &Value) -> Result<()> {
    let catalog = tar_fixture_catalog()?;
    let layouts = &catalog["uncompressed_layouts"];
    let version_keys = [
        "version",
        "node_version",
        "brotli_version",
        "zstandard_version",
        "zlib_version",
    ];
    if checks["independent_implementation"] != "CPython tarfile"
        || checks["empty_cli_path"] != true
        || checks["preserved_create_inputs"] != true
        || version_keys
            .iter()
            .any(|key| checks[*key].as_str().is_none_or(str::is_empty))
    {
        return Err("incomplete native TAR conformance".into());
    }
    for variant in [
        "tar", "tar.gz", "tar.bz2", "tar.xz", "tar.zst", "tar.lz", "tar.br", "tar.zz",
    ] {
        let tested = if matches!(variant, "tar" | "tar.br") {
            "unverified"
        } else {
            "verified"
        };
        validate_tar_case(
            &checks["variants"][variant],
            variant,
            "tar-ustar",
            &layouts["tar-ustar"],
            tested,
            variant != "tar.br",
        )?;
    }
    for (layout, capability) in [("pax", "tar-pax"), ("gnu", "tar-gnu")] {
        validate_tar_case(
            &checks["extended_headers"][layout],
            layout,
            capability,
            &layouts[capability],
            "unverified",
            true,
        )?;
    }
    Ok(())
}

// The independently generated inputs in scripts/verify_tar_bundle.py use
// fixed payloads. Wrapper digests may vary by encoder and host.
pub(super) fn tar_fixture(capability: &str) -> (Vec<String>, Value, Value) {
    let report_path = "Field Notes/Report.txt";
    let mut files = BTreeMap::from([
        (
            report_path.to_owned(),
            format!("{:x}", Sha256::digest(b"ArcForge synthetic TAR payload.\n")),
        ),
        (
            "Field Notes/Sample.bin".to_owned(),
            format!("{:x}", Sha256::digest((0..=u8::MAX).collect::<Vec<_>>())),
        ),
    ]);
    let rename_source = if capability == "tar-ustar" {
        report_path.to_owned()
    } else {
        let path = format!("Field Notes/{}étude.txt", "Résumé données ".repeat(7));
        files.insert(
            path.clone(),
            format!(
                "{:x}",
                Sha256::digest("Extended header résumé.\n".as_bytes())
            ),
        );
        path
    };
    let entries = ["Field Notes".to_owned(), "Field Notes/Empty".to_owned()]
        .into_iter()
        .chain(files.keys().cloned())
        .collect();
    let original = json!(files);
    let payload = files
        .remove(&rename_source)
        .expect("fixture contains its rename source");
    files.insert("Field Notes/Renamed.txt".to_owned(), payload);
    (entries, original, json!(files))
}

fn validate_tar_case(
    case: &Value,
    name: &str,
    capability: &str,
    reference: &Value,
    test: &str,
    rewritable: bool,
) -> Result<()> {
    let uncompressed = !name.starts_with("tar.");
    if reference["bytes"].as_u64().is_none_or(|bytes| bytes == 0)
        || !is_sha256(&reference["sha256"])
        || &case["uncompressed_reference"] != reference
        || uncompressed && case["reference_sha256"] != reference["sha256"]
    {
        return Err(format!("wrong TAR reference fixture for {name}").into());
    }
    let (entries, original, rewritten) = tar_fixture(capability);
    if case["capability"] != capability
        || case["preserved_source"] != true
        || !is_sha256(&case["reference_sha256"])
        || case["entries"] != json!(entries)
        || case["previewed"] != original
        || case["extracted"] != original
        || case["created"] != original
        || case["test"] != test
        || case["truncated_input"] != "damaged"
    {
        return Err(format!("incomplete TAR conformance for {name}").into());
    }

    let rename_valid = if rewritable {
        case["rename"] == "verified" && case["renamed"] == rewritten
    } else {
        case["rename"] == "unsupported" && case.get("renamed").is_some_and(Value::is_null)
    };
    if !rename_valid {
        return Err(format!("incomplete TAR rename conformance for {name}").into());
    }
    Ok(())
}
