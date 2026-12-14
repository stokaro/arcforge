//! Native evidence for the macOS development disk image (#58), and its
//! check in the release gate.
//!
//! `verify-dmg` runs on a Mac after `verify-package`'s archive checks: it
//! checks the image with `hdiutil`, attaches it read-only where Finder does
//! not see it, and holds the volume to the exact layout `package` builds.
//! The app in the image must be the app in the ZIP, file for file. The
//! evidence records digests that the release gate checks again on any
//! host, without attaching the image.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use super::unpack::{Directory, read_small, regular_file};
use super::{
    Delivery, Manifest, Target, macos_signing, remove_if_present, source_state, universal,
};
use crate::package::dmg;
use crate::{Options, Result};

pub(crate) const EVIDENCE_CLASS: &str = "native-disk-image";

pub fn verify(root: &Path, options: &Options) -> Result<()> {
    let manifest = Manifest::load(root)?;
    let host = crate::package::host_target(root)?;
    let requested = options.target.as_deref().unwrap_or(&host);
    let manifest = if manifest.target(requested)?.is_universal() {
        manifest.for_macos_variant(options.variant())?
    } else {
        manifest
    };
    let target = &manifest.target(requested)?.for_variant(options.variant())?;
    let name = target
        .disk_image_filename()
        .ok_or_else(|| format!("{} has no disk image", target.target))?;
    let dist = options
        .directory
        .clone()
        .unwrap_or_else(|| target.variant.delivery_directory(root));
    let evidence_path = dist.join(evidence_name(target, &host)?);
    // A failing attempt must never leave an earlier success eligible.
    remove_if_present(&evidence_path)?;
    if !cfg!(target_os = "macos") {
        return Err("verify-dmg attaches the image with hdiutil on a macOS host".into());
    }
    let Some(execution) = crate::package::execution(&host, &target.target) else {
        return Err(format!(
            "disk image verification requires {0}; host is {host}",
            target.target
        )
        .into());
    };
    let machine = target
        .is_universal()
        .then(|| universal::machine(&host))
        .transpose()?;
    let (commit, dirty) = source_state(root)?;
    // The archive's own checks first: the image must carry that app.
    let Delivery {
        directory: unpacked,
        digest: archive_digest,
        build: expected_build,
        ..
    } = super::inspect(root, &dist, &manifest, target, commit.as_deref(), dirty)?;
    if macos_signing::validate(&unpacked.0, &expected_build)? {
        return Err("a Developer ID signed bundle has no development disk image".into());
    }
    let app_digest = dmg::tree_digest(&unpacked.0.join(dmg::APP))?;
    let image = dist.join(&name);
    let digest = image_digest(&dist, &name)?;

    // The checksum the image records for its own data, and its format.
    crate::run(
        Command::new("hdiutil")
            .args(["verify", "-quiet"])
            .arg(&image),
    )?;
    let info = plist(
        Command::new("hdiutil")
            .args(["imageinfo", "-plist"])
            .arg(&image),
    )?;
    if info["Format"] != dmg::FORMAT
        || info["Properties"]["Encrypted"] != false
        || info["Properties"]["Checksummed"] != true
    {
        return Err(format!(
            "{name} is not an unencrypted, checksummed {} image",
            dmg::FORMAT
        )
        .into());
    }

    let work = Directory::new()?;
    let mount = dmg::Mount::attach(&image, true)?;
    let volume = mount.point.clone();
    let checked = check_volume(root, &volume, target, &app_digest, &work.0);
    mount.detach()?;
    let cli_stdout_sha256 = checked?;

    let mut evidence = json!({
        "schema_version": 1,
        "evidence_class": EVIDENCE_CLASS,
        "disk_image": name,
        "disk_image_sha256": digest,
        "archive": target.filename(),
        "archive_sha256": archive_digest,
        "build": expected_build,
        "host_target": host,
        "format": dmg::FORMAT,
        "file_system": "hfs",
        "volume_name": dmg::VOLUME_NAME,
        "root_entries": dmg::ROOT_ENTRIES,
        "app_tree_sha256": app_digest,
        "minimum_macos": target.minimum_macos()?,
        "signature": "ad-hoc",
        "cli_version_stdout_sha256": cli_stdout_sha256,
    });
    if let Some(translation) = execution.translation() {
        evidence["translation"] = json!(translation);
    }
    if let Some(machine) = machine {
        evidence["machine"] = machine;
    }
    let temporary = evidence_path.with_extension("json.partial");
    remove_if_present(&temporary)?;
    fs::write(&temporary, serde_json::to_vec_pretty(&evidence)?)?;
    fs::rename(&temporary, &evidence_path)?;
    println!("Verified disk image: {name}");
    println!(
        "Evidence: {} ({EVIDENCE_CLASS}; attached read-only without Finder)",
        evidence_path.display()
    );
    Ok(())
}

/// Hold the attached volume to the layout `package` builds; return the
/// SHA-256 of the bundled CLI's `--version` output, run from the image.
fn check_volume(
    root: &Path,
    volume: &Path,
    target: &Target,
    app_digest: &str,
    work: &Path,
) -> Result<String> {
    let disk = plist(
        Command::new("diskutil")
            .args(["info", "-plist"])
            .arg(volume),
    )?;
    if disk["VolumeName"] != dmg::VOLUME_NAME
        || disk["FilesystemType"] != "hfs"
        || disk["WritableVolume"] != false
    {
        return Err(format!(
            "the image must mount a read-only HFS+ volume named {}",
            dmg::VOLUME_NAME
        )
        .into());
    }
    dmg::check_root(volume)?;
    let applications = volume.join(dmg::APPLICATIONS);
    if !fs::symlink_metadata(&applications)?.is_symlink()
        || fs::read_link(&applications)? != Path::new("/Applications")
    {
        return Err("Applications must be a link to /Applications".into());
    }
    let background = volume.join(".background");
    let pictures: Vec<_> = fs::read_dir(&background)?.collect::<std::io::Result<_>>()?;
    if pictures.len() != 1 {
        return Err(".background must hold only the background picture".into());
    }
    same_bytes(
        &root.join(dmg::BACKGROUND),
        &background.join("background.tiff"),
    )?;
    same_bytes(
        &root.join(dmg::VOLUME_ICON),
        &volume.join(".VolumeIcon.icns"),
    )?;
    // No extended attribute but the volume's Finder info. The kernel adds
    // com.apple.provenance to files a provenance-tracked process writes,
    // such as a build started from some terminals; a CI build has none.
    let attributes = Command::new("xattr").arg("-rs").arg(volume).output()?;
    if !attributes.status.success() {
        return Err("xattr could not list the volume's attributes".into());
    }
    let root_info = format!("{}: com.apple.FinderInfo", volume.display());
    let unexpected: Vec<_> = String::from_utf8(attributes.stdout)?
        .lines()
        .filter(|line| *line != root_info && !line.ends_with(": com.apple.provenance"))
        .map(str::to_owned)
        .collect();
    if !unexpected.is_empty() {
        return Err(format!("the image carries extended attributes: {unexpected:?}").into());
    }
    let finder_info = Command::new("xattr")
        .args(["-px", "com.apple.FinderInfo"])
        .arg(volume)
        .output()?;
    let bytes: Vec<u8> = String::from_utf8(finder_info.stdout)?
        .split_whitespace()
        .map(|byte| u8::from_str_radix(byte, 16))
        .collect::<std::result::Result<_, _>>()?;
    if !finder_info.status.success() || bytes.len() != 32 || bytes[8] & 0x04 == 0 {
        return Err("the volume's custom icon flag is not set".into());
    }
    // The store, written again from the attached volume's IDs and dates,
    // must be the shipped one byte for byte.
    if fs::read(volume.join(".DS_Store"))? != dmg::store(&dmg::volume_facts(volume)?)? {
        return Err("the window layout differs from the package contract".into());
    }

    let app = volume.join(dmg::APP);
    if dmg::tree_digest(&app)? != app_digest {
        return Err("the app in the image differs from the app in the ZIP".into());
    }
    crate::package::quicklook::verify_signatures(volume, target, false)?;
    // The image's extension agrees with its app on the version and minimum
    // macOS, and is built for the target alone.
    super::extensions::records(volume, target)?;
    for path in [
        app.join("Contents/MacOS/arcforge"),
        app.join("Contents/MacOS/arcforge-cli"),
        volume
            .join(crate::package::quicklook::APPEX)
            .join("Contents/MacOS")
            .join(crate::package::quicklook::EXECUTABLE),
    ] {
        crate::package::verify_packaged_binary(&path, target)?;
    }
    // The CLI runs from the image, with nothing on PATH.
    let mut cli = Command::new(app.join("Contents/MacOS/arcforge-cli"));
    cli.env("PATH", "").arg("--version").stdin(Stdio::null());
    let stdout = super::run_smoke_command(work, "disk-image-cli", &mut cli)?;
    super::validate_smoke_output(0, &stdout)?;
    Ok(format!(
        "{:x}",
        <sha2::Sha256 as sha2::Digest>::digest(&stdout)
    ))
}

fn evidence_name(target: &Target, host: &str) -> Result<String> {
    target
        .disk_image_evidence_filename(host)
        .ok_or_else(|| format!("{} has no disk image", target.target).into())
}

/// The image's SHA-256, checked against its checksum file.
fn image_digest(dist: &Path, name: &str) -> Result<String> {
    let image = dist.join(name);
    regular_file(&image)?;
    let digest = crate::package::hash_file(&image)?;
    let checksum = read_small(&dist.join(format!("{name}.sha256")), 512)?;
    if checksum != format!("{digest}  {name}\n").as_bytes() {
        return Err(format!("checksum mismatch for {name}").into());
    }
    Ok(digest)
}

fn same_bytes(expected: &Path, delivered: &Path) -> Result<()> {
    if fs::read(expected)? != fs::read(delivered)? {
        return Err(format!(
            "{} differs from {}",
            delivered.display(),
            expected.display()
        )
        .into());
    }
    Ok(())
}

/// A command's property list output, as JSON.
fn plist(command: &mut Command) -> Result<Value> {
    let output = command.stdin(Stdio::null()).output()?;
    if !output.status.success() {
        return Err(format!(
            "{:?} failed: {}",
            command.get_program(),
            String::from_utf8_lossy(&output.stderr).trim_end()
        )
        .into());
    }
    let mut convert = Command::new("plutil")
        .args(["-convert", "json", "-r", "-o", "-", "--", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    std::io::Write::write_all(
        convert.stdin.as_mut().ok_or("plutil has no input")?,
        &output.stdout,
    )?;
    drop(convert.stdin.take());
    let converted = convert.wait_with_output()?;
    if !converted.status.success() {
        return Err(format!(
            "plutil could not read the property list: {}",
            String::from_utf8_lossy(&converted.stderr).trim_end()
        )
        .into());
    }
    Ok(serde_json::from_slice(&converted.stdout)?)
}

/// The release gate's check of a macOS target's image: its checksum, and
/// native evidence for exactly this image, this archive and this app.
pub(super) fn validate_release(
    dist: &Path,
    target: &Target,
    build: &Value,
    archive_digest: &str,
    unpacked: &Path,
) -> Result<()> {
    let name = target
        .disk_image_filename()
        .ok_or_else(|| format!("{} has no disk image", target.target))?;
    let digest = image_digest(dist, &name)?;
    let app_digest = dmg::tree_digest(&unpacked.join(dmg::APP))?;
    for host in target.evidence_hosts() {
        let evidence: Value = serde_json::from_slice(&read_small(
            &dist.join(evidence_name(target, host)?),
            64 * 1024,
        )?)?;
        validate_evidence(
            &evidence,
            target,
            build,
            &digest,
            archive_digest,
            &app_digest,
        )?;
        if target.is_universal() {
            universal::recorded_on(&evidence, host)?;
        }
    }
    Ok(())
}

pub(super) fn validate_evidence(
    evidence: &Value,
    target: &Target,
    build: &Value,
    digest: &str,
    archive_digest: &str,
    app_digest: &str,
) -> Result<()> {
    let hash = evidence["cli_version_stdout_sha256"].as_str().unwrap_or("");
    if evidence["schema_version"] != 1
        || evidence["evidence_class"] != EVIDENCE_CLASS
        || evidence["disk_image"] != json!(target.disk_image_filename())
        || evidence["disk_image_sha256"] != digest
        || evidence["archive"] != target.filename()
        || evidence["archive_sha256"] != archive_digest
        || &evidence["build"] != build
        || evidence["format"] != dmg::FORMAT
        || evidence["file_system"] != "hfs"
        || evidence["volume_name"] != dmg::VOLUME_NAME
        || evidence["root_entries"] != json!(dmg::ROOT_ENTRIES)
        || evidence["app_tree_sha256"] != app_digest
        || evidence["minimum_macos"] != json!(target.minimum_macos)
        || evidence["signature"] != "ad-hoc"
        || hash.len() != 64
        || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
        || !super::ran_as_target(evidence, target)
    {
        return Err(format!("stale/mismatched disk image evidence for {}", target.target).into());
    }
    Ok(())
}
