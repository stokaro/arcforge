//! Build a type-2 development AppImage without fetching packaging inputs.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;
use std::process::Command;

use super::linux_package::{publish, stage_payload};
use super::{Manifest, VERSION, inspect, same_directory, source_state, unpack};
use crate::package::{copy_directory, copy_file, hash_file, host_target, verify_binary};
use crate::{Options, Result};

const TYPE2_REVISION: &str = "dd6cebedcbddde9c82f89b011e8e1d40b6e43868";
const RUNTIME_DIGESTS: &str = include_str!("../../../release/linux/appimage-runtime-digests.json");
const APP_RUN: &[u8] = include_bytes!("../../../release/linux/AppRun");
const DESKTOP: &str = "org.stokaro.arcforge.desktop";
const ICON: &str = "org.stokaro.arcforge.svg";

pub fn package(root: &Path, options: &Options) -> Result<()> {
    let inputs = options
        .appimage_inputs
        .as_deref()
        .ok_or("package-appimage requires --appimage-inputs DIR")?;
    let host = host_target(root)?;
    let requested = options.target.as_deref().unwrap_or(&host);
    let architecture = architecture(requested)?;
    if host != requested {
        return Err(format!("AppImage packaging requires a native {requested} host").into());
    }

    let manifest = Manifest::load(root)?;
    let target = manifest.target(requested)?;
    let dist = options
        .directory
        .clone()
        .unwrap_or_else(|| target.variant.delivery_directory(root));
    let (commit, dirty) = source_state(root)?;
    let portable = inspect(root, &dist, &manifest, target, commit.as_deref(), dirty)?;

    let destination = root.join("dist/appimage");
    fs::create_dir_all(&destination)?;
    let stem = format!("ArcForge-{VERSION}-{architecture}");
    let published = destination.join(&stem);
    if published.symlink_metadata().is_ok() {
        return Err(format!(
            "AppImage delivery already exists at {}",
            published.display()
        )
        .into());
    }
    let temporary = unpack::Directory::new_in(&destination)?;
    let runtime_name = format!("runtime-{architecture}");
    let kit_stem = format!("arcforge-appimage-runtime-{architecture}");
    let kit_name = format!("{kit_stem}.tar.gz");
    let runtime = temporary.0.join(&runtime_name);
    let kit = temporary.0.join(&kit_name);
    copy_file(&inputs.join(&runtime_name), &runtime)?;
    copy_file(&inputs.join(&kit_name), &kit)?;
    let pins: serde_json::Value = serde_json::from_str(RUNTIME_DIGESTS)?;
    let runtime_digest = pins[architecture]["runtime_sha256"]
        .as_str()
        .ok_or("missing AppImage runtime pin for target")?;
    let kit_digest = pins[architecture]["relink_kit_sha256"]
        .as_str()
        .ok_or("missing AppImage relinking kit pin for target")?;
    verify_digest(&runtime, runtime_digest)?;
    verify_digest(&kit, kit_digest)?;
    verify_type2(&runtime, requested)?;
    let kit_contents = unpack::unpack(&kit, "tar.gz", &kit_stem)?;
    verify_kit(&kit_contents.0)?;

    let payload = temporary.0.join("ArcForge.AppDir");
    stage_payload(&portable.directory.0, &payload, target)?;
    fs::write(payload.join("AppRun"), APP_RUN)?;
    let installed_desktop = payload.join("usr/share/applications").join(DESKTOP);
    // AppImage integration rewrites Exec to the image's location. The
    // unpacked program is not installed on the host's PATH for TryExec.
    let desktop = fs::read_to_string(&installed_desktop)?.replace("TryExec=arcforge\n", "");
    fs::write(&installed_desktop, &desktop)?;
    fs::write(payload.join(DESKTOP), &desktop)?;
    copy_file(
        &payload
            .join("usr/share/icons/hicolor/scalable/apps")
            .join(ICON),
        &payload.join(ICON),
    )?;
    copy_file(
        &root.join("assets/brand/arcforge.png"),
        &payload.join(".DirIcon"),
    )?;
    crate::run(Command::new("desktop-file-validate").arg(payload.join(DESKTOP)))?;
    let runtime_notices = payload.join("usr/share/arcforge/appimage-runtime");
    copy_directory(
        &kit_contents.0.join("notices"),
        &runtime_notices.join("notices"),
    )?;
    copy_file(
        &kit_contents.0.join("README.md"),
        &runtime_notices.join("README.md"),
    )?;
    copy_file(&kit, &runtime_notices.join(&kit_name))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        super::linux_package::set_payload_directory_modes(&payload)?;
        fs::set_permissions(payload.join("AppRun"), fs::Permissions::from_mode(0o755))?;
    }

    let output = temporary.0.join("delivery");
    fs::create_dir(&output)?;
    let image = output.join(format!("{stem}.AppImage"));
    let squashfs = temporary.0.join("payload.squashfs");
    crate::run(
        Command::new("mksquashfs")
            .arg(&payload)
            .arg(&squashfs)
            .args([
                "-noappend",
                "-no-xattrs",
                "-all-root",
                "-no-progress",
                "-processors",
                "2",
            ]),
    )?;
    let loader = fs::read(&runtime)?;
    let mut image_file = File::create(&image)?;
    io::copy(&mut loader.as_slice(), &mut image_file)?;
    io::copy(&mut File::open(squashfs)?, &mut image_file)?;
    image_file.sync_all()?;
    drop(image_file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&image, fs::Permissions::from_mode(0o755))?;
    }
    verify_type2(&image, requested)?;
    let mut emitted = vec![0; loader.len()];
    File::open(&image)?.read_exact(&mut emitted)?;
    if emitted != loader {
        return Err("AppImage loader differs from the pinned input".into());
    }
    verify_payload(&image, &payload, u64::try_from(loader.len())?)?;
    copy_file(&kit, &output.join(&kit_name))?;
    fs::write(
        output.join("APPIMAGE-RUNTIME.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "schema_version": 1,
            "type2_runtime_revision": TYPE2_REVISION,
            "runtime_sha256": runtime_digest,
            "runtime_elf_bytes": loader.len(),
            "relink_kit": kit_name,
            "relink_kit_sha256": kit_digest,
        }))?,
    )?;
    publish(&image, &published, VERSION, architecture, &portable)
}

fn architecture(target: &str) -> Result<&'static str> {
    match target {
        "x86_64-unknown-linux-gnu" => Ok("x86_64"),
        "aarch64-unknown-linux-gnu" => Ok("aarch64"),
        _ => Err(format!("AppImage packaging is unavailable for {target}").into()),
    }
}

fn verify_digest(path: &Path, expected: &str) -> Result<()> {
    if hash_file(path)? != expected {
        return Err(format!("pinned SHA-256 mismatch for {}", path.display()).into());
    }
    Ok(())
}

fn verify_type2(path: &Path, target: &str) -> Result<()> {
    unpack::regular_file(path)?;
    verify_binary(path, target)?;
    let mut header = [0; 11];
    File::open(path)?.read_exact(&mut header)?;
    if &header[8..] != b"AI\x02" {
        return Err(format!("{} is missing the type-2 AppImage marker", path.display()).into());
    }
    Ok(())
}

fn verify_kit(kit: &Path) -> Result<()> {
    let revision = unpack::read_small(&kit.join("runtime-revision.txt"), 128)?;
    if revision != format!("{TYPE2_REVISION}\n").as_bytes() {
        return Err(
            "AppImage relinking kit identifies an unexpected runtime source revision".into(),
        );
    }
    for member in [
        "README.md",
        "relink.sh",
        "alpine-toolchain.txt",
        "source/type2-runtime.tar.gz",
        "source/runtime-fallback.patch",
        "source/fuse-3.15.0.tar.xz",
        "source/libfuse-mount.diff",
        "source/squashfuse-0.5.2.tar.gz",
        "link/runtime.o",
        "link/data_sections.ld",
        "link/libsquashfuse.a",
        "link/libsquashfuse_ll.a",
        "link/libzstd.a",
        "link/libz.a",
        "link/libmimalloc.a",
        "notices/type2-runtime.txt",
        "notices/libfuse-LGPL-2.1.txt",
        "notices/squashfuse.txt",
        "notices/musl.txt",
        "notices/zstd.txt",
        "notices/zlib.txt",
        "notices/mimalloc.txt",
        "notices/gcc-runtime-exception.txt",
        "notices/gcc-GPL-3.0.txt",
    ] {
        let path = kit.join(member);
        unpack::regular_file(&path)?;
        if path.metadata()?.len() == 0 {
            return Err(format!("AppImage relinking kit has an empty {member}").into());
        }
    }
    Ok(())
}

fn verify_payload(image: &Path, expected: &Path, offset: u64) -> Result<()> {
    let temporary = unpack::Directory::new()?;
    let actual = temporary.0.join("AppDir");
    crate::run(
        Command::new("unsquashfs")
            .args(["-strict-errors", "-no-xattrs", "-no-progress", "-offset"])
            .arg(offset.to_string())
            .arg("-dest")
            .arg(&actual)
            .arg(image),
    )?;
    same_directory(expected, &actual)?;
    same_directory(&actual, expected)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for member in [
            "AppRun",
            "usr/bin/arcforge",
            "usr/bin/arcforge-cli",
            "usr/bin/arcforge-alert-gtk",
        ] {
            if actual.join(member).metadata()?.permissions().mode() & 0o777 != 0o755 {
                return Err(format!("AppImage has invalid executable mode for {member}").into());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appimage_targets_use_native_elf_architectures() -> Result<()> {
        assert_eq!(architecture("x86_64-unknown-linux-gnu")?, "x86_64");
        assert_eq!(architecture("aarch64-unknown-linux-gnu")?, "aarch64");
        assert!(architecture("aarch64-apple-darwin").is_err());
        Ok(())
    }

    #[test]
    fn validates_elf_architecture_and_type2_marker() -> Result<()> {
        let directory = unpack::Directory::new()?;
        let path = directory.0.join("runtime");
        let mut header = [0; 64];
        header[..6].copy_from_slice(b"\x7fELF\x02\x01");
        header[18..20].copy_from_slice(&62u16.to_le_bytes());
        fs::write(&path, header)?;
        assert!(verify_type2(&path, "x86_64-unknown-linux-gnu").is_err());
        header[8..11].copy_from_slice(b"AI\x02");
        fs::write(&path, header)?;
        verify_type2(&path, "x86_64-unknown-linux-gnu")?;
        assert!(verify_type2(&path, "aarch64-unknown-linux-gnu").is_err());
        Ok(())
    }
}
