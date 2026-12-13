//! Build a native DEB from an inspected Linux development bundle.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::Command;

use super::{Manifest, Target, VERSION, inspect, source_state, unpack::Directory};
use crate::package::{application_icon_files, copy_directory, copy_file, hash_file, host_target};
use crate::{Options, Result};

const MAINTAINER: &str = "Stokaro <5462781+denisvmedia@users.noreply.github.com>";
// Window-system libraries loaded at runtime and desktop integration tools
// do not appear in the ELF dependency records.
const DESKTOP_DEPENDS: &str = concat!(
    "desktop-file-utils, hicolor-icon-theme, libegl1, libgl1, libglib2.0-bin, ",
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
    #[cfg(unix)]
    set_payload_directory_modes(&payload)?;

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
    let digest = hash_file(&archive)?;
    fs::write(
        output.join(format!("{filename}.sha256")),
        format!("{digest}  {filename}\n"),
    )?;
    fs::write(
        output.join("DEB-BUILD-INFO.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "schema_version": 1,
            "package": "arcforge",
            "version": version,
            "architecture": architecture,
            "sha256": digest,
            "portable_bundle_sha256": delivery.digest,
            "portable_bundle_build": delivery.build,
        }))?,
    )?;
    fs::rename(output, &published)?;
    println!(
        "Created {}\nSHA-256 {digest}",
        published.join(filename).display()
    );
    Ok(())
}

#[cfg(unix)]
fn set_payload_directory_modes(directory: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(directory, fs::Permissions::from_mode(0o755))?;
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            set_payload_directory_modes(&entry.path())?;
        }
    }
    Ok(())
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

fn stage_payload<'a>(source: &Path, payload: &Path, target: &'a Target) -> Result<Vec<&'a str>> {
    let executables = target
        .cli
        .iter()
        .chain([&target.gui])
        .map(String::as_str)
        .chain(target.helpers().iter().copied())
        .collect::<Vec<_>>();
    for executable in &executables {
        copy_file(
            &source.join(executable),
            &payload.join("usr/bin").join(executable),
        )?;
    }
    for (_, relative) in application_icon_files(&target.target, target.variant) {
        copy_file(&source.join(relative), &payload.join("usr").join(relative))?;
    }
    let docs = payload.join("usr/share/doc/arcforge");
    let copyright = docs.join("copyright");
    copy_file(&source.join("LICENSE"), &copyright)?;
    writeln!(
        OpenOptions::new().append(true).open(copyright)?,
        "\nSee /usr/share/arcforge/THIRD_PARTY_NOTICES.md for bundled components and licenses."
    )?;
    for filename in ["README.md", "BUILD-INFO.json", "DEPENDENCIES.json"] {
        copy_file(&source.join(filename), &docs.join(filename))?;
    }
    copy_directory(&source.join("docs"), &docs.join("docs"))?;
    // Keep the notices and their relative license links available when the
    // installation excludes optional documentation from /usr/share/doc.
    let notices = payload.join("usr/share/arcforge");
    for filename in ["LICENSE", "NOTICE", "THIRD_PARTY_NOTICES.md"] {
        copy_file(&source.join(filename), &notices.join(filename))?;
    }
    copy_directory(&source.join("licenses"), &notices.join("licenses"))?;
    Ok(executables)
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

fn command_output(command: &mut Command) -> Result<String> {
    let output = command
        .output()
        .map_err(|error| format!("could not run {command:?}: {error}"))?;
    if !output.stderr.is_empty() {
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
    }
    if !output.status.success() {
        return Err(format!("{command:?} exited with {}", output.status).into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

#[cfg(test)]
mod tests {
    use super::*;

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
