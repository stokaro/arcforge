//! Build a native DEB from an inspected Linux development bundle.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::Command;

#[cfg(unix)]
use super::linux_package::set_payload_directory_modes;
use super::linux_package::{command_output, publish, stage_payload};
use super::{Manifest, VERSION, inspect, source_state, unpack::Directory};
use crate::package::{copy_file, host_target};
use crate::{Options, Result};

const PREINST: &str = include_str!("../../../release/linux/preinst");
const MAINTAINER: &str = "Stokaro <5462781+denisvmedia@users.noreply.github.com>";
// Runtime-loaded libraries, desktop tools and the FUSE mount helper
// do not appear in the ELF dependency records.
const DESKTOP_DEPENDS: &str = concat!(
    "desktop-file-utils, fuse3, hicolor-icon-theme, libegl1, libgl1, libglib2.0-bin, ",
    "libwayland-client0, libwayland-egl1, libx11-6, libx11-xcb1, libxcursor1, ",
    "libxi6, libxkbcommon0, libxkbcommon-x11-0, libxrandr2, shared-mime-info",
);

pub fn package(root: &Path, options: &Options) -> Result<()> {
    let host = host_target(root)?;
    let requested = options.target.as_deref().unwrap_or(&host);
    let architecture = architecture(requested)?;
    if host != requested {
        return Err(format!("DEB dependency scanning requires a native {requested} host").into());
    }
    let version = version(VERSION);
    crate::run(Command::new("dpkg").args(["--validate-version", &version]))?;
    let native_architecture = command_output(Command::new("dpkg").arg("--print-architecture"))?;
    if native_architecture.trim() != architecture {
        return Err(format!("dpkg must manage the native {architecture} architecture").into());
    }

    let manifest = Manifest::load(root)?;
    let target = manifest.target(requested)?;
    let dist = options
        .directory
        .clone()
        .unwrap_or_else(|| target.variant.delivery_directory(root));
    let (commit, dirty) = source_state(root)?;
    let delivery = inspect(root, &dist, &manifest, target, commit.as_deref(), dirty)?;

    let destination = root.join("dist/debian");
    fs::create_dir_all(&destination)?;
    let stem = format!("arcforge_{version}_{architecture}");
    let published = destination.join(&stem);
    if published.symlink_metadata().is_ok() {
        return Err(format!("DEB delivery already exists at {}", published.display()).into());
    }
    let temporary = Directory::new_in(&destination)?;
    let payload = temporary.0.join("debian/arcforge");
    let executables = stage_payload(&delivery.directory.0, &payload, target)?;
    let copyright = payload.join("usr/share/doc/arcforge/copyright");
    copy_file(&delivery.directory.0.join("LICENSE"), &copyright)?;
    writeln!(
        OpenOptions::new().append(true).open(copyright)?,
        "\nSee /usr/share/arcforge/THIRD_PARTY_NOTICES.md for bundled components and licenses."
    )?;
    let control = payload.join("DEBIAN");
    fs::create_dir(&control)?;
    let dependencies = linked_dependencies(&temporary.0, &payload, &executables)?;
    fs::write(
        control.join("control"),
        format!(
            "Package: arcforge\nVersion: {version}\nArchitecture: {architecture}\n\
             Section: utils\nPriority: optional\nMaintainer: {MAINTAINER}\n\
             Depends: {dependencies}, {DESKTOP_DEPENDS}\nRecommends: xdg-desktop-portal\n\
             Homepage: https://github.com/stokaro/arcforge\n\
             Description: desktop archive manager and command-line tools\n \
             Browse, preview, extract, and edit archives with ArcForge.\n"
        ),
    )?;
    fs::write(control.join("preinst"), PREINST)?;
    #[cfg(unix)]
    set_payload_directory_modes(&payload)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(control.join("preinst"), fs::Permissions::from_mode(0o755))?;
    }

    let output = temporary.0.join("delivery");
    fs::create_dir(&output)?;
    let filename = format!("{stem}.deb");
    let archive = output.join(&filename);
    crate::run(
        Command::new("dpkg-deb")
            .args(["--root-owner-group", "--build"])
            .arg(&payload)
            .arg(&archive),
    )?;
    publish(&archive, &published, &version, architecture, &delivery)
}

fn architecture(target: &str) -> Result<&'static str> {
    match target {
        "x86_64-unknown-linux-gnu" => Ok("amd64"),
        "aarch64-unknown-linux-gnu" => Ok("arm64"),
        _ => Err(format!("DEB packaging is unavailable for {target}").into()),
    }
}

fn version(upstream: &str) -> String {
    let upstream = upstream.replacen('-', "~", 1);
    format!("{upstream}-1")
}

fn linked_dependencies(build: &Path, payload: &Path, executables: &[&str]) -> Result<String> {
    let debian = build.join("debian");
    fs::write(
        debian.join("control"),
        format!(
            "Source: arcforge\nMaintainer: {MAINTAINER}\n\nPackage: arcforge\nArchitecture: any\n"
        ),
    )?;
    let mut command = Command::new("dpkg-shlibdeps");
    command.current_dir(build).arg("-O");
    for executable in executables {
        command.arg(payload.join("usr/bin").join(executable));
    }
    let output = command_output(&mut command)?;
    Ok(parse_dependencies(&output)?.to_owned())
}

fn parse_dependencies(output: &str) -> Result<&str> {
    output
        .trim_end_matches('\n')
        .strip_prefix("shlibs:Depends=")
        .filter(|value| !value.is_empty() && !value.contains(['\n', '\r']))
        .ok_or_else(|| "dpkg-shlibdeps did not report one nonempty Depends field".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mount_needs_the_host_fuse3_tools_even_without_recommends() {
        assert!(DESKTOP_DEPENDS.split(',').any(|dep| dep.trim() == "fuse3"));
    }

    #[test]
    fn uses_native_debian_architectures_and_orders_prereleases_first() -> Result<()> {
        assert_eq!(architecture("x86_64-unknown-linux-gnu")?, "amd64");
        assert_eq!(architecture("aarch64-unknown-linux-gnu")?, "arm64");
        assert!(architecture("x86_64-unknown-linux-musl").is_err());
        assert!(architecture("aarch64-apple-darwin").is_err());
        assert_eq!(version("0.1.0-dev"), "0.1.0~dev-1");
        assert_eq!(version("0.1.0"), "0.1.0-1");
        Ok(())
    }

    #[test]
    fn malformed_dependency_output_cannot_become_package_control_fields() -> Result<()> {
        assert_eq!(
            parse_dependencies("shlibs:Depends=libc6 (>= 2.34), libgcc-s1\n")?,
            "libc6 (>= 2.34), libgcc-s1"
        );
        for malformed in [
            "",
            "shlibs:Depends=\n",
            "shlibs:Depends=libc6\nConflicts: libc6\n",
        ] {
            assert!(parse_dependencies(malformed).is_err());
        }
        Ok(())
    }
}
