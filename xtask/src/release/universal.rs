//! The universal macOS bundle (#570), checked against the two
//! per-architecture bundles it is merged from.
//!
//! Those lie beside it in the release folder and name the same commit. Each
//! Mach-O file must hold exactly their code, one slice from each, and every
//! other file must be the one both have, so whatever was tested in the
//! per-architecture bundles is what the universal one delivers. Only the
//! code signatures differ: merging changes what they seal, so the merged
//! bundle is signed again.
//!
//! An architecture is checked on its own hardware. The native evidence of
//! the universal bundle is one record per slice, and an x86_64 record from
//! Apple silicon (Rosetta 2) is refused.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::unpack::{Directory, read_small};
use super::{Delivery, Manifest, Target, inspect_package, macos_signing, relative_files};
use crate::Result;
use crate::package::macho;

/// Files every macOS bundle writes for itself: they name its target, or
/// belong to its signature.
const OWN_FILES: [&str; 5] = [
    "BUILD-INFO.json",
    DEPENDENCIES,
    "DEVELOPMENT-BUNDLE.txt",
    "ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex/Contents/_CodeSignature/CodeResources",
    macos_signing::REPORT,
];
const DEPENDENCIES: &str = "DEPENDENCIES.json";

/// A per-architecture bundle, unpacked and inspected.
pub(crate) struct Part<'a> {
    pub target: &'a Target,
    pub directory: Directory,
    /// The archive's SHA-256.
    pub digest: String,
}

impl Part<'_> {
    /// The files the universal bundle takes from this one.
    pub(crate) fn shared_files(&self) -> Result<BTreeSet<String>> {
        shared_files(&self.directory.0, self.target)
    }
}

fn shared_files(bundle: &Path, target: &Target) -> Result<BTreeSet<String>> {
    let mut files = relative_files(bundle, bundle)?;
    for file in OWN_FILES {
        files.remove(file);
    }
    let application = target.variant.application();
    for file in [
        "Resources/BUILD-INFO.json",
        "Resources/DEPENDENCIES.json",
        "_CodeSignature/CodeResources",
        "CodeResources",
    ] {
        files.remove(&application.contents(file));
    }
    Ok(files)
}

/// Inspect the per-architecture bundles in `dist`, both built from this
/// checkout's revision.
pub(crate) fn parts<'a>(
    root: &Path,
    dist: &Path,
    manifest: &'a Manifest,
    commit: Option<&str>,
    dirty: bool,
) -> Result<Vec<Part<'a>>> {
    if manifest.universal.variant.sandboxed() && (dirty || commit.is_none()) {
        return Err(
            "universal Store bundles require a clean source checkout and an exact commit".into(),
        );
    }
    manifest
        .universal
        .slices
        .iter()
        .map(|slice| {
            let target = manifest.target(&slice.target)?;
            let build = super::build_info(manifest, target, commit, dirty);
            let (directory, digest) =
                inspect_package(root, dist, target, &build).map_err(|error| {
                    format!(
                        "the universal bundle needs the {} bundle of this revision beside it: {error}",
                        target.target
                    )
                })?;
            Ok(Part {
                target,
                directory,
                digest,
            })
        })
        .collect()
}

/// The universal bundle's build record: the one every bundle has, and the
/// archives it was merged from.
pub(crate) fn build_info(
    manifest: &Manifest,
    parts: &[Part],
    commit: Option<&str>,
    dirty: bool,
) -> Value {
    let mut build = super::build_info(manifest, &manifest.universal, commit, dirty);
    build["merged_from"] = parts
        .iter()
        .map(|part| {
            json!({
                "target": part.target.target,
                "archive": part.target.filename(),
                "archive_sha256": part.digest,
            })
        })
        .collect();
    build
}

/// Inspect the universal bundle in `dist` and compare it with `parts`.
pub(super) fn inspect(
    root: &Path,
    dist: &Path,
    manifest: &Manifest,
    parts: &[Part],
    commit: Option<&str>,
    dirty: bool,
) -> Result<Delivery> {
    let build = build_info(manifest, parts, commit, dirty);
    let (directory, digest) = inspect_package(root, dist, &manifest.universal, &build)?;
    let slices = compare(&directory.0, parts)?;
    Ok(Delivery {
        directory,
        digest,
        build,
        slices,
    })
}

/// Require that a universal bundle holds the code and the files of `parts`
/// and nothing else. Return one record per slice for the native evidence.
pub(crate) fn compare(universal: &Path, parts: &[Part]) -> Result<Vec<Value>> {
    let first = parts.first().ok_or("the universal bundle has no parts")?;
    let files = shared_files(universal, first.target)?;
    let inventory = dependencies(universal, super::UNIVERSAL)?;
    for part in parts {
        let expected = part.shared_files()?;
        if files != expected {
            return Err(format!(
                "the universal bundle and {} hold different files; missing: {:?}; unexpected: {:?}",
                part.target.filename(),
                expected.difference(&files).collect::<Vec<_>>(),
                files.difference(&expected).collect::<Vec<_>>()
            )
            .into());
        }
        if inventory != dependencies(&part.directory.0, &part.target.target)? {
            return Err(format!(
                "{DEPENDENCIES} of the universal bundle and of {} list different packages",
                part.target.filename()
            )
            .into());
        }
    }
    let mut records = Vec::new();
    for file in &files {
        let merged = universal.join(file);
        if !macho::is_macho(&merged)? {
            let digest = crate::package::hash_file(&merged)?;
            for part in parts {
                if crate::package::hash_file(&part.directory.0.join(file))? != digest {
                    return Err(format!(
                        "{file} in the universal bundle differs from the one in {}",
                        part.target.filename()
                    )
                    .into());
                }
            }
            continue;
        }
        macho::verify_architectures(&merged, super::UNIVERSAL)?;
        let slices = macho::slices(&merged)?;
        for part in parts {
            let built = part.directory.0.join(file);
            macho::verify_architectures(&built, &part.target.target)?;
            let [original] = macho::slices(&built)?[..] else {
                return Err(format!("{} is not a thin Mach-O file", built.display()).into());
            };
            let slice = slices
                .iter()
                .find(|slice| slice.cpu == original.cpu)
                .ok_or("the universal bundle lacks a slice")?;
            let code = macho::without_signature(macho::read_slice(&merged, *slice)?)
                .map_err(|error| format!("{file}: {error}"))?;
            let expected = macho::without_signature(macho::read_slice(&built, original)?)
                .map_err(|error| format!("{file}: {error}"))?;
            let (_, name) = macho::architecture(slice.cpu)?;
            if code != expected {
                return Err(format!(
                    "the {name} code of {file} in the universal bundle differs from {} beyond the code signature",
                    part.target.filename()
                )
                .into());
            }
            records.push(json!({
                "file": file,
                "architecture": name,
                "bytes": slice.size,
                "code_sha256": format!("{:x}", Sha256::digest(&code)),
            }));
        }
    }
    Ok(records)
}

/// Validate the inventory's target, then compare the remaining fields.
fn dependencies(bundle: &Path, target: &str) -> Result<Value> {
    let mut inventory: Value =
        serde_json::from_slice(&read_small(&bundle.join(DEPENDENCIES), 16 * 1024 * 1024)?)?;
    let actual = inventory
        .as_object_mut()
        .ok_or("the package inventory is not a JSON object")?
        .remove("target");
    if actual.as_ref().and_then(Value::as_str) != Some(target) {
        return Err(
            format!("{DEPENDENCIES} names another target or omits it; expected {target}").into(),
        );
    }
    Ok(inventory)
}

/// The Mac that runs the checks, for the native evidence. Refuses an
/// x86_64 toolchain on Apple silicon: what it starts runs under Rosetta 2.
pub(super) fn machine(host: &str) -> Result<Value> {
    let line = |program: &str, arguments: &[&str]| {
        Command::new(program)
            .args(arguments)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| String::from_utf8(output.stdout).ok())
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
    };
    let sysctl = |name: &str| line("/usr/sbin/sysctl", &["-n", name]);
    // Present and 1 on Apple silicon only, also for a translated process.
    let apple_silicon = sysctl("hw.optional.arm64").as_deref() == Some("1");
    if apple_silicon != host.starts_with("aarch64") {
        return Err(format!(
            "this {host} toolchain runs under Rosetta 2 on Apple silicon; the universal bundle's x86_64 code must be checked on an Intel Mac"
        )
        .into());
    }
    let variable = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    Ok(json!({
        "apple_silicon": apple_silicon,
        "model": sysctl("hw.model"),
        "cpu": sysctl("machdep.cpu.brand_string"),
        "os_version": line("/usr/bin/sw_vers", &["-productVersion"]),
        "os_build": line("/usr/bin/sw_vers", &["-buildVersion"]),
        "image_os": variable("ImageOS"),
        "image_version": variable("ImageVersion"),
    }))
}

/// Whether native evidence says that the universal bundle ran on one of its
/// architectures' own hardware.
pub(super) fn ran_natively(evidence: &Value, target: &Target) -> bool {
    evidence.get("translation").is_none()
        && target
            .evidence_hosts()
            .iter()
            .any(|host| evidence["host_target"] == **host)
        && evidence["machine"]["apple_silicon"]
            == evidence["host_target"]
                .as_str()
                .is_some_and(|host| host.starts_with("aarch64"))
}

/// What the release gate requires of one architecture's evidence beyond
/// every bundle's: it is that architecture's, and it names the slices of
/// the delivered bundle.
pub(super) fn validate_evidence(evidence: &Value, host: &str, slices: &[Value]) -> Result<()> {
    recorded_on(evidence, host)?;
    if evidence["slices"] != json!(slices) {
        return Err(
            "the universal bundle's evidence names other code than the bundle holds".into(),
        );
    }
    Ok(())
}

/// Each architecture's evidence file must hold the evidence of that
/// architecture, not a copy of the other's.
pub(super) fn recorded_on(evidence: &Value, host: &str) -> Result<()> {
    if evidence["host_target"] == host {
        Ok(())
    } else {
        Err(format!(
            "the {host} evidence of the universal bundle was recorded on {}",
            evidence["host_target"]
        )
        .into())
    }
}
