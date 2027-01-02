//! Keep Windows Full on its native runner. The public aggregate checks both
//! native receipts, their source revision, every report and the public SDKs.
//! A receipt can never replace a package in verify-release.

use super::{
    Manifest, Target, build_info, inspect, library, read_small, verify_delivery, verify_set,
};
use crate::{Options, Result, package::hash_file};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

pub(super) fn receipt(target: &Target) -> String {
    format!("{}.verified.json", target.target)
}

pub(super) fn report_files(target: &Target) -> Vec<String> {
    target
        .asset_names()
        .into_iter()
        .filter(|name| name.ends_with(".evidence.json") || name.ends_with(".sha256"))
        .collect()
}

fn record(dist: &Path, target: &Target, build: &Value) -> Result<Value> {
    let mut hashes = BTreeMap::new();
    for file in report_files(target)
        .into_iter()
        .chain(target.library_asset_names())
    {
        hashes.insert(file.clone(), hash_file(&dist.join(file))?);
    }
    Ok(json!({"build":build, "files": hashes}))
}

pub(crate) fn verify_ci(root: &Path, options: &Options) -> Result<()> {
    let Some(name) = options.target.as_deref() else {
        return verify_set(root, options, true);
    };
    let manifest = Manifest::load(root)?;
    let target = manifest.target(name)?;
    if target.installer.is_none() {
        return Err("a native CI report requires a Windows target".into());
    }
    let report = options.report.as_ref().ok_or("missing CI report folder")?;
    let dist = options
        .directory
        .clone()
        .unwrap_or_else(|| root.join("dist"));
    let commit = options.commit.as_deref().ok_or("missing CI commit")?;
    let delivery = inspect(root, &dist, &manifest, target, Some(commit), false)?;
    verify_delivery(&dist, target, &delivery, options)?;
    library::validate(root, &dist, target, &delivery.build)?;
    let verified = record(&dist, target, &delivery.build)?;
    fs::create_dir(report)?;
    // The destination starts empty. Never upload dist or arbitrary glob matches.
    for file in report_files(target)
        .into_iter()
        .chain(target.library_asset_names())
    {
        fs::copy(dist.join(&file), report.join(&file))?;
    }
    fs::write(report.join(receipt(target)), serde_json::to_vec(&verified)?)?;
    Ok(())
}

pub(super) fn check_report(
    root: &Path,
    dist: &Path,
    manifest: &Manifest,
    target: &Target,
    commit: &str,
) -> Result<()> {
    let expected = build_info(manifest, target, Some(commit), false);
    let actual: Value = serde_json::from_slice(&read_small(&dist.join(receipt(target)), 16384)?)?;
    if actual != record(dist, target, &expected)? {
        return Err(format!("stale or changed Windows CI report for {}", target.target).into());
    }
    library::validate(root, dist, target, &expected)
}
