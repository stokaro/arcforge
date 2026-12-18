//! Deterministic archive layout for development bundles, with optional macOS signing.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;

use flate2::{Compression, GzBuilder};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;

use crate::variant::Variant;
use crate::{Options, Result};

pub(crate) mod dmg;
pub(crate) mod explorer_preview;
pub(crate) mod macho;
pub(crate) mod msi;
pub(crate) mod quicklook;
pub(crate) mod share;
pub(crate) mod shortcuts;
pub(crate) mod spotlight;
#[cfg(test)]
mod tests;
pub(crate) mod universal;

pub(crate) const DOLPHIN_SERVICE_MENU: &str =
    "share/kio/servicemenus/org.stokaro.arcforge.compress.desktop";
pub(crate) const DOLPHIN_ARCHIVE_MENU: &str =
    "share/kio/servicemenus/org.stokaro.arcforge.archive-actions.desktop";

pub fn run(root: &Path, options: &Options) -> Result<()> {
    crate::notices::run(root)?;
    let manifest = crate::release::Manifest::load(root)?;
    let target = match &options.target {
        Some(target) => target.clone(),
        None => host_target(root)?,
    };
    let delivery = manifest.target(&target)?;
    if delivery.is_universal() {
        return Err(format!(
            "{target} is merged from the bundles of both macOS targets: package those, then run cargo xtask package-universal"
        )
        .into());
    }
    let delivery = &delivery.for_variant(options.variant())?;
    let dist = delivery.variant.delivery_directory(root);
    if options.sign_macos && !target.ends_with("-apple-darwin") {
        return Err("--sign-macos packaging requires a macOS target".into());
    }
    crate::release::remove_if_present(&dist.join(delivery.evidence_filename(&target)))?;
    if let Some(evidence) = delivery.installer_evidence_filename() {
        crate::release::remove_if_present(&dist.join(evidence))?;
    }
    // A failed build must not leave the previous library package beside
    // the new bundle.
    for name in delivery.library_asset_names() {
        crate::release::remove_if_present(&dist.join(name))?;
    }
    let application = delivery.variant.application();
    let mut build = crate::cargo(root);
    build.args(["build", "--locked", "--release", "--target", &target]);
    build.args(["-p", "arcforge"]);
    if delivery.cli.is_some() {
        build.args(["-p", "arcforge-cli"]);
    }
    for helper in delivery.helpers().iter().filter(|helper| !helper.alone) {
        build.args(["-p", helper.package]);
    }
    for library in delivery.libraries() {
        build.args(["-p", library.package]);
    }
    // The C library of #397, compiled with the bundle so that it is the
    // same variant and reports the same capabilities.
    if delivery.library_stem().is_some() {
        build.args(["-p", crate::library::PACKAGE]);
    }
    if target.contains("apple") {
        if delivery.variant.has_quick_look_extension() {
            build.args(["-p", quicklook::PACKAGE]);
        }
        if delivery.variant.has_spotlight_importer() {
            build.args(["-p", spotlight::PACKAGE]);
        }
        if delivery.variant.has_share_extension() {
            build.args(["-p", share::PACKAGE]);
        }
        if delivery.variant.has_shortcuts_extension() {
            build.args(["-p", shortcuts::PACKAGE]);
        }
        // The published minimum is the one the linker records, so the
        // check below can hold every executable to it.
        build.env("MACOSX_DEPLOYMENT_TARGET", delivery.minimum_macos()?);
    }
    delivery
        .variant
        .configure(root, Some(&target), &mut build)?;
    crate::run(&mut build)?;
    for helper in delivery.helpers().iter().filter(|helper| helper.alone) {
        let mut alone = crate::cargo(root);
        alone.args(["build", "--locked", "--release", "--target", &target]);
        alone.args(["-p", helper.package]);
        delivery
            .variant
            .configure(root, Some(&target), &mut alone)?;
        crate::run(&mut alone)?;
    }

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
    let binary_dir = delivery
        .variant
        .target_directory(&target_dir)
        .join(&target)
        .join("release");
    let suffix = if target.contains("windows") {
        ".exe"
    } else {
        ""
    };
    for (name, destination) in [
        ("arcforge", Some(&delivery.gui)),
        ("arcforge-cli", delivery.cli.as_ref()),
    ] {
        let Some(destination) = destination else {
            continue;
        };
        let source = binary_dir.join(format!("{name}{suffix}"));
        verify_packaged_binary(&source, delivery)?;
        copy_file(&source, &staging.join(destination))?;
    }
    for helper in delivery.helpers() {
        let source = binary_dir.join(helper.file);
        verify_packaged_binary(&source, delivery)?;
        copy_file(&source, &staging.join(helper.file))?;
    }
    for library in delivery.libraries() {
        let source = binary_dir.join(library.file);
        verify_library(&source, &target, library.exports)?;
        copy_file(&source, &staging.join(library.file))?;
    }
    for (source, destination) in application_icon_files(&target, delivery.variant) {
        copy_file(&root.join(source), &staging.join(destination))?;
    }
    if target.contains("apple") {
        let app = staging.join(application.bundle).join("Contents");
        fs::create_dir_all(app.join("Resources"))?;
        if let Some(cli) = &delivery.cli {
            let bundled_cli = app.join("MacOS/arcforge-cli");
            if staging.join(cli) != bundled_cli {
                copy_file(&staging.join(cli), &bundled_cli)?;
            }
        }
        fs::write(
            app.join("Info.plist"),
            macos_bundle_info_plist(delivery.variant, delivery.minimum_macos()?),
        )?;
        if delivery.variant.has_quick_look_extension() {
            quicklook::stage(&binary_dir, &staging, delivery)?;
        }
        if delivery.variant.has_spotlight_importer() {
            spotlight::stage(&binary_dir, &staging, delivery)?;
        }
        if delivery.variant.has_share_extension() {
            share::stage(&binary_dir, &staging, delivery)?;
        }
        if delivery.variant.has_shortcuts_extension() {
            shortcuts::build(root, &binary_dir, &target)?;
            shortcuts::stage(&binary_dir, &staging, delivery)?;
        }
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
        if delivery.variant.sandboxed() {
            app_store_bundle_text(version, delivery)
        } else {
            development_bundle_text(version, delivery)
        },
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
        let resources = staging.join(application.contents("Resources"));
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
    }

    // Fail before writing the archive on a missing, damaged or foreign
    // component, and, where this host runs the target, on a backend that
    // was not compiled in or a crate that drifted from Cargo.lock.
    let check = || -> Result<()> {
        crate::variant::verify_bundle(&staging, delivery)?;
        crate::release::backends::check_components(&staging, delivery)?;
        crate::release::exclusions::check(root, &staging, delivery)?;
        let host = host_target(root)?;
        if delivery.cli.is_some() && execution(&host, &target).is_some() {
            crate::release::backends::probe(root, &staging, delivery, &host)?;
        }
        Ok(())
    };
    // Check the sandboxed bundle's components and variant before signing.
    if delivery.variant.sandboxed() {
        check()?;
    }
    if target.contains("apple") {
        // Sign last: every file of the app is in place.
        quicklook::sign_ad_hoc(root, &staging, delivery)?;
    }

    if options.sign_macos {
        crate::release::macos_signing::sign(root, &staging)?;
    }

    if !delivery.variant.sandboxed() {
        check()?;
    }

    fs::create_dir_all(&dist)?;
    write_archive(&staging, delivery, &dist)?;
    crate::library::package(
        root,
        delivery,
        &binary_dir,
        &staging,
        &target_dir.join("arcforge-package"),
        &dist,
    )?;
    if let Some(installer) = delivery.installer_filename() {
        let output = dist.join(installer);
        msi::build(
            root,
            &target,
            &staging,
            &staging.join(delivery.cli()?),
            msi::Variant::default(),
            &msi::product_version(version)?,
            &output,
        )?;
        write_checksum(&output)?;
    }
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

/// Write the bundle's archive from its staging folder, complete or not at
/// all, with its checksum file.
fn write_archive(staging: &Path, delivery: &crate::release::Target, dist: &Path) -> Result<()> {
    let extension = delivery.archive.as_str();
    let archive = dist.join(delivery.filename());
    let temporary_archive = archive.with_extension(format!("{extension}.partial"));
    if extension == "tar.gz" {
        write_tar(staging, &delivery.stem(), &temporary_archive)?;
    } else {
        write_zip(staging, &delivery.stem(), &temporary_archive)?;
    }
    if archive.exists() {
        fs::remove_file(&archive)?;
    }
    fs::rename(&temporary_archive, &archive)?;
    write_checksum(&archive)
}

/// Write `<file>.sha256` in the `sha256sum` format beside a release asset.
pub(crate) fn write_checksum(path: &Path) -> Result<()> {
    let digest = hash_file(path)?;
    let filename = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("invalid release asset filename")?;
    fs::write(
        path.with_file_name(format!("{filename}.sha256")),
        format!("{digest}  {filename}\n"),
    )?;
    println!("Created {}\nSHA-256 {digest}", path.display());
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

pub(crate) fn development_bundle_text(version: &str, delivery: &crate::release::Target) -> String {
    let target = &delivery.target;
    let installation = if target.contains("apple") {
        "Development bundle, signed ad hoc and not notarized; not a production installer.\nArcForge.app contains a Quick Look preview extension for the archive formats ArcForge reads. macOS registers it with the app, and System Settings can turn it off. Moved to Applications, the app is offered in Open With for those formats without replacing any default app; see docs/install-macos.md.\nOn macOS 15 and later, Shortcuts offers ArcForge's Create Archive, Extract Archive and Test Archive actions once the app has been opened."
    } else {
        "Unsigned development bundle, not a production installer.\nNo file associations, shell extensions, signing or notarization are installed."
    };
    let (edition, left_out) = if delivery.variant == Variant::Free {
        (
            ", free edition",
            "The free edition of the application opens and extracts every format that ArcForge reads and creates ZIP and TAR archives. docs/install-macos.md lists what it leaves out. arcforge-cli is complete.\n",
        )
    } else {
        ("", "")
    };
    let mut text = format!(
        "ArcForge {version}{edition}\nTarget: {target}\n\n{installation}\n{left_out}README.md describes the supported operations and limits.\n"
    );
    if target.contains("windows") {
        text.push_str(
            "\narcforge_preview.dll is the Explorer preview pane handler for the archive formats ArcForge lists. It is not registered.\nTo add it for the current user, run: regsvr32 arcforge_preview.dll\nTo remove it, run: regsvr32 /u arcforge_preview.dll\nRegistration records the DLL's path; remove it before moving or deleting this folder.\n",
        );
    }
    text
}

fn app_store_bundle_text(version: &str, delivery: &crate::release::Target) -> String {
    let target = &delivery.target;
    if delivery.variant == Variant::UnpackerFree {
        return format!(
            "ArcForge Unpacker Free {version}\nTarget: {target}\n\nDevelopment bundle of the sandboxed Mac App Store application, signed ad hoc; not a release and not for distribution.\nIt opens ZIP archives and TAR archives in gzip, previews their files and extracts them. It creates and changes no archive and opens no encrypted one; docs/unpacker-free.md lists what it leaves out.\nOpened on a Mac, ArcForge Unpacker Free.app creates a sandbox container of its own in the user's Library. Test it on a disposable machine; see docs/mac-app-store-capabilities.md.\n"
        );
    }
    format!(
        "ArcForge {version}, App Store variant\nTarget: {target}\n\nDevelopment bundle of the sandboxed Mac App Store application, signed ad hoc; not a release and not for distribution.\nOpened on a Mac, ArcForge.app creates a sandbox container in the user's Library. Test it on a disposable machine; see docs/mac-app-store-capabilities.md.\nThe bundle contains ArcForge and its Quick Look extension. The direct distributions include the command-line tool.\n"
    )
}

/// The app's Info.plist. `minimum` is the target's minimum macOS.
pub(crate) fn macos_bundle_info_plist(variant: Variant, minimum: &str) -> String {
    let crate::variant::Application {
        identifier,
        name,
        icon,
        ..
    } = variant.application();
    let version = crate::release::VERSION;
    let numeric_version = version
        .split_once('-')
        .map_or(version, |(number, _)| number);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>CFBundleIdentifier</key><string>{identifier}</string>\n<key>CFBundleName</key><string>{name}</string>\n<key>CFBundleDisplayName</key><string>{name}</string>\n<key>CFBundleExecutable</key><string>arcforge</string>\n<key>CFBundleIconFile</key><string>{icon}.icns</string>\n<key>CFBundleIconName</key><string>{icon}</string>\n<key>CFBundlePackageType</key><string>APPL</string>\n<key>CFBundleShortVersionString</key><string>{numeric_version}</string>\n<key>CFBundleVersion</key><string>{numeric_version}</string>\n<key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>\n<key>LSMinimumSystemVersion</key><string>{minimum}</string>\n<key>NSHighResolutionCapable</key><true/>\n{}{}{}</dict></plist>\n",
        quicklook::document_types_plist(variant),
        quicklook::imported_types_plist(variant),
        finder_services_plist(variant, name)
    )
}

/// Finder provides the selected paths on a Services pasteboard. Keep this
/// registration separate from Open With, which retains its Alternate rank.
/// The App Store edition has them too (#635); Unpacker Free neither
/// compresses nor tests, and is left out.
fn finder_services_plist(variant: Variant, application: &str) -> String {
    if variant == Variant::UnpackerFree {
        return String::new();
    }
    let archive_types = quicklook::CONTENT_TYPES
        .into_iter()
        .filter(|kind| *kind != "com.rarlab.rar-archive")
        .map(|kind| format!("<string>{kind}</string>"))
        .collect::<String>();
    let files_and_folders = "<string>public.data</string><string>public.directory</string>";
    let services = [
        ("Compress with ArcForge", "compress", files_and_folders),
        ("Extract with ArcForge", "extract", &archive_types),
        ("Test with ArcForge", "test", &archive_types),
    ]
    .into_iter()
    .map(|(title, intent, types)| {
        format!(
            "<dict><key>NSMenuItem</key><dict><key>default</key><string>{title}</string></dict>\n\
             <key>NSMessage</key><string>archiveFileService</string>\n\
             <key>NSPortName</key><string>{application}</string>\n\
             <key>NSUserData</key><string>{intent}</string>\n\
             <key>NSRequiredContext</key><dict><key>NSApplicationIdentifier</key><string>com.apple.finder</string></dict>\n\
             <key>NSSendFileTypes</key><array>{types}</array></dict>\n"
        )
    })
    .collect::<String>();
    format!("<key>NSServices</key><array>\n{services}</array>\n")
}

/// Files installed beside the executable or in its native application bundle.
pub(crate) fn application_icon_files(
    target: &str,
    variant: Variant,
) -> &'static [(&'static str, &'static str)] {
    if target.contains("apple") && variant == Variant::UnpackerFree {
        // The Dock shows the bundle's icon while it runs.
        &[
            (
                "assets/brand/unpacker/ArcForgeUnpackerFree.icns",
                "ArcForge Unpacker Free.app/Contents/Resources/ArcForgeUnpackerFree.icns",
            ),
            (
                "assets/brand/unpacker/Assets.car",
                "ArcForge Unpacker Free.app/Contents/Resources/Assets.car",
            ),
        ]
    } else if target.contains("apple") {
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
                "assets/brand/org.stokaro.arcforge.compress.desktop",
                DOLPHIN_SERVICE_MENU,
            ),
            (
                "assets/brand/org.stokaro.arcforge.archive-actions.desktop",
                DOLPHIN_ARCHIVE_MENU,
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
    // The universal bundle runs natively on either kind of Mac. Whether an
    // x86_64 host is an Intel Mac and not Rosetta 2 is checked separately
    // (release::universal::machine).
    if host == target || target == crate::release::UNIVERSAL && host.ends_with("-apple-darwin") {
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

pub(crate) fn copy_file(source: &Path, destination: &Path) -> Result<()> {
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
    // KIO requires execute permission before it will run a service-menu action.
    if path.ends_with(DOLPHIN_SERVICE_MENU) || path.ends_with(DOLPHIN_ARCHIVE_MENU) {
        return 0o755;
    }
    if matches!(
        path.file_name().and_then(|name| name.to_str()),
        Some(
            "arcforge"
                | "arcforge-cli"
                | "arcforge.exe"
                | "arcforge-cli.exe"
                | "arcforge-sfx.exe"
                | "arcforge-alert-gtk"
                | "arcforge-quicklook"
                | "arcforge-share"
                | "arcforge-shortcuts"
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
    if target.contains("apple") {
        return macho::verify_architectures(path, target);
    }
    let mut file = File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut header = [0_u8; 64];
    file.read_exact(&mut header)?;
    let arm = target.starts_with("aarch64");
    let matches = if target.contains("linux") {
        header.starts_with(b"\x7fELF")
            && header[4] == 2
            && header[5] == 1
            && u16::from_le_bytes([header[18], header[19]]) == if arm { 183 } else { 62 }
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
    verify_complete(path, &target.target)?;
    if let Some(minimum) = &target.minimum_macos {
        let gui = path.file_name().is_some_and(|name| name == "arcforge");
        // The Shortcuts extension has a minimum of its own
        // (docs/decisions/shortcuts.md).
        let minimum = if path
            .file_name()
            .is_some_and(|name| name == shortcuts::EXECUTABLE)
        {
            shortcuts::MINIMUM_MACOS
        } else {
            minimum
        };
        verify_macos_executable(path, minimum, gui)?;
    }
    if target.target.contains("windows") {
        verify_static_runtime(&read_image(path)?, path)?;
    }
    if target.target.contains("linux") {
        verify_linux_libraries(path)?;
    }
    Ok(())
}

/// glibc and libgcc, which every Linux system ArcForge supports has.
const LINUX_RUNTIME: [&str; 8] = [
    "libc.so.6",
    "libm.so.6",
    "libgcc_s.so.1",
    "libdl.so.2",
    "libpthread.so.0",
    "librt.so.1",
    "ld-linux-x86-64.so.2",
    "ld-linux-aarch64.so.1",
];

/// GTK 4 and libadwaita with the libraries GTK 4 itself loads: the runtime
/// prerequisites docs/development.md lists for the GTK alert helper only.
const LINUX_GTK_RUNTIME: [&str; 7] = [
    "libgtk-4.so.1",
    "libadwaita-1.so.0",
    "libpango-1.0.so.0",
    "libgdk_pixbuf-2.0.so.0",
    "libgio-2.0.so.0",
    "libgobject-2.0.so.0",
    "libglib-2.0.so.0",
];

/// Reject a Linux executable that loads a library a user's system may
/// lack: anything beyond glibc and libgcc (and, for the GTK helper, its
/// documented GTK 4 and libadwaita runtime), or a library search path
/// recorded at build time.
pub(crate) fn verify_linux_libraries(path: &Path) -> Result<()> {
    let (needed, search) =
        elf_dynamic(&read_image(path)?).map_err(|error| format!("{}: {error}", path.display()))?;
    if let Some(search) = search.first() {
        return Err(format!(
            "{} searches {search} for libraries (RPATH or RUNPATH), which a user's system does not have",
            path.display()
        )
        .into());
    }
    let helper = path
        .file_name()
        .is_some_and(|name| name == "arcforge-alert-gtk");
    if let Some(library) = needed.iter().find(|library| {
        !LINUX_RUNTIME.contains(&library.as_str())
            && !(helper && LINUX_GTK_RUNTIME.contains(&library.as_str()))
    }) {
        return Err(format!(
            "{} loads {library}, which the bundle does not ship and docs/development.md does not list as a runtime prerequisite",
            path.display()
        )
        .into());
    }
    Ok(())
}

/// The DT_NEEDED libraries and the DT_RPATH and DT_RUNPATH entries of a
/// 64-bit little-endian ELF image, read with checked offsets.
pub(crate) fn elf_dynamic(bytes: &[u8]) -> Result<(Vec<String>, Vec<String>)> {
    let mut needed = Vec::new();
    let mut search = Vec::new();
    for (tag, value) in elf_dynamic_strings(bytes)? {
        match tag {
            1 => needed.push(value),
            15 | 29 => search.push(value),
            _ => {}
        }
    }
    Ok((needed, search))
}

/// The DT_SONAME of a 64-bit little-endian ELF shared library.
pub(crate) fn elf_soname(bytes: &[u8]) -> Result<Option<String>> {
    Ok(elf_dynamic_strings(bytes)?
        .into_iter()
        .find_map(|(tag, value)| (tag == 14).then_some(value)))
}

/// The dynamic entries whose value is a string (DT_NEEDED, DT_SONAME,
/// DT_RPATH and DT_RUNPATH), with their tags.
fn elf_dynamic_strings(bytes: &[u8]) -> Result<Vec<(u64, String)>> {
    let field = |offset: usize, size: usize| -> Result<u64> {
        let slice = bytes
            .get(offset..offset.checked_add(size).ok_or("ELF offset overflow")?)
            .ok_or("truncated ELF header")?;
        let mut value = [0_u8; 8];
        value[..size].copy_from_slice(slice);
        Ok(u64::from_le_bytes(value))
    };
    let offset = |value: u64| usize::try_from(value).map_err(|_| "ELF offset overflow");
    let table = offset(field(0x20, 8)?)?;
    let entry = offset(field(0x36, 2)?)?;
    let mut loads = Vec::new();
    let mut dynamic = None;
    for index in 0..field(0x38, 2)? as usize {
        let header = table + index * entry;
        let kind = field(header, 4)?;
        let (file, address, size) = (
            field(header + 8, 8)?,
            field(header + 16, 8)?,
            field(header + 32, 8)?,
        );
        match kind {
            1 => loads.push((address, file, size)),
            2 => dynamic = Some((offset(file)?, offset(size)?)),
            _ => {}
        }
    }
    let Some((start, size)) = dynamic else {
        return Ok(Vec::new());
    };
    let mut entries = Vec::new();
    for at in (start..start + size).step_by(16) {
        let (tag, value) = (field(at, 8)?, field(at + 8, 8)?);
        if tag == 0 {
            break;
        }
        entries.push((tag, value));
    }
    let strings = entries
        .iter()
        .find(|(tag, _)| *tag == 5)
        .and_then(|(_, address)| {
            loads.iter().find_map(|(start, file, size)| {
                (*start..start + size)
                    .contains(address)
                    .then(|| file + (address - start))
            })
        })
        .ok_or("no dynamic string table")?;
    let string = |index: u64| -> Result<String> {
        let at = offset(strings.checked_add(index).ok_or("ELF offset overflow")?)?;
        let tail = bytes.get(at..).ok_or("string beyond the file")?;
        let end = tail
            .iter()
            .take(4096)
            .position(|byte| *byte == 0)
            .ok_or("unterminated string")?;
        Ok(String::from_utf8(tail[..end].to_vec())?)
    };
    let mut strings = Vec::new();
    for (tag, value) in entries {
        if matches!(tag, 1 | 14 | 15 | 29) {
            strings.push((tag, string(value)?));
        }
    }
    Ok(strings)
}

/// Reject an executable or library cut short, for example by an
/// interrupted copy: the file must hold every byte its headers place in it
/// (the ELF section and program header tables, the Mach-O segments, the
/// PE section data).
pub(crate) fn verify_complete(path: &Path, target: &str) -> Result<()> {
    let length = fs::metadata(path)?.len();
    let extent = if target.contains("linux") {
        let mut header = [0_u8; 64];
        File::open(path)?.read_exact(&mut header)?;
        let word =
            |offset: usize| u64::from(u16::from_le_bytes([header[offset], header[offset + 1]]));
        let long = |offset: usize| {
            u64::from_le_bytes(header[offset..offset + 8].try_into().unwrap_or_default())
        };
        let table = |offset: u64, size: u64, count: u64| offset.checked_add(size * count);
        table(long(0x28), word(0x3a), word(0x3c))
            .zip(table(long(0x20), word(0x36), word(0x38)))
            .map(|(sections, programs)| sections.max(programs))
            .ok_or_else(|| format!("{} has an invalid ELF header", path.display()))?
    } else if target.contains("apple") {
        for (slice, image) in macho::MachO::read_all(path)? {
            if image.extent > slice.size {
                return Err(format!(
                    "{} is truncated: its {} headers place data up to byte {}, but the code has {} bytes",
                    path.display(),
                    macho::architecture(slice.cpu)?.1,
                    image.extent,
                    slice.size
                )
                .into());
            }
        }
        return Ok(());
    } else {
        PeImage::parse(&read_image(path)?)
            .and_then(|image| image.extent())
            .map_err(|error| format!("{}: {error}", path.display()))?
    };
    if extent > length {
        return Err(format!(
            "{} is truncated: its headers place data up to byte {extent}, but the file has {length} bytes",
            path.display()
        )
        .into());
    }
    Ok(())
}

/// The largest Windows image the package checks read whole.
const IMAGE_LIMIT: u64 = 256 * 1024 * 1024;

fn read_image(path: &Path) -> Result<Vec<u8>> {
    let file = File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(IMAGE_LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > IMAGE_LIMIT {
        return Err(format!("{} is larger than {IMAGE_LIMIT} bytes", path.display()).into());
    }
    Ok(bytes)
}

/// The DLLs of the Visual C++ runtime. ArcForge links it statically
/// (`.cargo/config.toml`), so a clean Windows needs no Redistributable; a
/// binary that imports one of these would fail to start there.
fn is_dynamic_c_runtime(dll: &str) -> bool {
    let dll = dll.to_ascii_lowercase();
    [
        "vcruntime",
        "msvcp",
        "msvcr",
        "ucrtbase",
        "api-ms-win-crt-",
        "concrt",
        "vccorlib",
        "vcomp",
    ]
    .iter()
    .any(|prefix| dll.starts_with(prefix))
}

/// Reject a Windows image that loads the C runtime from a DLL.
pub(crate) fn verify_static_runtime(bytes: &[u8], path: &Path) -> Result<()> {
    let imports = pe_imports(bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    let runtime: Vec<_> = imports
        .iter()
        .filter(|dll| is_dynamic_c_runtime(dll))
        .collect();
    if runtime.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} imports the C runtime from {runtime:?}; build with the static runtime from .cargo/config.toml so it starts without the Visual C++ Redistributable",
            path.display()
        )
        .into())
    }
}

/// The macOS SDK the GUI must be linked against for AppKit's current
/// toolbar appearance.
const MINIMUM_GUI_SDK_MAJOR: u32 = 26;

/// Hold a macOS executable, each slice of a universal one, to the published
/// minimum: the linker recorded exactly that deployment target, and it loads
/// only libraries in macOS's own locations, nothing a user would have to
/// install. That a system framework exists on the minimum release is the
/// audit's job (see docs/decisions/macos-dmg.md). The GUI must also be
/// linked against a current SDK.
pub(crate) fn verify_macos_executable(path: &Path, minimum: &str, gui: bool) -> Result<()> {
    macho::MachO::read_all(path)?
        .iter()
        .try_for_each(|(_, image)| verify_macos_image(path, image, minimum, gui))
}

fn verify_macos_image(path: &Path, macho: &macho::MachO, minimum: &str, gui: bool) -> Result<()> {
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

/// Check a Windows DLL: the target's machine, the DLL flag, `exports` and
/// a statically linked C runtime.
pub(crate) fn verify_library(path: &Path, target: &str, exports: &[&str]) -> Result<()> {
    verify_binary(path, target)?;
    verify_complete(path, target)?;
    let bytes = read_image(path)?;
    let names = pe_exports(&bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    let missing: Vec<_> = exports
        .iter()
        .filter(|export| !names.iter().any(|name| name == *export))
        .collect();
    if !missing.is_empty() {
        return Err(format!("{} does not export {missing:?}", path.display()).into());
    }
    verify_static_runtime(&bytes, path)
}

/// The headers of a PE32+ image, read with checked offsets.
struct PeImage<'a> {
    bytes: &'a [u8],
    characteristics: u16,
    optional: usize,
    sections: usize,
    section_table: usize,
}

impl<'a> PeImage<'a> {
    fn parse(bytes: &'a [u8]) -> Result<Self> {
        let mut image = Self {
            bytes,
            characteristics: 0,
            optional: 0,
            sections: 0,
            section_table: 0,
        };
        let pe = image.u32_at(60)? as usize;
        if bytes.get(pe..pe.checked_add(4).ok_or("PE offset overflow")?) != Some(b"PE\0\0") {
            return Err("no PE signature".into());
        }
        let coff = pe + 4;
        image.sections = usize::from(image.u16_at(coff + 2)?);
        let optional_size = usize::from(image.u16_at(coff + 16)?);
        image.characteristics = image.u16_at(coff + 18)?;
        image.optional = coff + 20;
        image.section_table = image.optional + optional_size;
        if image.u16_at(image.optional)? != 0x020b {
            return Err("not a PE32+ image".into());
        }
        Ok(image)
    }

    fn u16_at(&self, offset: usize) -> Result<u16> {
        let field = self
            .bytes
            .get(offset..offset.checked_add(2).ok_or("PE offset overflow")?)
            .ok_or("truncated PE header")?;
        Ok(u16::from_le_bytes(field.try_into()?))
    }

    fn u32_at(&self, offset: usize) -> Result<u32> {
        let field = self
            .bytes
            .get(offset..offset.checked_add(4).ok_or("PE offset overflow")?)
            .ok_or("truncated PE header")?;
        Ok(u32::from_le_bytes(field.try_into()?))
    }

    /// The RVA of data directory `index`, or None when the image has none.
    fn directory(&self, index: usize) -> Result<Option<u32>> {
        if self.u32_at(self.optional + 108)? as usize <= index {
            return Ok(None);
        }
        let rva = self.u32_at(self.optional + 112 + index * 8)?;
        Ok((rva != 0).then_some(rva))
    }

    /// The end of the last section's data in the file.
    fn extent(&self) -> Result<u64> {
        (0..self.sections).try_fold(0_u64, |end, index| {
            let section = self.section_table + index * 40;
            let size = u64::from(self.u32_at(section + 16)?);
            let raw = u64::from(self.u32_at(section + 20)?);
            Ok(end.max(raw + size))
        })
    }

    fn offset_of(&self, rva: u32) -> Result<usize> {
        for index in 0..self.sections {
            let section = self.section_table + index * 40;
            let start = self.u32_at(section + 12)?;
            let size = self.u32_at(section + 16)?;
            let raw = self.u32_at(section + 20)?;
            if rva >= start && rva - start < size {
                return Ok(raw as usize + (rva - start) as usize);
            }
        }
        Err(format!("RVA {rva:#x} is outside every section").into())
    }

    fn name_at(&self, rva: u32) -> Result<String> {
        let start = self.offset_of(rva)?;
        let tail = self.bytes.get(start..).ok_or("name beyond the file")?;
        let end = tail
            .iter()
            .take(512)
            .position(|byte| *byte == 0)
            .ok_or("unterminated name")?;
        Ok(String::from_utf8(tail[..end].to_vec())?)
    }
}

/// The names a PE32+ DLL exports.
pub(crate) fn pe_exports(bytes: &[u8]) -> Result<Vec<String>> {
    const IMAGE_FILE_DLL: u16 = 0x2000;
    let image = PeImage::parse(bytes)?;
    if image.characteristics & IMAGE_FILE_DLL == 0 {
        return Err("not a DLL".into());
    }
    let Some(export_rva) = image.directory(0)? else {
        return Ok(Vec::new());
    };
    let directory = image.offset_of(export_rva)?;
    let count = image.u32_at(directory + 24)?;
    if count > 65_536 {
        return Err("implausible export count".into());
    }
    let names = image.offset_of(image.u32_at(directory + 32)?)?;
    (0..count as usize)
        .map(|index| image.name_at(image.u32_at(names + index * 4)?))
        .collect()
}

/// The DLLs a PE32+ image imports, loaded at start or on first use.
pub(crate) fn pe_imports(bytes: &[u8]) -> Result<Vec<String>> {
    const IMPORT: usize = 1;
    const DELAY_IMPORT: usize = 13;
    const LIMIT: usize = 4096;
    let image = PeImage::parse(bytes)?;
    let mut names = Vec::new();
    // IMAGE_IMPORT_DESCRIPTOR: 20 bytes, the DLL name's RVA at 12; a zero
    // descriptor ends the table. ImgDelayDescr: 32 bytes, the name at 4.
    for (index, size, name_field) in [(IMPORT, 20, 12), (DELAY_IMPORT, 32, 4)] {
        let Some(rva) = image.directory(index)? else {
            continue;
        };
        let table = image.offset_of(rva)?;
        for entry in 0..=LIMIT {
            if entry == LIMIT {
                return Err("implausible import count".into());
            }
            let descriptor = table + entry * size;
            let name = image.u32_at(descriptor + name_field)?;
            if name == 0 {
                break;
            }
            names.push(image.name_at(name)?);
        }
    }
    Ok(names)
}

/// A minimal PE32+ image with one section of exports, for tests.
#[cfg(test)]
pub(crate) fn library_fixture(arm: bool, exports: &[&str], dll: bool) -> Vec<u8> {
    image_fixture(arm, exports, &[], dll)
}

/// A minimal PE32+ image with one section of exports and imports, for
/// tests: the export directory, then the import descriptors, then names.
#[cfg(test)]
pub(crate) fn image_fixture(arm: bool, exports: &[&str], imports: &[&str], dll: bool) -> Vec<u8> {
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
    // The section at RVA 0x1000, file offset 0x200.
    let base = 0x1000_u32;
    let count = exports.len() as u32;
    let names_rva = base + 40;
    let ordinals_rva = names_rva + 4 * count;
    let functions_rva = ordinals_rva + 2 * count;
    let imports_rva = functions_rva + 4 * count;
    let mut strings_rva = imports_rva + 20 * (imports.len() as u32 + 1);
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
        strings.extend_from_slice(export.as_bytes());
        strings.push(0);
    }
    for index in 0..count as u16 {
        section.extend_from_slice(&index.to_le_bytes());
    }
    for _ in 0..count {
        section.extend_from_slice(&0x2000_u32.to_le_bytes());
    }
    for import in imports {
        let mut descriptor = [0_u8; 20];
        descriptor[12..16].copy_from_slice(&strings_rva.to_le_bytes());
        section.extend_from_slice(&descriptor);
        strings_rva += import.len() as u32 + 1;
        strings.extend_from_slice(import.as_bytes());
        strings.push(0);
    }
    section.extend_from_slice(&[0_u8; 20]);
    section.extend_from_slice(&strings);
    let size = section.len() as u32;
    if !exports.is_empty() {
        bytes[optional + 112..optional + 116].copy_from_slice(&base.to_le_bytes());
        bytes[optional + 116..optional + 120].copy_from_slice(&size.to_le_bytes());
    }
    if !imports.is_empty() {
        bytes[optional + 120..optional + 124].copy_from_slice(&imports_rva.to_le_bytes());
        bytes[optional + 124..optional + 128]
            .copy_from_slice(&(20 * (imports.len() as u32 + 1)).to_le_bytes());
    }
    let header = optional + 240;
    bytes[header..header + 6].copy_from_slice(b".rdata");
    bytes[header + 8..header + 12].copy_from_slice(&size.to_le_bytes());
    bytes[header + 12..header + 16].copy_from_slice(&base.to_le_bytes());
    bytes[header + 16..header + 20].copy_from_slice(&size.to_le_bytes());
    bytes[header + 20..header + 24].copy_from_slice(&0x200_u32.to_le_bytes());
    bytes.extend_from_slice(&section);
    bytes
}

fn pe_has_expected_subsystem(file: &mut File, offset: u32, path: &Path) -> Result<bool> {
    let subsystem = match path.file_name().and_then(|name| name.to_str()) {
        Some("arcforge.exe") => 2_u16, // IMAGE_SUBSYSTEM_WINDOWS_GUI
        // IMAGE_SUBSYSTEM_WINDOWS_CUI: the self-extracting program runs in
        // a console window too.
        Some("arcforge-cli.exe" | "arcforge-sfx.exe") => 3_u16,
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
