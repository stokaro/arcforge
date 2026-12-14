//! Build a native RPM from an inspected Linux development bundle.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use super::linux_package::{command_output, publish, stage_payload};
use super::{Manifest, VERSION, inspect, source_state, unpack::Directory};
use crate::package::{hash_file, host_target};
use crate::{Options, Result};

const SPEC: &str = include_str!("../../../release/linux/arcforge.spec");

pub fn package(root: &Path, options: &Options) -> Result<()> {
    let host = host_target(root)?;
    let requested = options.target.as_deref().unwrap_or(&host);
    let architecture = architecture(requested)?;
    if host != requested {
        return Err(format!("RPM packaging requires a native {requested} host").into());
    }
    if command_output(Command::new("rpm").args(["--eval", "%{_arch}"]))?.trim() != architecture {
        return Err(format!("RPM must manage the native {architecture} architecture").into());
    }

    let manifest = Manifest::load(root)?;
    let target = manifest.target(requested)?;
    let dist = options
        .directory
        .clone()
        .unwrap_or_else(|| target.variant.delivery_directory(root));
    let (commit, dirty) = source_state(root)?;
    let delivery = inspect(root, &dist, &manifest, target, commit.as_deref(), dirty)?;

    let destination = root.join("dist/rpm");
    fs::create_dir_all(&destination)?;
    let version = version(VERSION);
    let stem = format!("arcforge-{version}-1.{architecture}");
    let published = destination.join(&stem);
    if published.symlink_metadata().is_ok() {
        return Err(format!("RPM delivery already exists at {}", published.display()).into());
    }
    let temporary = Directory::new_in(&destination)?;
    let payload = temporary.0.join("payload");
    let executables = stage_payload(&delivery.directory.0, &payload, target)?;
    let licenses = payload.join("usr/share/licenses");
    fs::create_dir(&licenses)?;
    fs::rename(
        payload.join("usr/share/arcforge"),
        licenses.join("arcforge"),
    )?;
    #[cfg(unix)]
    super::linux_package::set_payload_directory_modes(&payload)?;

    let spec = temporary.0.join("arcforge.spec");
    fs::write(&spec, SPEC.replace("@VERSION@", &version))?;
    crate::run(
        Command::new("rpmbuild")
            .args(["-bb", "--define", "_topdir %{getenv:ARCFORGE_RPM_TOPDIR}"])
            .env("ARCFORGE_RPM_TOPDIR", &temporary.0)
            .env("ARCFORGE_RPM_PAYLOAD", &payload)
            .arg(&spec),
    )?;
    let filename = format!("{stem}.rpm");
    let archive = temporary.0.join("RPMS").join(architecture).join(&filename);
    verify_executables(&archive, &payload, &executables)?;
    let output = temporary.0.join("delivery");
    fs::create_dir(&output)?;
    fs::rename(&archive, output.join(&filename))?;
    publish(
        &output.join(filename),
        &published,
        &format!("{version}-1"),
        architecture,
        &delivery,
    )
}

fn architecture(target: &str) -> Result<&'static str> {
    match target {
        "x86_64-unknown-linux-gnu" => Ok("x86_64"),
        "aarch64-unknown-linux-gnu" => Ok("aarch64"),
        _ => Err(format!("RPM packaging is unavailable for {target}").into()),
    }
}

fn version(upstream: &str) -> String {
    let (number, prerelease) = upstream.split_once('-').unwrap_or((upstream, ""));
    if prerelease.is_empty() {
        number.to_owned()
    } else {
        format!("{number}~{}", prerelease.replace('-', "."))
    }
}

fn verify_executables(archive: &Path, payload: &Path, executables: &[&str]) -> Result<()> {
    let report = command_output(
        Command::new("rpm")
            .args(["-qp", "--queryformat", "[%{FILENAMES}\t%{FILEDIGESTS}\n]"])
            .arg(archive),
    )?;
    let digests: BTreeMap<_, _> = report
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .collect();
    for executable in executables {
        let relative = format!("usr/bin/{executable}");
        let expected = hash_file(&payload.join(&relative))?;
        if digests.get(format!("/{relative}").as_str()) != Some(&expected.as_str()) {
            return Err(format!("RPM did not preserve the inspected executable {relative}").into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_native_rpm_architectures_and_orders_prereleases_first() -> Result<()> {
        assert_eq!(architecture("x86_64-unknown-linux-gnu")?, "x86_64");
        assert_eq!(architecture("aarch64-unknown-linux-gnu")?, "aarch64");
        assert!(architecture("x86_64-unknown-linux-musl").is_err());
        assert_eq!(version("0.1.0-dev"), "0.1.0~dev");
        assert_eq!(version("0.1.0"), "0.1.0");
        Ok(())
    }
}
