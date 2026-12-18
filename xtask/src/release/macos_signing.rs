//! Evidence for Developer ID distribution, independent of the native smoke record.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

use crate::Result;

pub(crate) const REPORT: &str = "MACOS-SIGNING.json";
pub(crate) const EXTRA_FILES: [&str; 3] = [
    REPORT,
    "ArcForge.app/Contents/_CodeSignature/CodeResources",
    "ArcForge.app/Contents/CodeResources",
];
const HASHED_FILES: [&str; 7] = [
    "ArcForge.app/Contents/MacOS/arcforge",
    "ArcForge.app/Contents/MacOS/arcforge-cli",
    "arcforge-cli",
    "ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex/Contents/MacOS/arcforge-quicklook",
    "ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex/Contents/_CodeSignature/CodeResources",
    "ArcForge.app/Contents/_CodeSignature/CodeResources",
    "ArcForge.app/Contents/CodeResources",
];
/// The bundles that a variant may leave out. The report hashes the executable
/// and the signature of each one the package holds, as
/// `scripts/macos_sign.py` writes it.
const OPTIONAL_HASHED: [(&str, [&str; 2]); 3] = [
    (
        "ArcForge.app/Contents/PlugIns/ArcForgeSpotlight.mdimporter",
        [
            "ArcForge.app/Contents/PlugIns/ArcForgeSpotlight.mdimporter/Contents/MacOS/ArcForgeSpotlight",
            "ArcForge.app/Contents/PlugIns/ArcForgeSpotlight.mdimporter/Contents/_CodeSignature/CodeResources",
        ],
    ),
    (
        "ArcForge.app/Contents/PlugIns/ArcForgeShare.appex",
        [
            "ArcForge.app/Contents/PlugIns/ArcForgeShare.appex/Contents/MacOS/arcforge-share",
            "ArcForge.app/Contents/PlugIns/ArcForgeShare.appex/Contents/_CodeSignature/CodeResources",
        ],
    ),
    (
        "ArcForge.app/Contents/Extensions/ArcForgeShortcuts.appex",
        [
            "ArcForge.app/Contents/Extensions/ArcForgeShortcuts.appex/Contents/MacOS/arcforge-shortcuts",
            "ArcForge.app/Contents/Extensions/ArcForgeShortcuts.appex/Contents/_CodeSignature/CodeResources",
        ],
    ),
];

/// The files whose hashes the report of the package in `staging` holds.
fn hashed_files(staging: &Path) -> Result<Vec<&'static str>> {
    let mut names = HASHED_FILES.to_vec();
    for (bundle, files) in OPTIONAL_HASHED {
        if staging.join(bundle).try_exists()? {
            names.extend(files);
        }
    }
    Ok(names)
}

pub(crate) fn sign(root: &Path, staging: &Path) -> Result<()> {
    if !cfg!(target_os = "macos") {
        return Err("--sign-macos requires a native macOS host".into());
    }
    crate::run(
        Command::new("python3")
            .current_dir(root)
            .arg("-B")
            .arg(root.join("scripts/macos_sign.py"))
            .arg("sign")
            .arg(staging),
    )
}

pub(crate) fn native_verify(root: &Path, staging: &Path) -> Result<()> {
    crate::run(
        Command::new("python3")
            .current_dir(root)
            .arg("-B")
            .arg(root.join("scripts/macos_sign.py"))
            .arg("verify")
            .arg(staging),
    )
}

/// This checks trusted CI evidence and payload binding, not Apple's cryptography.
/// Native verification additionally invokes codesign, stapler and Gatekeeper.
pub(crate) fn validate(staging: &Path, expected_build: &Value) -> Result<bool> {
    let path = staging.join(REPORT);
    if !path.try_exists()? {
        return Ok(false);
    }
    let report: Value = serde_json::from_slice(&super::unpack::read_small(&path, 64 * 1024)?)?;
    if report["schema_version"] != 1
        || report["team_id"] != "G663WAP3L2"
        || report["build"] != *expected_build
        || report["status"] != "Accepted"
        || report["stapled"] != true
        || !valid_submission_id(report["submission_id"].as_str().unwrap_or(""))
    {
        return Err("invalid macOS signing or notarization evidence".into());
    }
    let hashes = report["sha256"]
        .as_object()
        .ok_or("macOS signing evidence has no payload hashes")?;
    let names = hashed_files(staging)?;
    let expected: BTreeSet<_> = names.iter().copied().collect();
    let actual: BTreeSet<_> = hashes.keys().map(String::as_str).collect();
    if expected != actual {
        return Err("macOS signing evidence has an unexpected payload inventory".into());
    }
    for name in names {
        super::unpack::regular_file(&staging.join(name))?;
        if hashes[name] != crate::package::hash_file(&staging.join(name))? {
            return Err(format!("signed macOS payload changed: {name}").into());
        }
    }
    Ok(true)
}

fn valid_submission_id(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn signing_evidence_requires_accepted_result_and_exact_unchanged_payloads() -> Result<()> {
        let directory = crate::release::unpack::Directory::new()?;
        let build = serde_json::json!({"source_commit": "a".repeat(40), "source_dirty": false});
        assert!(!validate(&directory.0, &build)?);
        let mut hashes = serde_json::Map::new();
        for name in HASHED_FILES {
            let path = directory.0.join(name);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(&path, name)?;
            hashes.insert(name.to_owned(), crate::package::hash_file(&path)?.into());
        }
        let mut report = serde_json::json!({
            "schema_version": 1,
            "team_id": "G663WAP3L2",
            "build": build,
            "submission_id": "5e1fc3a3-37d1-4cc7-989f-098ae0257b71",
            "status": "Accepted",
            "stapled": true,
            "sha256": hashes,
        });
        let report_path = directory.0.join(REPORT);
        fs::write(&report_path, serde_json::to_vec(&report)?)?;
        assert!(validate(&directory.0, &build)?);
        for (field, invalid) in [
            ("status", Value::from("In Progress")),
            ("team_id", Value::from("OTHERTEAM")),
            ("submission_id", Value::from("not-an-apple-submission")),
            ("stapled", Value::from(false)),
            (
                "build",
                serde_json::json!({"source_commit": "b".repeat(40)}),
            ),
        ] {
            let saved = report[field].clone();
            report[field] = invalid;
            fs::write(&report_path, serde_json::to_vec(&report)?)?;
            assert!(validate(&directory.0, &build).is_err(), "accepted {field}");
            report[field] = saved;
        }
        fs::write(&report_path, serde_json::to_vec(&report)?)?;
        fs::write(directory.0.join(HASHED_FILES[0]), b"changed after signing")?;
        assert!(validate(&directory.0, &build).is_err());
        fs::remove_file(directory.0.join(HASHED_FILES[4]))?;
        assert!(validate(&directory.0, &build).is_err());
        Ok(())
    }

    /// A package with the Share extension and the Spotlight importer needs
    /// their hashes in the report, and a swapped executable is refused.
    #[test]
    fn signing_evidence_covers_the_share_extension_and_the_importer() -> Result<()> {
        let directory = crate::release::unpack::Directory::new()?;
        let build = serde_json::json!({"source_commit": "a".repeat(40), "source_dirty": false});
        let mut hashes = serde_json::Map::new();
        let optional = OPTIONAL_HASHED.iter().flat_map(|(_, files)| files);
        for name in HASHED_FILES.iter().chain(optional) {
            let path = directory.0.join(name);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(&path, name)?;
            hashes.insert((*name).to_owned(), crate::package::hash_file(&path)?.into());
        }
        let mut report = serde_json::json!({
            "schema_version": 1,
            "team_id": "G663WAP3L2",
            "build": build,
            "submission_id": "5e1fc3a3-37d1-4cc7-989f-098ae0257b71",
            "status": "Accepted",
            "stapled": true,
            "sha256": hashes,
        });
        let report_path = directory.0.join(REPORT);
        fs::write(&report_path, serde_json::to_vec(&report)?)?;
        assert!(validate(&directory.0, &build)?);

        let share = OPTIONAL_HASHED[1].1[0];
        fs::write(directory.0.join(share), b"swapped after notarization")?;
        assert!(validate(&directory.0, &build).is_err());
        // A report without the extension does not cover a package with it.
        report["sha256"].as_object_mut().unwrap().remove(share);
        fs::write(&report_path, serde_json::to_vec(&report)?)?;
        assert!(validate(&directory.0, &build).is_err());
        Ok(())
    }
}
