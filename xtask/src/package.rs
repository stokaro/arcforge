//! Deterministic archive layout for development bundles, with optional macOS signing.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;

use flate2::{Compression, GzBuilder};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;

use crate::{Options, Result};

pub(crate) mod dmg;
pub(crate) mod macho;
pub(crate) mod quicklook;
#[cfg(test)]
mod tests;

pub fn run(root: &Path, options: &Options) -> Result<()> {
    crate::notices::run(root)?;
    let manifest = crate::release::Manifest::load(root)?;
    let target = match &options.target {
        Some(target) => target.clone(),
        None => host_target(root)?,
    };
    let delivery = manifest.target(&target)?;
    if options.sign_macos && !target.ends_with("-apple-darwin") {
        return Err("--sign-macos packaging requires a macOS target".into());
    }
    crate::release::remove_if_present(&root.join("dist").join(delivery.evidence_filename()))?;
    let mut build = crate::cargo(root);
    build.args([
        "build",
        "--locked",
        "--release",
        "--target",
        &target,
        "-p",
        "arcforge",
        "-p",
        "arcforge-cli",
    ]);
    for helper in delivery.helpers() {
        build.args(["-p", helper]);
    }
    for library in delivery.libraries() {
        build.args(["-p", library.package]);
    }
    if target.contains("apple") {
        build.args(["-p", quicklook::PACKAGE]);
        // The published minimum is the one the linker records, so the
        // check below can hold every executable to it.
        build.env("MACOSX_DEPLOYMENT_TARGET", delivery.minimum_macos()?);
    }
    crate::run(&mut build)?;

    let metadata = crate::metadata(root, true)?;
    let target_dir = PathBuf::from(
        metadata["target_directory"]
            .as_str()
            .ok_or("metadata has no target_directory")?,
    );
    let version = crate::release::VERSION;
    let stem = delivery.stem();
    let staging = target_dir.join("arcforge-package").join(&stem);
    if staging.exists() {
        fs::remove_dir_all(&staging)?;
    }
    fs::create_dir_all(&staging)?;
    let binary_dir = target_dir.join(&target).join("release");
    let suffix = if target.contains("windows") {
        ".exe"
    } else {
        ""
    };
    for name in ["arcforge", "arcforge-cli"] {
        let filename = format!("{name}{suffix}");
        let source = binary_dir.join(&filename);
        verify_packaged_binary(&source, delivery)?;
        let destination = if name == "arcforge" {
            staging.join(&delivery.gui)
        } else {
            staging.join(&delivery.cli)
        };
        copy_file(&source, &destination)?;
    }
    for helper in delivery.helpers() {
        let source = binary_dir.join(format!("{helper}{suffix}"));
        verify_packaged_binary(&source, delivery)?;
        copy_file(&source, &staging.join(format!("{helper}{suffix}")))?;
    }
    for library in delivery.libraries() {
        let source = binary_dir.join(library.file);
        verify_library(&source, &target, library.exports)?;
        copy_file(&source, &staging.join(library.file))?;
    }
    for (source, destination) in application_icon_files(&target) {
        copy_file(&root.join(source), &staging.join(destination))?;
    }
    if target.contains("apple") {
        let app = staging.join("ArcForge.app/Contents");
        fs::create_dir_all(app.join("Resources"))?;
        copy_file(
            &staging.join("arcforge-cli"),
            &app.join("MacOS/arcforge-cli"),
        )?;
        fs::write(
            app.join("Info.plist"),
            macos_bundle_info_plist(delivery.minimum_macos()?),
        )?;
        quicklook::stage(&binary_dir, &staging, delivery)?;
    }
    for filename in ["LICENSE", "NOTICE", "THIRD_PARTY_NOTICES.md", "README.md"] {
        copy_file(&root.join(filename), &staging.join(filename))?;
    }
    copy_directory(&root.join("licenses"), &staging.join("licenses"))?;
    if root.join("docs").is_dir() {
        copy_directory(&root.join("docs"), &staging.join("docs"))?;
    }
    let dependencies: Vec<_> = metadata["packages"].as_array().ok_or("metadata has no packages")?.iter().map(|p| serde_json::json!({
        "name": p["name"], "version": p["version"], "source": p["source"],
        "license": p["license"], "license_file": p["license_file"], "repository": p["repository"]
    })).collect();
    fs::write(
        staging.join("DEPENDENCIES.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "scope": "Cargo lockfile inventory, including build/dev/tooling and other targets; declarations do not replace license texts",
            "target": target, "version": version, "packages": dependencies
        }))?,
    )?;
    fs::write(
        staging.join("DEVELOPMENT-BUNDLE.txt"),
        development_bundle_text(version, &target),
    )?;
    let (commit, dirty) = crate::release::source_state(root)?;
    fs::write(
        staging.join("BUILD-INFO.json"),
        serde_json::to_vec_pretty(&crate::release::build_info(
            &manifest,
            delivery,
            commit.as_deref(),
            dirty,
        ))?,
    )?;

    // Preserve notices when a macOS user moves only the application bundle.
    if target.contains("apple") {
        let resources = staging.join("ArcForge.app/Contents/Resources");
        for filename in [
            "LICENSE",
            "NOTICE",
            "THIRD_PARTY_NOTICES.md",
            "DEPENDENCIES.json",
            "BUILD-INFO.json",
        ] {
            copy_file(&staging.join(filename), &resources.join(filename))?;
        }
        copy_directory(&staging.join("licenses"), &resources.join("licenses"))?;
        // Sign last: every file of the app is in place.
        quicklook::sign_ad_hoc(root, &staging)?;
    }

    if options.sign_macos {
        crate::release::macos_signing::sign(root, &staging)?;
    }

    let dist = root.join("dist");
    fs::create_dir_all(&dist)?;
    let extension = delivery.archive.as_str();
    let archive = dist.join(delivery.filename());
    let temporary_archive = archive.with_extension(format!("{extension}.partial"));
    if extension == "tar.gz" {
        write_tar(&staging, &stem, &temporary_archive)?;
    } else {
        write_zip(&staging, &stem, &temporary_archive)?;
    }
    if archive.exists() {
        fs::remove_file(&archive)?;
    }
    fs::rename(&temporary_archive, &archive)?;
    let digest = hash_file(&archive)?;
    let filename = archive
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("invalid archive filename")?;
    fs::write(
        dist.join(format!("{filename}.sha256")),
        format!("{digest}  {filename}\n"),
    )?;
    println!("Created {}\nSHA-256 {digest}", archive.display());
    // The development disk image carries the ad hoc signed app. A signed
    // build gets its notarized image from the release signing of #61.
    if let Some(image) = delivery.disk_image_filename() {
        let image = dist.join(image);
        remove_if_present_all(&image)?;
        if !options.sign_macos {
            dmg::create(root, &target_dir, &staging, delivery, &image)?;
        }
    }
    Ok(())
}

/// Remove a disk image with its checksum and evidence, so a failed or
/// signed build never leaves an older image beside the new archive.
fn remove_if_present_all(image: &Path) -> Result<()> {
    let name = image
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("invalid disk image filename")?;
    for suffix in ["", ".sha256", ".evidence.json"] {
        crate::release::remove_if_present(&image.with_file_name(format!("{name}{suffix}")))?;
    }
    Ok(())
}

pub(crate) fn development_bundle_text(version: &str, target: &str) -> String {
    let installation = if target.contains("apple") {
        "Development bundle, signed ad hoc and not notarized; not a production installer.\nArcForge.app contains a Quick Look preview extension for the archive formats ArcForge reads. macOS registers it with the app, and System Settings can turn it off. Moved to Applications, the app is offered in Open With for those formats without replacing any default app; see docs/install-macos.md."
    } else {
        "Unsigned development bundle, not a production installer.\nNo file associations, shell extensions, signing or notarization are installed."
    };
    let mut text = format!(
        "ArcForge {version}\nTarget: {target}\n\n{installation}\nThe application provides read-only ZIP browsing and small-entry previews; consult README.md for supported operations and limits.\n"
    );
    if target.contains("windows") {
        text.push_str(
            "\narcforge_preview.dll is the Explorer preview pane handler for the archive formats ArcForge lists. It is not registered.\nTo add it for the current user, run: regsvr32 arcforge_preview.dll\nTo remove it, run: regsvr32 /u arcforge_preview.dll\nRegistration records the DLL's path; remove it before moving or deleting this folder.\n",
        );
    }
    text
}

/// The app's Info.plist. `minimum` is the target's minimum macOS.
pub(crate) fn macos_bundle_info_plist(minimum: &str) -> String {
    let version = crate::release::VERSION;
    let numeric_version = version
        .split_once('-')
        .map_or(version, |(number, _)| number);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>CFBundleIdentifier</key><string>com.stokaro.arcforge</string>\n<key>CFBundleName</key><string>ArcForge</string>\n<key>CFBundleDisplayName</key><string>ArcForge</string>\n<key>CFBundleExecutable</key><string>arcforge</string>\n<key>CFBundleIconFile</key><string>ArcForge.icns</string>\n<key>CFBundleIconName</key><string>ArcForge</string>\n<key>CFBundlePackageType</key><string>APPL</string>\n<key>CFBundleShortVersionString</key><string>{numeric_version}</string>\n<key>CFBundleVersion</key><string>{numeric_version}</string>\n<key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>\n<key>LSMinimumSystemVersion</key><string>{minimum}</string>\n<key>NSHighResolutionCapable</key><true/>\n{}{}{}</dict></plist>\n",
        quicklook::document_types_plist(),
        quicklook::url_types_plist(),
        quicklook::imported_types_plist()
    )
}

/// Files installed beside the executable or in its native application bundle.
pub(crate) fn application_icon_files(target: &str) -> &'static [(&'static str, &'static str)] {
    if target.contains("apple") {
        &[
            (
                "assets/brand/ArcForge.icns",
                "ArcForge.app/Contents/Resources/ArcForge.icns",
            ),
            (
                "assets/brand/Assets.car",
                "ArcForge.app/Contents/Resources/Assets.car",
            ),
            (
                "assets/brand/macos/experiments/crystal-clear/Crystal-Clear.png",
                "ArcForge.app/Contents/Resources/ArcForge-Running.png",
            ),
        ]
    } else if target.contains("linux") {
        &[
            (
                "assets/brand/org.stokaro.arcforge.desktop",
                "share/applications/org.stokaro.arcforge.desktop",
            ),
            (
                "assets/brand/arcforge.svg",
                "share/icons/hicolor/scalable/apps/org.stokaro.arcforge.svg",
            ),
            (
                "assets/brand/arcforge-symbolic.svg",
                "share/icons/hicolor/symbolic/apps/org.stokaro.arcforge-symbolic.svg",
            ),
        ]
    } else if target.contains("windows") {
        &[("assets/brand/ArcForge.ico", "ArcForge.ico")]
    } else {
        &[]
    }
}

/// How this machine runs `target`'s executables, if it can: natively, or
/// x86_64 macOS under Rosetta 2 on Apple silicon, which CI uses since the
/// Intel runners outgrew the job's time limit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Execution {
    Native,
    Rosetta,
}

impl Execution {
    /// The `translation` value native evidence records, if any.
    pub(crate) fn translation(self) -> Option<&'static str> {
        match self {
            Self::Native => None,
            Self::Rosetta => Some(ROSETTA),
        }
    }
}

/// The evidence value for executables that ran under Rosetta 2.
pub(crate) const ROSETTA: &str = "rosetta-2";

pub(crate) fn execution(host: &str, target: &str) -> Option<Execution> {
    if host == target {
        return Some(Execution::Native);
    }
    let translated = host == "aarch64-apple-darwin"
        && target == "x86_64-apple-darwin"
        && Command::new("/usr/bin/arch")
            .args(["-x86_64", "/usr/bin/true"])
            .status()
            .is_ok_and(|status| status.success());
    translated.then_some(Execution::Rosetta)
}

pub(crate) fn host_target(root: &Path) -> Result<String> {
    let output = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .arg("-vV")
        .current_dir(root)
        .output()?;
    if !output.status.success() {
        return Err("rustc -vV failed".into());
    }
    String::from_utf8(output.stdout)?
        .lines()
        .find_map(|line| line.strip_prefix("host: ").map(str::to_owned))
        .ok_or_else(|| "rustc did not report its host target".into())
}

fn copy_file(source: &Path, destination: &Path) -> Result<()> {
    let metadata =
        fs::symlink_metadata(source).map_err(|error| format!("{}: {error}", source.display()))?;
    if !metadata.is_file() {
        return Err(format!("packaged file must be a regular file: {}", source.display()).into());
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(source, destination)?;
    Ok(())
}

pub(crate) fn copy_directory(source: &Path, destination: &Path) -> Result<()> {
    if !fs::symlink_metadata(source)?.is_dir() {
        return Err(format!("expected a real directory: {}", source.display()).into());
    }
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            copy_directory(&entry.path(), &destination.join(entry.file_name()))?;
        } else {
            copy_file(&entry.path(), &destination.join(entry.file_name()))?;
        }
    }
    Ok(())
}

pub(crate) fn files(root: &Path) -> Result<Vec<PathBuf>> {
    let mut result = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            result.extend(files(&entry.path())?);
        } else if entry.file_type()?.is_file() {
            result.push(entry.path());
        } else {
            return Err(format!("unsupported packaged entry: {}", entry.path().display()).into());
        }
    }
    result.sort();
    Ok(result)
}

pub(crate) fn mode(path: &Path) -> u32 {
    if matches!(
        path.file_name().and_then(|name| name.to_str()),
        Some(
            "arcforge"
                | "arcforge-cli"
                | "arcforge.exe"
                | "arcforge-cli.exe"
                | "arcforge-alert-gtk"
                | "arcforge-quicklook"
        )
    ) {
        0o755
    } else {
        0o644
    }
}

pub(crate) fn write_tar(staging: &Path, stem: &str, output: &Path) -> Result<()> {
    let gzip = GzBuilder::new()
        .mtime(0)
        .write(File::create(output)?, Compression::default());
    let mut archive = tar::Builder::new(gzip);
    for path in files(staging)? {
        let mut header = tar::Header::new_gnu();
        header.set_size(fs::metadata(&path)?.len());
        header.set_mode(mode(&path));
        header.set_uid(0);
        header.set_gid(0);
        header.set_mtime(0);
        header.set_cksum();
        archive.append_data(
            &mut header,
            Path::new(stem).join(path.strip_prefix(staging)?),
            File::open(&path)?,
        )?;
    }
    archive.into_inner()?.finish()?.sync_all()?;
    Ok(())
}

pub(crate) fn write_zip(staging: &Path, stem: &str, output: &Path) -> Result<()> {
    let mut archive = zip::ZipWriter::new(File::create(output)?);
    for path in files(staging)? {
        let relative = path.strip_prefix(staging)?;
        let components = relative
            .iter()
            .map(|name| name.to_str().ok_or("non-UTF-8 packaged filename"))
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let name = format!("{stem}/{}", components.join("/"));
        let options = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            // Preserve Unix mode metadata on Windows too, as zip 2.x did.
            .system(zip::System::Unix)
            .last_modified_time(zip::DateTime::default())
            .unix_permissions(mode(&path))
            .large_file(fs::metadata(&path)?.len() >= u64::from(u32::MAX));
        archive.start_file(name, options)?;
        std::io::copy(&mut File::open(path)?, &mut archive)?;
    }
    archive.finish()?.sync_all()?;
    Ok(())
}

pub(crate) fn hash_file(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub(crate) fn verify_binary(path: &Path, target: &str) -> Result<()> {
    let mut file = File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut header = [0_u8; 64];
    file.read_exact(&mut header)?;
    let arm = target.starts_with("aarch64");
    let matches = if target.contains("linux") {
        header.starts_with(b"\x7fELF")
            && header[4] == 2
            && header[5] == 1
            && u16::from_le_bytes([header[18], header[19]]) == if arm { 183 } else { 62 }
    } else if target.contains("apple") {
        header[..4] == [0xcf, 0xfa, 0xed, 0xfe]
            && u32::from_le_bytes([header[4], header[5], header[6], header[7]])
                == if arm {
                    macho::CPU_ARM64
                } else {
                    macho::CPU_X86_64
                }
    } else {
        let offset = u32::from_le_bytes([header[60], header[61], header[62], header[63]]);
        file.seek(SeekFrom::Start(u64::from(offset)))?;
        let mut pe = [0_u8; 6];
        file.read_exact(&mut pe)?;
        header.starts_with(b"MZ")
            && pe.starts_with(b"PE\0\0")
            && u16::from_le_bytes([pe[4], pe[5]]) == if arm { 0xaa64 } else { 0x8664 }
            && pe_has_expected_subsystem(&mut file, offset, path)?
    };
    if matches {
        Ok(())
    } else {
        Err(format!("{} is not a {target} executable", path.display()).into())
    }
}

/// Check an executable a bundle ships: its CPU and, on macOS, the
/// deployment target, the SDK and the libraries it loads.
pub(crate) fn verify_packaged_binary(path: &Path, target: &crate::release::Target) -> Result<()> {
    verify_binary(path, &target.target)?;
    if let Some(minimum) = &target.minimum_macos {
        let gui = path.file_name().is_some_and(|name| name == "arcforge");
        verify_macos_executable(path, minimum, gui)?;
    }
    Ok(())
}

/// The macOS SDK the GUI must be linked against for AppKit's current
/// toolbar appearance.
const MINIMUM_GUI_SDK_MAJOR: u32 = 26;

/// Hold a macOS executable to the published minimum: the linker recorded
/// exactly that deployment target, and it loads only libraries in macOS's
/// own locations, nothing a user would have to install. That a system
/// framework exists on the minimum release is the audit's job (see
/// docs/decisions/macos-dmg.md). The GUI must also be linked against a
/// current SDK.
pub(crate) fn verify_macos_executable(path: &Path, minimum: &str, gui: bool) -> Result<()> {
    let macho = macho::MachO::read(path)?;
    let expected =
        macho::Version::parse(minimum).ok_or_else(|| format!("invalid minimum macOS {minimum}"))?;
    let (Some(deployment), Some(sdk)) = (macho.minimum, macho.sdk) else {
        return Err(format!(
            "{} has no macOS deployment target or SDK load command",
            path.display()
        )
        .into());
    };
    if deployment != expected {
        return Err(format!(
            "{} runs on macOS {deployment} and later; the package publishes {minimum}. Build it with MACOSX_DEPLOYMENT_TARGET={minimum}.",
            path.display()
        )
        .into());
    }
    if let Some(foreign) = macho
        .libraries
        .iter()
        .find(|name| !macho::system_library(name))
    {
        return Err(format!(
            "{} loads {foreign}, which a clean Mac does not have",
            path.display()
        )
        .into());
    }
    if gui && sdk.0 >> 16 < MINIMUM_GUI_SDK_MAJOR {
        return Err(format!(
            "{} was linked with macOS SDK {sdk}. Use macOS SDK {MINIMUM_GUI_SDK_MAJOR} or newer for AppKit's current toolbar appearance.",
            path.display()
        )
        .into());
    }
    Ok(())
}

/// Check a Windows DLL: the target's machine, the DLL flag and `exports`.
pub(crate) fn verify_library(path: &Path, target: &str, exports: &[&str]) -> Result<()> {
    verify_binary(path, target)?;
    const LIMIT: u64 = 256 * 1024 * 1024;
    let file = File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(format!("{} is larger than {LIMIT} bytes", path.display()).into());
    }
    let names = pe_exports(&bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    let missing: Vec<_> = exports
        .iter()
        .filter(|export| !names.iter().any(|name| name == *export))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("{} does not export {missing:?}", path.display()).into())
    }
}

/// The names a PE32+ DLL exports.
pub(crate) fn pe_exports(bytes: &[u8]) -> Result<Vec<String>> {
    const IMAGE_FILE_DLL: u16 = 0x2000;
    let u16_at = |offset: usize| -> Result<u16> {
        let field = bytes
            .get(offset..offset.checked_add(2).ok_or("PE offset overflow")?)
            .ok_or("truncated PE header")?;
        Ok(u16::from_le_bytes(field.try_into()?))
    };
    let u32_at = |offset: usize| -> Result<u32> {
        let field = bytes
            .get(offset..offset.checked_add(4).ok_or("PE offset overflow")?)
            .ok_or("truncated PE header")?;
        Ok(u32::from_le_bytes(field.try_into()?))
    };
    let pe = u32_at(60)? as usize;
    if bytes.get(pe..pe + 4) != Some(b"PE\0\0") {
        return Err("no PE signature".into());
    }
    let coff = pe + 4;
    let sections = usize::from(u16_at(coff + 2)?);
    let optional_size = usize::from(u16_at(coff + 16)?);
    if u16_at(coff + 18)? & IMAGE_FILE_DLL == 0 {
        return Err("not a DLL".into());
    }
    let optional = coff + 20;
    if u16_at(optional)? != 0x020b {
        return Err("not a PE32+ image".into());
    }
    if u32_at(optional + 108)? == 0 {
        return Ok(Vec::new());
    }
    let export_rva = u32_at(optional + 112)?;
    if export_rva == 0 {
        return Ok(Vec::new());
    }
    let table = optional + optional_size;
    let offset_of = |rva: u32| -> Result<usize> {
        for index in 0..sections {
            let section = table + index * 40;
            let start = u32_at(section + 12)?;
            let size = u32_at(section + 16)?;
            let raw = u32_at(section + 20)?;
            if rva >= start && rva - start < size {
                return Ok(raw as usize + (rva - start) as usize);
            }
        }
        Err(format!("RVA {rva:#x} is outside every section").into())
    };
    let directory = offset_of(export_rva)?;
    let count = u32_at(directory + 24)?;
    if count > 65_536 {
        return Err("implausible export count".into());
    }
    let names = offset_of(u32_at(directory + 32)?)?;
    (0..count as usize)
        .map(|index| {
            let start = offset_of(u32_at(names + index * 4)?)?;
            let tail = bytes.get(start..).ok_or("export name beyond the file")?;
            let end = tail
                .iter()
                .take(512)
                .position(|byte| *byte == 0)
                .ok_or("unterminated export name")?;
            Ok(String::from_utf8(tail[..end].to_vec())?)
        })
        .collect()
}

/// A minimal PE32+ image with one section of exports, for tests.
#[cfg(test)]
pub(crate) fn library_fixture(arm: bool, exports: &[&str], dll: bool) -> Vec<u8> {
    let mut bytes = vec![0_u8; 0x200];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[60..64].copy_from_slice(&0x40_u32.to_le_bytes());
    bytes[0x40..0x44].copy_from_slice(b"PE\0\0");
    let machine: u16 = if arm { 0xaa64 } else { 0x8664 };
    bytes[0x44..0x46].copy_from_slice(&machine.to_le_bytes());
    bytes[0x46..0x48].copy_from_slice(&1_u16.to_le_bytes());
    bytes[0x54..0x56].copy_from_slice(&240_u16.to_le_bytes());
    let characteristics: u16 = 0x0022 | if dll { 0x2000 } else { 0 };
    bytes[0x56..0x58].copy_from_slice(&characteristics.to_le_bytes());
    let optional = 0x58;
    bytes[optional..optional + 2].copy_from_slice(&0x020b_u16.to_le_bytes());
    bytes[optional + 68..optional + 70].copy_from_slice(&2_u16.to_le_bytes());
    bytes[optional + 108..optional + 112].copy_from_slice(&16_u32.to_le_bytes());
    // The export section at RVA 0x1000, file offset 0x200.
    let base = 0x1000_u32;
    let count = exports.len() as u32;
    let names_rva = base + 40;
    let ordinals_rva = names_rva + 4 * count;
    let functions_rva = ordinals_rva + 2 * count;
    let mut strings_rva = functions_rva + 4 * count;
    let mut section = vec![0_u8; 40];
    section[20..24].copy_from_slice(&count.to_le_bytes());
    section[24..28].copy_from_slice(&count.to_le_bytes());
    section[28..32].copy_from_slice(&functions_rva.to_le_bytes());
    section[32..36].copy_from_slice(&names_rva.to_le_bytes());
    section[36..40].copy_from_slice(&ordinals_rva.to_le_bytes());
    let mut strings = Vec::new();
    for export in exports {
        section.extend_from_slice(&strings_rva.to_le_bytes());
        strings_rva += export.len() as u32 + 1;
    }
    for index in 0..count as u16 {
        section.extend_from_slice(&index.to_le_bytes());
    }
    for _ in 0..count {
        section.extend_from_slice(&0x2000_u32.to_le_bytes());
    }
    for export in exports {
        strings.extend_from_slice(export.as_bytes());
        strings.push(0);
    }
    section.extend_from_slice(&strings);
    let size = section.len() as u32;
    bytes[optional + 112..optional + 116].copy_from_slice(&base.to_le_bytes());
    bytes[optional + 116..optional + 120].copy_from_slice(&size.to_le_bytes());
    let header = optional + 240;
    bytes[header..header + 6].copy_from_slice(b".edata");
    bytes[header + 8..header + 12].copy_from_slice(&size.to_le_bytes());
    bytes[header + 12..header + 16].copy_from_slice(&base.to_le_bytes());
    bytes[header + 16..header + 20].copy_from_slice(&size.to_le_bytes());
    bytes[header + 20..header + 24].copy_from_slice(&0x200_u32.to_le_bytes());
    bytes.extend_from_slice(&section);
    bytes
}

fn pe_has_expected_subsystem(file: &mut File, offset: u32, path: &Path) -> Result<bool> {
    let subsystem = match path.file_name().and_then(|name| name.to_str()) {
        Some("arcforge.exe") => 2_u16,     // IMAGE_SUBSYSTEM_WINDOWS_GUI
        Some("arcforge-cli.exe") => 3_u16, // IMAGE_SUBSYSTEM_WINDOWS_CUI
        _ => return Ok(true),
    };
    // The PE signature and COFF file header precede the optional header.
    // Subsystem is at byte 68 of the PE32+ optional header.
    file.seek(SeekFrom::Start(u64::from(offset) + 24))?;
    let mut optional = [0_u8; 70];
    file.read_exact(&mut optional)?;
    Ok(optional[..2] == [0x0b, 0x02]
        && u16::from_le_bytes([optional[68], optional[69]]) == subsystem)
}
