//! Staging and command helpers for the Linux installers.

use std::fs;
use std::path::Path;
use std::process::Command;

use super::{Delivery, Target};
use crate::Result;
use crate::package::{application_icon_files, copy_directory, copy_file, hash_file};

pub(super) fn publish(
    archive: &Path,
    destination: &Path,
    version: &str,
    architecture: &str,
    portable: &Delivery,
) -> Result<()> {
    let delivery = archive
        .parent()
        .ok_or("installer has no delivery directory")?;
    let filename = archive
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("installer filename is invalid")?;
    let format = archive
        .extension()
        .and_then(|extension| extension.to_str())
        .ok_or("installer filename is missing an extension")?
        .to_ascii_uppercase();
    let digest = hash_file(archive)?;
    fs::write(
        delivery.join(format!("{filename}.sha256")),
        format!("{digest}  {filename}\n"),
    )?;
    fs::write(
        delivery.join(format!("{format}-BUILD-INFO.json")),
        serde_json::to_vec_pretty(&serde_json::json!({
            "schema_version": 1,
            "package": "arcforge",
            "version": version,
            "architecture": architecture,
            "sha256": digest,
            "portable_bundle_sha256": portable.digest,
            "portable_bundle_build": portable.build,
        }))?,
    )?;
    fs::rename(delivery, destination)?;
    println!(
        "Created {}\nSHA-256 {digest}",
        destination.join(filename).display()
    );
    Ok(())
}

pub(super) fn stage_payload<'a>(
    source: &Path,
    payload: &Path,
    target: &'a Target,
) -> Result<Vec<&'a str>> {
    let executables = target
        .cli
        .iter()
        .chain([&target.gui])
        .map(String::as_str)
        .chain(target.helpers().iter().map(|helper| helper.file))
        .collect::<Vec<_>>();
    for executable in &executables {
        copy_file(
            &source.join(executable),
            &payload.join("usr/bin").join(executable),
        )?;
    }
    for (_, relative) in application_icon_files(&target.target, target.variant) {
        copy_file(&source.join(&relative), &payload.join("usr").join(relative))?;
    }
    let docs = payload.join("usr/share/doc/arcforge");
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

#[cfg(unix)]
pub(super) fn set_payload_directory_modes(directory: &Path) -> Result<()> {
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

pub(super) fn command_output(command: &mut Command) -> Result<String> {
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
