//! Lifecycle evidence for the Windows installer (#59): `verify-msi` builds
//! the test packages from the delivered bundle, runs
//! `scripts/check_windows_msi.ps1` on a disposable native machine, and
//! writes `<msi>.evidence.json`, which `verify-release` checks.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use super::unpack::read_small;
use super::{Manifest, Target, build_info, inspect_package, remove_if_present, source_state};
use crate::package::msi::{self, Variant};
use crate::{Options, Result};

pub(crate) const EVIDENCE_CLASS: &str = "windows-msi-lifecycle";

/// Checks every release MSI must pass on its own architecture.
pub(crate) const REQUIRED: &[&str] = &[
    "package-contents",
    "competing-default-handler",
    "portable-copy-registers-nothing",
    "failed-install-rollback",
    "shortcut-options",
    "per-user-install",
    "open-with-lists-arcforge",
    "a-later-default-is-kept",
    "cli-from-installed-location",
    "startup-failure-dialog",
    "first-launch-without-console",
    "open-archive-through-registration",
    "open-with-dialog",
    "per-user-uninstall",
    "explorer-preview-matches-regsvr32",
    "explorer-preview-on-and-off",
    "other-preview-handlers-kept",
    "explorer-previews-installed",
    "downgrade-refused",
    "failed-upgrade-rollback",
    "upgrade-while-running",
    "cli-path-opt-in",
    "path-entry-removed-on-uninstall",
    "upgrade-keeps-folder-and-path",
    "per-machine-upgrade-keeps-folder-and-path",
    "portable-registration-kept",
    "per-machine-install",
    "per-user-refused-beside-per-machine",
    "non-ascii-install-path",
    "standard-user-no-elevation",
    "machine-state-restored",
];

/// A check that may be skipped, and the only reason accepted: a machine
/// with OpenGL 2.0 starts the window instead of failing.
const MAY_SKIP: &[(&str, &str)] = &[(
    "startup-failure-dialog",
    "this machine provides OpenGL 2.0; the window started",
)];

/// The version of the older package: lower than every release version.
const OLDER_VERSION: &str = "0.0.1";

/// A path for WiX, PowerShell and the MSVC tools: without the `\\?\`
/// prefix `fs::canonicalize` adds on Windows.
pub(super) fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

/// The files of an unpacked bundle the MSI installs, with their hashes.
pub(crate) fn bundle_inventory(directory: &Path) -> Result<Vec<Value>> {
    let files = super::relative_files(directory, directory)?;
    files
        .into_iter()
        .filter(|path| !msi::EXCLUDED.contains(&path.as_str()))
        .map(|path| {
            let file = directory.join(&path);
            Ok(json!({
                "path": path,
                "size": fs::metadata(&file)?.len(),
                "sha256": crate::package::hash_file(&file)?,
            }))
        })
        .collect()
}

/// Path to (size, SHA-256), whatever order PowerShell sorted the files in.
fn inventory_map(inventory: &Value) -> Result<BTreeMap<String, (u64, String)>> {
    let files = inventory.as_array().ok_or("missing MSI inventory")?;
    let mut map = BTreeMap::new();
    for file in files {
        let path = file["path"].as_str().ok_or("inventory path")?;
        let size = file["size"].as_u64().ok_or("inventory size")?;
        let digest = file["sha256"].as_str().ok_or("inventory digest")?;
        if map
            .insert(path.to_owned(), (size, digest.to_owned()))
            .is_some()
        {
            return Err(format!("{path} appears twice in the MSI inventory").into());
        }
    }
    Ok(map)
}

/// Check the installer and its checksum file; return its SHA-256.
pub(crate) fn installer_digest(dist: &Path, target: &Target) -> Result<String> {
    let filename = target
        .installer_filename()
        .ok_or_else(|| format!("{} has no installer", target.target))?;
    let path = dist.join(&filename);
    super::unpack::regular_file(&path)?;
    let digest = crate::package::hash_file(&path)?;
    let checksum = read_small(&dist.join(format!("{filename}.sha256")), 512)?;
    if checksum != format!("{digest}  {filename}\n").as_bytes() {
        return Err(format!("checksum mismatch for {filename}").into());
    }
    Ok(digest)
}

pub fn verify_msi(root: &Path, options: &Options) -> Result<()> {
    let manifest = Manifest::load(root)?;
    let host = crate::package::host_target(root)?;
    let target = manifest.target(options.target.as_deref().unwrap_or(&host))?;
    let installer = target
        .installer_filename()
        .ok_or_else(|| format!("{} has no installer", target.target))?;
    let evidence_name = target
        .installer_evidence_filename()
        .ok_or("no installer evidence name")?;
    let output = options
        .msi_evidence
        .as_deref()
        .ok_or("verify-msi requires --msi-evidence NEW_DIR")?;
    let output = std::path::absolute(output)?;
    let dist = options
        .directory
        .clone()
        .unwrap_or_else(|| root.join("dist"));
    let evidence_path = dist.join(&evidence_name);
    remove_if_present(&evidence_path)?;
    // An ARM64 installer is verified on ARM64, never under x64 emulation.
    if host != target.target {
        return Err(format!(
            "the MSI lifecycle check needs a native {} machine; host is {host}",
            target.target
        )
        .into());
    }
    let (commit, dirty) = source_state(root)?;
    let expected_build = build_info(&manifest, target, commit.as_deref(), dirty);
    let (bundle, archive_digest) = inspect_package(root, &dist, target, &expected_build)?;
    let installer_digest = installer_digest(&dist, target)?;
    let bundle_path = plain(&bundle.0);
    let work = super::unpack::Directory::new()?;
    let work_path = plain(&work.0);
    let version = msi::product_version(super::VERSION)?;
    let cli = bundle_path.join(target.cli()?);
    let older = work_path.join("older.msi");
    let failing = work_path.join("failing.msi");
    msi::build(
        root,
        &target.target,
        &bundle_path,
        &cli,
        Variant {
            older: true,
            failure: false,
        },
        OLDER_VERSION,
        &older,
    )?;
    msi::build(
        root,
        &target.target,
        &bundle_path,
        &cli,
        Variant {
            older: false,
            failure: true,
        },
        &version,
        &failing,
    )?;
    let mut check = Command::new("pwsh");
    check
        .args(["-NoProfile", "-NonInteractive", "-File"])
        .arg(root.join("scripts/check_windows_msi.ps1"))
        .arg("-Msi")
        .arg(plain(&fs::canonicalize(dist.join(&installer))?))
        .arg("-OlderMsi")
        .arg(&older)
        .arg("-FailingMsi")
        .arg(&failing)
        .arg("-Bundle")
        .arg(&bundle_path)
        .arg("-Output")
        .arg(&output);
    if let Some(opengl) = &options.opengl {
        check.arg("-OpenGl").arg(std::path::absolute(opengl)?);
    }
    if options.no_desktop {
        check.arg("-NoDesktop");
    }
    let status = check.status()?;
    if !status.success() {
        return Err(format!(
            "the MSI lifecycle check failed ({status}); see {}",
            output.display()
        )
        .into());
    }
    if options.no_desktop {
        // Release evidence needs the window checks.
        println!(
            "Checked the installer lifecycle without a desktop; no evidence written. Report: {}",
            output.join("msi-lifecycle.json").display()
        );
        return Ok(());
    }
    let report: Value = serde_json::from_slice(&read_small(
        &output.join("msi-lifecycle.json"),
        16 * 1024 * 1024,
    )?)?;
    let evidence = json!({
        "schema_version": 1,
        "evidence_class": EVIDENCE_CLASS,
        "installer": installer,
        "installer_sha256": installer_digest,
        "archive": target.filename(),
        "archive_sha256": archive_digest,
        "build": expected_build,
        "host_target": host,
        "wix_version": msi::WIX_VERSION,
        "product_version": report["msi"]["product_version"],
        "upgrade_code": report["msi"]["upgrade_code"],
        "template": report["msi"]["template"],
        "os": report["os"],
        "checks": report["checks"].as_array().map(|checks| {
            checks.iter().map(|check| json!({
                "name": check["name"],
                "status": check["status"],
                "skipped": check["details"]["skipped"],
            })).collect::<Vec<_>>()
        }),
        "inventory": report["inventory"],
    });
    validate(
        &evidence,
        target,
        &expected_build,
        &archive_digest,
        &installer_digest,
        &bundle_inventory(&bundle.0)?,
    )?;
    let temporary = evidence_path.with_extension("json.partial");
    remove_if_present(&temporary)?;
    fs::write(&temporary, serde_json::to_vec_pretty(&evidence)?)?;
    fs::rename(&temporary, &evidence_path)?;
    println!("Verified the installer lifecycle: {installer}");
    println!("Evidence: {}", evidence_path.display());
    Ok(())
}

/// Check MSI evidence against the delivered installer and bundle.
pub(crate) fn validate(
    evidence: &Value,
    target: &Target,
    build: &Value,
    archive_digest: &str,
    installer_digest: &str,
    inventory: &[Value],
) -> Result<()> {
    let stale = |what: &str| -> Result<()> {
        Err(format!(
            "stale or mismatched MSI evidence for {}: {what}",
            target.target
        )
        .into())
    };
    if evidence["schema_version"] != 1 || evidence["evidence_class"] != EVIDENCE_CLASS {
        return stale("schema");
    }
    if Some(
        evidence["installer"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
    ) != target.installer_filename()
        || evidence["installer_sha256"] != installer_digest
        || evidence["archive"] != target.filename()
        || evidence["archive_sha256"] != archive_digest
        || &evidence["build"] != build
    {
        return stale("installer, bundle or source");
    }
    // Native only: an ARM64 package checked under x64 emulation is not
    // evidence for ARM64.
    if evidence["host_target"] != target.target {
        return stale("host");
    }
    let template = if target.target.starts_with("aarch64") {
        "Arm64;1033"
    } else {
        "x64;1033"
    };
    if evidence["wix_version"] != msi::WIX_VERSION || evidence["template"] != template {
        return stale("WiX version or package platform");
    }
    if evidence["product_version"] != msi::product_version(super::VERSION)?
        || evidence["upgrade_code"] != msi::UPGRADE_CODE
    {
        return stale("product version or upgrade code");
    }
    if evidence["os"]["desktop"] != true {
        return stale("checked without a desktop");
    }
    if inventory_map(&evidence["inventory"])? != inventory_map(&Value::from(inventory.to_vec()))? {
        return stale("installed files differ from the bundle");
    }
    let checks = evidence["checks"].as_array().ok_or("missing MSI checks")?;
    let names: Vec<_> = checks
        .iter()
        .map(|check| check["name"].as_str().unwrap_or_default())
        .collect();
    if names != REQUIRED {
        return Err(format!("incomplete MSI lifecycle evidence: {names:?}").into());
    }
    for check in checks {
        let name = check["name"].as_str().unwrap_or_default();
        let accepted = match check["status"].as_str() {
            Some("passed") => true,
            Some("skipped") => MAY_SKIP
                .iter()
                .any(|(skippable, reason)| *skippable == name && check["skipped"] == *reason),
            _ => false,
        };
        if !accepted {
            return Err(format!("MSI check {name} did not pass: {}", check["status"]).into());
        }
    }
    Ok(())
}
