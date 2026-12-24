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
    stage_payload(&delivery.directory.0, &payload, target)?;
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
    verify_payload(&archive, &payload)?;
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

fn verify_payload(archive: &Path, payload: &Path) -> Result<()> {
    let report = command_output(
        Command::new("rpm")
            .args(["-qp", "--queryformat", "[%{FILENAMES}\t%{FILEDIGESTS}\n]"])
            .arg(archive),
    )?;
    verify_digests(&report, payload)
}

fn verify_digests(report: &str, payload: &Path) -> Result<()> {
    let digests: BTreeMap<_, _> = report
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .collect();
    for path in crate::package::files(payload)? {
        let relative = path
            .strip_prefix(payload)?
            .to_str()
            .ok_or("non-UTF-8 RPM filename")?
            .replace(std::path::MAIN_SEPARATOR, "/");
        let expected = hash_file(&path)?;
        if digests.get(format!("/{relative}").as_str()) != Some(&expected.as_str()) {
            return Err(format!("RPM did not preserve the staged file {relative}").into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mount_needs_the_host_fuse3_tools_even_without_weak_dependencies() {
        let requirements = SPEC
            .lines()
            .filter_map(|line| line.strip_prefix("Requires:"));
        assert!(
            requirements
                .flat_map(|r| r.split(','))
                .any(|r| r.trim() == "fuse3")
        );
    }

    #[test]
    fn rpm_lists_every_installed_linux_desktop_and_type_file() {
        let desktop_files =
            crate::package::application_icon_files("linux", crate::variant::Variant::Full)
                .into_iter()
                .map(|(_, destination)| destination)
                .filter(|file| file.ends_with(".desktop") || file.ends_with(".xml"));
        let (_, manifest) = SPEC.split_once("\n%files\n").unwrap();
        for path in desktop_files {
            let installed = format!("/usr/{path}");
            assert!(
                manifest
                    .lines()
                    .any(|line| line.split_whitespace().last() == Some(installed.as_str())),
                "RPM omits {installed}"
            );
        }
    }

    #[test]
    fn rpm_must_ship_every_staged_icon_unchanged() -> Result<()> {
        let payload = Directory::new()?;
        let icon = "usr/share/icons/hicolor/16x16/mimetypes/application-zip.png";
        let program = "usr/bin/arcforge";
        for relative in [icon, program] {
            let path = payload.0.join(relative);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, relative)?;
        }
        let app = hash_file(&payload.0.join(program))?;
        let image = hash_file(&payload.0.join(icon))?;
        let report = format!("/{program}\t{app}\n");
        for bad in [report.clone(), format!("{report}/{icon}\t{app}\n")] {
            let error = verify_digests(&bad, &payload.0).unwrap_err();
            assert!(error.to_string().contains(icon), "{error}");
        }
        let complete = format!("{report}/{icon}\t{image}\n");
        verify_digests(&complete, &payload.0)
    }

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
