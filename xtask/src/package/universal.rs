//! Merge the two per-architecture macOS bundles into the universal one
//! (#570).
//!
//! `cargo xtask package-universal` builds nothing. It takes the ZIPs that
//! `cargo xtask package` wrote for both macOS targets from one revision,
//! joins each Mach-O file with `lipo`, keeps every other file, which must
//! be the same in both, and signs last: merging changes the files the
//! signatures seal. The code users get is therefore the code each native
//! job built and tested, and no third release build is needed.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{app_store_bundle_text, copy_file, development_bundle_text, dmg, macho, quicklook};
use crate::release::universal::{Part, build_info, compare, parts};
use crate::release::{
    Manifest, VERSION, backends, exclusions, macos_signing, remove_if_present, source_state,
};
use crate::{Options, Result};

pub fn run(root: &Path, options: &Options) -> Result<()> {
    crate::notices::run(root)?;
    let manifest = Manifest::load(root)?.for_macos_variant(options.variant())?;
    let target = &manifest.universal;
    let dist = options
        .directory
        .clone()
        .unwrap_or_else(|| target.variant.delivery_directory(root));
    // A failing attempt must never leave an earlier bundle beside the
    // per-architecture ones.
    for name in target
        .asset_names()
        .into_iter()
        .chain(target.disk_image_asset_names())
    {
        remove_if_present(&dist.join(name))?;
    }
    if !cfg!(target_os = "macos") {
        return Err("package-universal merges with lipo and signs on a macOS host".into());
    }
    let (commit, dirty) = source_state(root)?;
    let parts = parts(root, &dist, &manifest, commit.as_deref(), dirty)?;
    let build = build_info(&manifest, &parts, commit.as_deref(), dirty);

    let metadata = crate::metadata(root, false)?;
    let target_dir = PathBuf::from(
        metadata["target_directory"]
            .as_str()
            .ok_or("metadata has no target_directory")?,
    );
    let staging = target_dir.join("arcforge-package").join(target.stem());
    if staging.exists() {
        fs::remove_dir_all(&staging)?;
    }
    fs::create_dir_all(&staging)?;
    merge(&parts, &staging, &lipo)?;

    let dependencies = parts
        .first()
        .ok_or("the universal bundle has no parts")?
        .directory
        .0
        .join("DEPENDENCIES.json");
    let mut dependencies: serde_json::Value = serde_json::from_slice(&fs::read(dependencies)?)?;
    dependencies["target"] = target.target.clone().into();
    fs::write(
        staging.join("DEPENDENCIES.json"),
        serde_json::to_vec_pretty(&dependencies)?,
    )?;
    fs::write(
        staging.join("DEVELOPMENT-BUNDLE.txt"),
        if target.variant.sandboxed() {
            app_store_bundle_text(VERSION, target)
        } else {
            development_bundle_text(VERSION, target)
        },
    )?;
    fs::write(
        staging.join("BUILD-INFO.json"),
        serde_json::to_vec_pretty(&build)?,
    )?;
    let resources = staging.join(target.variant.application().contents("Resources"));
    for filename in ["DEPENDENCIES.json", "BUILD-INFO.json"] {
        copy_file(&staging.join(filename), &resources.join(filename))?;
    }

    // Sign last: every file of the app is in place and merged.
    quicklook::sign_ad_hoc(root, &staging, target)?;
    if options.sign_macos {
        macos_signing::sign(root, &staging)?;
    }

    // Signing must have changed nothing but the signatures.
    compare(&staging, &parts)?;
    backends::check_components(&staging, target)?;
    exclusions::check(root, &staging, target)?;
    if target.cli.is_some() {
        backends::probe(root, &staging, target, &super::host_target(root)?)?;
    }

    super::write_archive(&staging, target, &dist)?;
    // As for one architecture: the development image carries the ad hoc
    // signed app, and the notarized one is #61.
    if let Some(image) = target.disk_image_filename()
        && !options.sign_macos
    {
        dmg::create(root, &target_dir, &staging, target, &dist.join(image))?;
    }
    if options.sign_macos {
        super::remove_signed_staging(&staging)?;
    }
    Ok(())
}

/// Write the files both bundles have to `staging`: each Mach-O file through
/// `join`, every other file as it is, if both hold the same one.
pub(crate) fn merge(
    parts: &[Part],
    staging: &Path,
    join: &dyn Fn(&[PathBuf], &Path) -> Result<()>,
) -> Result<()> {
    let [first, others @ ..] = parts else {
        return Err("the universal bundle has no parts".into());
    };
    let files = first.shared_files()?;
    for other in others {
        let found = other.shared_files()?;
        if found != files {
            return Err(format!(
                "{} and {} hold different files; only in the first: {:?}; only in the second: {:?}",
                first.target.filename(),
                other.target.filename(),
                files.difference(&found).collect::<Vec<_>>(),
                found.difference(&files).collect::<Vec<_>>()
            )
            .into());
        }
    }
    for file in &files {
        let sources: Vec<_> = parts
            .iter()
            .map(|part| part.directory.0.join(file))
            .collect();
        let destination = staging.join(file);
        let executable = sources
            .iter()
            .map(|source| macho::is_macho(source))
            .collect::<Result<Vec<_>>>()?;
        if executable.iter().all(|executable| *executable) {
            fs::create_dir_all(destination.parent().ok_or("a file without a folder")?)?;
            join(&sources, &destination)?;
            continue;
        }
        let digest = super::hash_file(&sources[0])?;
        for (source, part) in sources.iter().zip(parts).skip(1) {
            if super::hash_file(source)? != digest {
                return Err(format!(
                    "{file} differs between {} and {}; only Mach-O files may, so both bundles must come from the same revision and SDK",
                    first.target.filename(),
                    part.target.filename()
                )
                .into());
            }
        }
        copy_file(&sources[0], &destination)?;
    }
    Ok(())
}

fn lipo(sources: &[PathBuf], destination: &Path) -> Result<()> {
    crate::run(
        Command::new("lipo")
            .arg("-create")
            .args(sources)
            .arg("-output")
            .arg(destination),
    )
}
