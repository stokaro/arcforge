use super::*;
use std::io::Write;

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

#[test]
fn failed_native_retry_removes_previous_success_evidence() -> Result<()> {
    let workspace = crate::workspace_root()?;
    let manifest = Manifest::load(&workspace)?;
    let host = crate::package::host_target(&workspace)?;
    let target = manifest.target(&host)?;
    let directory = Directory::new()?;
    let root = directory.0.join("source");
    let dist = directory.0.join("dist");
    fs::create_dir_all(root.join("release"))?;
    fs::create_dir(&dist)?;
    fs::copy(
        workspace.join("rust-toolchain.toml"),
        root.join("rust-toolchain.toml"),
    )?;
    fs::copy(
        workspace.join("release/targets.json"),
        root.join("release/targets.json"),
    )?;
    fs::write(dist.join(target.filename()), b"incomplete bundle")?;
    fs::write(
        dist.join(format!("{}.sha256", target.filename())),
        format!("{}  {}\n", "0".repeat(64), target.filename()),
    )?;
    let evidence = dist.join(target.evidence_filename(&host));
    fs::write(&evidence, b"old successful evidence")?;
    let options = Options {
        target: Some(host),
        directory: Some(dist),
        ..Options::default()
    };
    let error = verify_package(&root, &options).unwrap_err();
    assert!(error.to_string().contains("checksum mismatch"), "{error}");
    assert!(
        !evidence.exists(),
        "failed retry must invalidate earlier success"
    );
    Ok(())
}

fn fixture_root(path: &Path) -> Result<()> {
    fs::create_dir_all(path.join("licenses"))?;
    fs::create_dir_all(path.join("docs"))?;
    fs::create_dir_all(path.join("crates/ffi/include"))?;
    for filename in [
        "LICENSE",
        "NOTICE",
        "THIRD_PARTY_NOTICES.md",
        "README.md",
        "licenses/example.txt",
        crate::licensing::POLYFORM_STRICT_TEXT,
        "docs/example.md",
        "docs/library.md",
        crate::library::HEADER,
    ] {
        fs::write(path.join(filename), format!("fixture {filename}\n"))?;
    }
    for target in ["apple", "linux", "windows"] {
        for variant in [Variant::Full, Variant::UnpackerFree] {
            for (source, _) in crate::package::application_icon_files(target, variant) {
                let icon = path.join(&source);
                fs::create_dir_all(icon.parent().unwrap())?;
                fs::write(icon, format!("fixture {source}\n"))?;
            }
        }
    }
    Ok(())
}

fn mac_fixture_code(name: &str, cpu: u32, variant: Variant) -> String {
    // The Spotlight importer's library names the factory it exports.
    let factory = if name == crate::package::spotlight::EXECUTABLE {
        "_MetadataImporterPluginFactory;"
    } else {
        ""
    };
    format!(
        "{name} for {cpu:#x};arcforge-build-variant={};{factory}",
        variant.name()
    )
}

/// A Mach-O fixture: the same code for a file and an architecture wherever
/// it is, with a signature of its own per target.
fn mac_executable(target: &str, path: &Path, variant: Variant) -> Vec<u8> {
    use crate::package::macho::{CPU_ARM64, CPU_X86_64, fixtures};
    let name = path.file_name().unwrap().to_string_lossy();
    // The Shortcuts extension runs on macOS 15 and later, and the application from
    // the App Store on macOS 12.
    let minimum = if name == crate::package::shortcuts::EXECUTABLE {
        0x000f_0000
    } else if variant.minimum_macos() == Some("12.0") {
        0x000c_0000
    } else {
        0x000b_0000
    };
    let image = |cpu: u32| {
        fixtures::signed_for(
            cpu,
            minimum,
            mac_fixture_code(&name, cpu, variant).as_bytes(),
            format!("signature of {target}").as_bytes(),
        )
    };
    match target {
        UNIVERSAL => fixtures::universal(&[image(CPU_X86_64), image(CPU_ARM64)]),
        "aarch64-apple-darwin" => image(CPU_ARM64),
        _ => image(CPU_X86_64),
    }
}

fn variant_executable(target: &Target, path: &Path) -> Vec<u8> {
    if target.target.contains("apple") {
        return mac_executable(&target.target, path, target.variant);
    }
    let arm = target.target.starts_with("aarch64") && !path.ends_with("arcforge-sfx-x64.exe");
    // Long enough for a PE optional header up to NumberOfRvaAndSizes.
    let mut bytes = vec![0; 200];
    if target.target.contains("linux") {
        bytes[..6].copy_from_slice(b"\x7fELF\x02\x01");
        bytes[18..20].copy_from_slice(&(if arm { 183_u16 } else { 62_u16 }).to_le_bytes());
    } else {
        bytes[..2].copy_from_slice(b"MZ");
        bytes[60..64].copy_from_slice(&64_u32.to_le_bytes());
        bytes[64..68].copy_from_slice(b"PE\0\0");
        bytes[68..70].copy_from_slice(&(if arm { 0xaa64_u16 } else { 0x8664_u16 }).to_le_bytes());
        bytes[88..90].copy_from_slice(&0x020b_u16.to_le_bytes());
        let subsystem = if path.ends_with("arcforge.exe") {
            2_u16
        } else {
            3_u16
        };
        bytes[156..158].copy_from_slice(&subsystem.to_le_bytes());
    }
    bytes
}

fn fixture_sdk() -> crate::package::quicklook::Sdk {
    crate::package::quicklook::Sdk {
        version: "26.2".into(),
        build: "25C57".into(),
    }
}

fn bundle_fixture(root: &Path, dist: &Path, target: &Target, build: &Value) -> Result<String> {
    let staging = Directory::new()?;
    for filename in [
        "LICENSE",
        "NOTICE",
        "THIRD_PARTY_NOTICES.md",
        "README.md",
        "licenses/example.txt",
        crate::licensing::POLYFORM_STRICT_TEXT,
        "docs/example.md",
        "docs/library.md",
    ] {
        let destination = staging.0.join(filename);
        fs::create_dir_all(destination.parent().unwrap())?;
        fs::copy(root.join(filename), destination)?;
    }
    for relative in target
        .cli
        .iter()
        .chain([&target.gui])
        .map(String::as_str)
        .chain(target.helpers().iter().map(|helper| helper.file))
    {
        let destination = staging.0.join(relative);
        fs::create_dir_all(destination.parent().unwrap())?;
        fs::write(&destination, variant_executable(target, &destination))?;
    }
    for library in target.libraries() {
        fs::write(
            staging.0.join(library.file),
            crate::package::library_fixture(
                target.target.starts_with("aarch64"),
                library.exports,
                true,
            ),
        )?;
    }
    fs::write(
        staging.0.join("BUILD-INFO.json"),
        serde_json::to_vec(build)?,
    )?;
    fs::write(
        staging.0.join("DEPENDENCIES.json"),
        serde_json::to_vec(&json!({"target": target.target}))?,
    )?;
    fs::write(staging.0.join("DEVELOPMENT-BUNDLE.txt"), b"fixture")?;
    for (source, destination) in
        crate::package::application_icon_files(&target.target, target.variant)
    {
        let destination = staging.0.join(destination);
        fs::create_dir_all(destination.parent().unwrap())?;
        fs::copy(root.join(source), destination)?;
    }
    if target.target.contains("apple") {
        let application = target.variant.application();
        let resources = staging.0.join(application.contents("Resources"));
        fs::create_dir_all(resources.join("licenses"))?;
        for filename in [
            "LICENSE",
            "NOTICE",
            "THIRD_PARTY_NOTICES.md",
            "DEPENDENCIES.json",
            "BUILD-INFO.json",
            "licenses/example.txt",
            crate::licensing::POLYFORM_STRICT_TEXT,
        ] {
            fs::copy(staging.0.join(filename), resources.join(filename))?;
        }
        if let Some(cli) = &target.cli {
            let bundled_cli = application.contents("MacOS/afc");
            if *cli != bundled_cli {
                fs::copy(staging.0.join(cli), staging.0.join(bundled_cli))?;
            }
        }
        fs::write(
            staging.0.join(application.contents("Info.plist")),
            crate::package::macos_bundle_info_plist(target.variant, target.minimum_macos()?),
        )?;
        for relative in crate::package::quicklook::bundle_files(target.variant)
            .into_iter()
            .chain(crate::package::spotlight::bundle_files(target.variant))
            .chain(crate::package::share::bundle_files(target.variant))
            .chain(crate::package::shortcuts::bundle_files(target.variant))
        {
            let destination = staging.0.join(relative);
            fs::create_dir_all(destination.parent().unwrap())?;
            fs::write(&destination, b"fixture signature")?;
        }
    }
    if target.target.contains("apple") && target.variant.has_spotlight_importer() {
        let contents = staging
            .0
            .join(crate::package::spotlight::BUNDLE)
            .join("Contents");
        fs::write(
            contents.join("Info.plist"),
            crate::package::spotlight::info_plist(target.minimum_macos()?),
        )?;
        let library = contents
            .join("MacOS")
            .join(crate::package::spotlight::EXECUTABLE);
        fs::write(&library, variant_executable(target, &library))?;
    }
    if target.target.contains("apple") && target.variant.has_share_extension() {
        let extension = staging.0.join(crate::package::share::APPEX);
        fs::write(
            extension.join("Contents/Info.plist"),
            crate::package::share::info_plist(&fixture_sdk(), target.minimum_macos()?),
        )?;
        let executable_path = extension
            .join("Contents/MacOS")
            .join(crate::package::share::EXECUTABLE);
        fs::write(
            &executable_path,
            variant_executable(target, &executable_path),
        )?;
    }
    if target.target.contains("apple") && target.variant.has_shortcuts_extension() {
        let contents = staging
            .0
            .join(crate::package::shortcuts::APPEX)
            .join("Contents");
        fs::write(
            contents.join("Info.plist"),
            crate::package::shortcuts::info_plist(&fixture_sdk()),
        )?;
        fs::write(
            contents.join("Resources/Metadata.appintents/extract.actionsdata"),
            serde_json::to_vec(&crate::package::shortcuts::fixture_actions())?,
        )?;
        let executable_path = contents
            .join("MacOS")
            .join(crate::package::shortcuts::EXECUTABLE);
        fs::write(
            &executable_path,
            variant_executable(target, &executable_path),
        )?;
    }
    if target.target.contains("apple") && target.variant.has_quick_look_extension() {
        let extension = staging.0.join(crate::package::quicklook::APPEX);
        fs::write(
            extension.join("Contents/Info.plist"),
            crate::package::quicklook::info_plist(&fixture_sdk(), target.minimum_macos()?),
        )?;
        let executable_path = extension
            .join("Contents/MacOS")
            .join(crate::package::quicklook::EXECUTABLE);
        fs::write(
            &executable_path,
            variant_executable(target, &executable_path),
        )?;
    }
    fs::create_dir_all(dist)?;
    let inventory = super::msi::bundle_inventory(&staging.0)?;
    let archive = dist.join(target.filename());
    if target.archive == "zip" {
        crate::package::write_zip(&staging.0, &target.stem(), &archive)?;
    } else {
        crate::package::write_tar(&staging.0, &target.stem(), &archive)?;
    }
    let digest = crate::package::hash_file(&archive)?;
    fs::write(
        dist.join(format!("{}.sha256", target.filename())),
        format!("{digest}  {}\n", target.filename()),
    )?;
    // A bundle's native evidence names its preview extension, if it has one.
    let mut evidence = evidence_fixture(target, build, &digest);
    let extensions = super::extensions::records(&staging.0, target)?;
    if !extensions.is_empty() {
        evidence["preview_extensions"] = json!(extensions);
    }
    if target.is_universal() {
        let manifest = Manifest::load(root)?.for_macos_variant(target.variant)?;
        let parts = universal::parts(root, dist, &manifest, Some(COMMIT), false)?;
        evidence["slices"] = json!(universal::compare(&staging.0, &parts)?);
    }
    for host in target.evidence_hosts() {
        record_host(&mut evidence, target, host)?;
        evidence["conformance"] = conformance::passing_section(host)?;
        fs::write(
            dist.join(target.evidence_filename(host)),
            serde_json::to_vec(&evidence)?,
        )?;
    }
    if let (Some(installer), Some(evidence)) = (
        target.installer_filename(),
        target.installer_evidence_filename(),
    ) {
        let msi = dist.join(&installer);
        fs::write(&msi, format!("MSI fixture for {}", target.target))?;
        let msi_digest = crate::package::hash_file(&msi)?;
        fs::write(
            dist.join(format!("{installer}.sha256")),
            format!("{msi_digest}  {installer}\n"),
        )?;
        fs::write(
            dist.join(evidence),
            serde_json::to_vec(&msi_evidence_fixture(
                target,
                build,
                &digest,
                &msi_digest,
                inventory,
            ))?,
        )?;
    }
    library_fixture(root, dist, target, build)?;
    if let Some(image) = target.disk_image_filename() {
        let unpacked = unpack::unpack(&archive, &target.archive, &target.stem())?;
        let app = crate::package::dmg::tree_digest(&unpacked.0.join("ArcForge.app"))?;
        let path = dist.join(&image);
        fs::write(&path, format!("fixture disk image for {}", target.target))?;
        let image_digest = crate::package::hash_file(&path)?;
        fs::write(
            dist.join(format!("{image}.sha256")),
            format!("{image_digest}  {image}\n"),
        )?;
        let mut evidence = disk_image_evidence_fixture(target, build, &image_digest, &digest, &app);
        for host in target.evidence_hosts() {
            record_host(&mut evidence, target, host)?;
            fs::write(
                dist.join(target.disk_image_evidence_filename(host).unwrap()),
                serde_json::to_vec(&evidence)?,
            )?;
        }
    }
    Ok(digest)
}

/// Make evidence say that it was recorded on `host`.
/// The C library package of `target`, its checksum and passing native
/// evidence, as `package` and `verify-library` write them.
fn library_fixture(root: &Path, dist: &Path, target: &Target, build: &Value) -> Result<()> {
    let (Some(stem), Some(filename), Some(evidence)) = (
        target.library_stem(),
        target.library_filename(),
        target.library_evidence_filename(),
    ) else {
        return Ok(());
    };
    let staging = Directory::new()?;
    for file in crate::library::required_files(&target.target) {
        let path = staging.0.join(&file);
        fs::create_dir_all(path.parent().unwrap())?;
        match file.as_str() {
            "include/arcforge.h" => {
                fs::copy(root.join(crate::library::HEADER), &path)?;
            }
            "README.md" => {
                fs::copy(root.join("docs/library.md"), &path)?;
            }
            "LICENSE" | "NOTICE" | "THIRD_PARTY_NOTICES.md" => {
                fs::copy(root.join(&file), &path)?;
            }
            "BUILD-INFO.json" => fs::write(&path, serde_json::to_vec(build)?)?,
            "lib/libarcforge.so" => fs::write(&path, crate::library::LINKER_SCRIPT)?,
            "lib/pkgconfig/arcforge.pc" => fs::write(
                &path,
                crate::library::pkg_config(super::VERSION, &target.target),
            )?,
            _ => fs::write(&path, format!("fixture {file}"))?,
        }
    }
    crate::package::copy_directory(&root.join("licenses"), &staging.0.join("licenses"))?;
    let archive = dist.join(&filename);
    if target.archive == "zip" {
        crate::package::write_zip(&staging.0, &stem, &archive)?;
    } else {
        crate::package::write_tar(&staging.0, &stem, &archive)?;
    }
    let digest = crate::package::hash_file(&archive)?;
    fs::write(
        dist.join(format!("{filename}.sha256")),
        format!("{digest}  {filename}\n"),
    )?;
    let mut programs = json!({
        "c_shared": {"passed": true, "checks": 54},
        "c_static": {"passed": true, "checks": 54},
        "rust": {"passed": true},
    });
    if target.target == "x86_64-unknown-linux-gnu" {
        programs["c_address_sanitizer"] = json!({"passed": true, "checks": 54});
    }
    let mut record = json!({
        "schema_version": 1,
        "evidence_class": "native-library-programs",
        "archive": filename,
        "archive_sha256": digest,
        "build": build,
        "programs": programs,
        "capabilities_match_cli": true,
    });
    for host in target.evidence_hosts() {
        record_host(&mut record, target, host)?;
        fs::write(dist.join(&evidence), serde_json::to_vec(&record)?)?;
    }
    Ok(())
}

fn record_host(evidence: &mut Value, target: &Target, host: &str) -> Result<()> {
    evidence["host_target"] = json!(host);
    if target.is_universal() {
        evidence["machine"] = json!({"apple_silicon": host.starts_with("aarch64")});
    }
    Ok(())
}

/// A source folder and the complete unsigned release built from it.
fn release_fixture(root: &Path, dist: &Path) -> Result<Manifest> {
    fixture_root(root)?;
    fs::create_dir_all(root.join("release"))?;
    fs::copy(
        crate::workspace_root()?.join("release/targets.json"),
        root.join("release/targets.json"),
    )?;
    let manifest = Manifest::load(root)?.for_macos_variant(crate::variant::Variant::Free)?;
    for target in &manifest.targets {
        let build = build_info(&manifest, target, Some(COMMIT), false);
        bundle_fixture(root, dist, target, &build)?;
    }
    universal_fixture(root, dist, &manifest)?;
    Ok(manifest)
}

/// The universal bundle of the per-architecture ones in `dist`.
fn universal_fixture(root: &Path, dist: &Path, manifest: &Manifest) -> Result<()> {
    let parts = universal::parts(root, dist, manifest, Some(COMMIT), false)?;
    let build = universal::build_info(manifest, &parts, Some(COMMIT), false);
    bundle_fixture(root, dist, &manifest.universal, &build)?;
    Ok(())
}

fn msi_evidence_fixture(
    target: &Target,
    build: &Value,
    archive_digest: &str,
    installer_digest: &str,
    mut inventory: Vec<Value>,
) -> Value {
    // PowerShell sorts the installed files its own way.
    inventory.reverse();
    json!({
        "schema_version": 1,
        "evidence_class": super::msi::EVIDENCE_CLASS,
        "installer": target.installer_filename(),
        "installer_sha256": installer_digest,
        "archive": target.filename(),
        "archive_sha256": archive_digest,
        "build": build,
        "host_target": target.target,
        "wix_version": crate::package::msi::WIX_VERSION,
        "product_version": crate::package::msi::product_version(super::VERSION).unwrap(),
        "upgrade_code": crate::package::msi::UPGRADE_CODE,
        "template": if target.target.starts_with("aarch64") { "Arm64;1033" } else { "x64;1033" },
        "os": {"caption": "Microsoft Windows", "build": "26100", "desktop": true},
        "checks": super::msi::REQUIRED.iter().map(|name| json!({
            "name": name, "status": "passed", "skipped": null
        })).collect::<Vec<_>>(),
        "inventory": inventory,
    })
}

/// A check of the MSI evidence. The list grows, so no test counts on a place.
fn check_named<'a>(evidence: &'a mut Value, name: &str) -> &'a mut Value {
    evidence["checks"]
        .as_array_mut()
        .expect("checks")
        .iter_mut()
        .find(|check| check["name"] == name)
        .unwrap_or_else(|| panic!("no check {name}"))
}

fn disk_image_evidence_fixture(
    target: &Target,
    build: &Value,
    digest: &str,
    archive_digest: &str,
    app_digest: &str,
) -> Value {
    json!({
        "schema_version": 1,
        "evidence_class": disk_image::EVIDENCE_CLASS,
        "disk_image": target.disk_image_filename(),
        "disk_image_sha256": digest,
        "archive": target.filename(),
        "archive_sha256": archive_digest,
        "build": build,
        "host_target": target.target,
        "format": crate::package::dmg::FORMAT,
        "file_system": "hfs",
        "volume_name": crate::package::dmg::VOLUME_NAME,
        "root_entries": crate::package::dmg::ROOT_ENTRIES,
        "app_tree_sha256": app_digest,
        "minimum_macos": target.minimum_macos,
        "signature": "ad-hoc",
        "cli_version_stdout_sha256": "0".repeat(64),
    })
}

fn evidence_fixture(target: &Target, build: &Value, digest: &str) -> Value {
    json!({
        "schema_version": EVIDENCE_SCHEMA,
        "backends": backends::passing_section(),
        "conformance": conformance::passing_section(&target.target).expect("the conformance plan"),
        "evidence_class": EVIDENCE_CLASS,
        "archive": target.filename(),
        "archive_sha256": digest,
        "build": build,
        "host_target": target.target,
        "checks": smoke_commands(target).iter().map(|(program, arguments)| json!({
            "program": program, "arguments": arguments, "exit_code": 0,
            "empty_path": smoke_uses_empty_path(arguments),
            "stdout_sha256": "0".repeat(64)
        })).collect::<Vec<_>>()
    })
}

#[test]
fn release_requires_each_library_package_and_its_native_programs() -> Result<()> {
    let directory = Directory::new()?;
    let root = directory.0.join("source");
    let dist = directory.0.join("dist");
    let manifest = release_fixture(&root, &dist)?;
    let options = Options {
        directory: Some(dist.clone()),
        commit: Some(COMMIT.to_owned()),
        ..Options::default()
    };
    verify_release(&root, &options)?;
    let refused = |expected: &str| {
        let error = verify_release(&root, &options)
            .err()
            .unwrap_or_else(|| panic!("accepted: {expected}"))
            .to_string();
        assert!(error.contains(expected), "{expected}: {error}");
    };
    // Six packages, one per built target; none for the universal bundle.
    let packages: Vec<_> = manifest
        .targets
        .iter()
        .filter_map(Target::library_filename)
        .collect();
    assert_eq!(packages.len(), 6, "{packages:?}");
    assert!(manifest.universal.library_asset_names().is_empty());
    assert!(
        packages
            .iter()
            .all(|name| name.starts_with("arcforge-library-"))
    );

    let linux = manifest.target("x86_64-unknown-linux-gnu")?;
    let held = directory.0.join("held");
    for name in linux.library_asset_names() {
        fs::rename(dist.join(&name), &held)?;
        refused(&format!("missing: [\"{name}\"]"));
        fs::rename(&held, dist.join(&name))?;
    }
    let evidence_path = dist.join(linux.library_evidence_filename().unwrap());
    let evidence: Value = serde_json::from_slice(&fs::read(&evidence_path)?)?;
    // AddressSanitizer runs on x86_64 Linux, and every program passes.
    for (pointer, value) in [
        ("/programs/c_address_sanitizer/passed", json!(false)),
        ("/programs/c_static/passed", json!(false)),
        ("/programs/rust/passed", json!(false)),
        ("/capabilities_match_cli", json!(false)),
        ("/archive_sha256", json!("0".repeat(64))),
    ] {
        let mut changed = evidence.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        fs::write(&evidence_path, serde_json::to_vec(&changed)?)?;
        let error = verify_release(&root, &options).unwrap_err().to_string();
        assert!(error.contains("library evidence"), "{pointer}: {error}");
    }
    fs::write(&evidence_path, serde_json::to_vec(&evidence)?)?;
    verify_release(&root, &options)?;

    // A header that is not the committed one is refused.
    fs::write(root.join(crate::library::HEADER), "/* another header */\n")?;
    refused("delivered content differs from source");
    fs::write(
        root.join(crate::library::HEADER),
        format!("fixture {}\n", crate::library::HEADER),
    )?;
    // So is a package with a file it should not hold.
    let filename = linux.library_filename().unwrap();
    let staging = Directory::new()?;
    let unpacked = unpack::unpack(
        &dist.join(&filename),
        &linux.archive,
        &linux.library_stem().unwrap(),
    )?;
    crate::package::copy_directory(&unpacked.0, &staging.0)?;
    fs::write(staging.0.join("lib/extra.so"), b"unreviewed")?;
    crate::package::write_tar(
        &staging.0,
        &linux.library_stem().unwrap(),
        &dist.join(&filename),
    )?;
    crate::package::write_checksum(&dist.join(&filename))?;
    refused("unexpected: [\"lib/extra.so\"]");
    Ok(())
}

#[test]
fn release_requires_every_asset_and_matching_source_evidence() -> Result<()> {
    let directory = Directory::new()?;
    let root = directory.0.join("source");
    let dist = directory.0.join("dist");
    let manifest = release_fixture(&root, &dist)?;
    let options = Options {
        directory: Some(dist.clone()),
        commit: Some(COMMIT.to_owned()),
        ..Options::default()
    };
    verify_release(&root, &options)?;
    let signed = Options {
        directory: Some(dist.clone()),
        commit: Some(COMMIT.to_owned()),
        sign_macos: true,
        ..Options::default()
    };
    // A signed release never carries an unsigned development image.
    let error = verify_release(&root, &signed).unwrap_err().to_string();
    assert!(
        error.contains("unexpected") && error.contains("-unsigned.dmg"),
        "{error}"
    );
    let held = directory.0.join("held");
    fs::create_dir(&held)?;
    for name in manifest
        .targets
        .iter()
        .chain([&manifest.universal])
        .flat_map(Target::disk_image_asset_names)
    {
        fs::rename(dist.join(&name), held.join(&name))?;
    }
    // Nor does it carry the free edition, and the full one must be signed.
    let error = verify_release(&root, &signed).unwrap_err().to_string();
    assert!(
        error.contains("unexpected") && error.contains("-free.zip"),
        "{error}"
    );
    let direct = directory.0.join("direct");
    let direct_manifest = Manifest::load(&root)?;
    for target in &direct_manifest.targets {
        let build = build_info(&direct_manifest, target, Some(COMMIT), false);
        bundle_fixture(&root, &direct, target, &build)?;
        for name in target.disk_image_asset_names() {
            fs::remove_file(direct.join(name))?;
        }
    }
    universal_fixture(&root, &direct, &direct_manifest)?;
    for name in direct_manifest.universal.disk_image_asset_names() {
        fs::remove_file(direct.join(name))?;
    }
    let direct = Options {
        directory: Some(direct),
        ..signed
    };
    let error = verify_release(&root, &direct).unwrap_err().to_string();
    assert!(error.contains("requires Developer ID"), "{error}");
    // An unsigned release needs every image.
    assert!(
        verify_release(&root, &options)
            .unwrap_err()
            .to_string()
            .contains("missing")
    );
    for entry in fs::read_dir(&held)? {
        let entry = entry?;
        fs::rename(entry.path(), dist.join(entry.file_name()))?;
    }
    verify_release(&root, &options)?;
    let target = &manifest.targets[0];
    let evidence_path = dist.join(target.evidence_filename(&target.target));
    let original = fs::read(&evidence_path)?;
    fs::remove_file(&evidence_path)?;
    assert!(
        verify_release(&root, &options)
            .unwrap_err()
            .to_string()
            .contains("missing")
    );
    fs::write(&evidence_path, &original)?;
    fs::write(dist.join("unexpected.txt"), b"unexpected")?;
    assert!(
        verify_release(&root, &options)
            .unwrap_err()
            .to_string()
            .contains("unexpected")
    );
    fs::remove_file(dist.join("unexpected.txt"))?;
    let mut evidence: Value = serde_json::from_slice(&original)?;
    evidence["archive_sha256"] = json!("0".repeat(64));
    fs::write(&evidence_path, serde_json::to_vec(&evidence)?)?;
    assert!(
        verify_release(&root, &options)
            .unwrap_err()
            .to_string()
            .contains("evidence")
    );
    fs::write(&evidence_path, original)?;

    let windows = manifest
        .targets
        .iter()
        .find(|target| target.target == "aarch64-pc-windows-msvc")
        .unwrap();
    let msi_evidence = dist.join(windows.installer_evidence_filename().unwrap());
    let original = fs::read(&msi_evidence)?;
    let valid: Value = serde_json::from_slice(&original)?;
    let stale = |change: &dyn Fn(&mut Value), expected: &str| -> Result<()> {
        let mut evidence = valid.clone();
        change(&mut evidence);
        fs::write(&msi_evidence, serde_json::to_vec(&evidence)?)?;
        let error = verify_release(&root, &options).unwrap_err().to_string();
        assert!(error.contains(expected), "{expected}: {error}");
        Ok(())
    };
    stale(
        &|e| e["installer_sha256"] = json!("0".repeat(64)),
        "installer",
    )?;
    // Checked under x64 emulation: not ARM64 evidence.
    stale(
        &|e| e["host_target"] = json!("x86_64-pc-windows-msvc"),
        "host",
    )?;
    stale(&|e| e["template"] = json!("x64;1033"), "platform")?;
    stale(&|e| e["wix_version"] = json!("6.0.0"), "WiX")?;
    stale(&|e| e["os"]["desktop"] = json!(false), "desktop")?;
    stale(
        &|e| e["product_version"] = json!("0.0.1"),
        "product version",
    )?;
    stale(
        &|e| e["upgrade_code"] = json!("{00000000-0000-0000-0000-000000000000}"),
        "upgrade code",
    )?;
    stale(
        &|e| e["inventory"][0]["sha256"] = json!("0".repeat(64)),
        "differ",
    )?;
    stale(
        &|e| {
            e["inventory"].as_array_mut().unwrap().pop();
        },
        "differ",
    )?;
    stale(
        &|e| e["checks"][3]["status"] = json!("failed"),
        "did not pass",
    )?;
    stale(
        &|e| {
            e["checks"].as_array_mut().unwrap().remove(5);
        },
        "incomplete",
    )?;
    stale(
        &|e| {
            let check = check_named(e, "other-preview-handlers-kept");
            check["status"] = json!("skipped");
            check["skipped"] = json!("no interactive desktop");
        },
        "did not pass",
    )?;
    let mut skipped = valid.clone();
    let check = check_named(&mut skipped, "startup-failure-dialog");
    check["status"] = json!("skipped");
    check["skipped"] = json!("this machine provides OpenGL 2.0; the window started");
    fs::write(&msi_evidence, serde_json::to_vec(&skipped)?)?;
    verify_release(&root, &options)?;
    fs::write(&msi_evidence, &original)?;
    let msi = dist.join(windows.installer_filename().unwrap());
    let msi_bytes = fs::read(&msi)?;
    fs::write(&msi, b"tampered")?;
    let error = verify_release(&root, &options).unwrap_err().to_string();
    assert!(error.contains("checksum mismatch"), "{error}");
    fs::remove_file(&msi)?;
    let error = verify_release(&root, &options).unwrap_err().to_string();
    assert!(error.contains("missing"), "{error}");
    fs::write(&msi, msi_bytes)?;

    // The image's checksum and its evidence: the image, the archive and
    // the app must all be the ones delivered.
    let mac = manifest.target("aarch64-apple-darwin")?;
    let image = dist.join(mac.disk_image_filename().unwrap());
    let image_bytes = fs::read(&image)?;
    fs::write(&image, b"another image")?;
    assert!(
        verify_release(&root, &options)
            .unwrap_err()
            .to_string()
            .contains("checksum mismatch")
    );
    fs::write(&image, &image_bytes)?;
    let image_evidence = dist.join(format!(
        "{}.evidence.json",
        mac.disk_image_filename().unwrap()
    ));
    let original = fs::read(&image_evidence)?;
    for (key, value) in [
        ("app_tree_sha256", json!("0".repeat(64))),
        ("archive_sha256", json!("0".repeat(64))),
        ("minimum_macos", json!("12.0")),
        ("signature", json!("developer-id")),
        ("translation", json!(crate::package::ROSETTA)),
        ("root_entries", json!(["ArcForge.app"])),
    ] {
        let mut evidence: Value = serde_json::from_slice(&original)?;
        evidence[key] = value;
        fs::write(&image_evidence, serde_json::to_vec(&evidence)?)?;
        assert!(
            verify_release(&root, &options)
                .unwrap_err()
                .to_string()
                .contains("disk image evidence"),
            "{key}"
        );
    }
    fs::write(&image_evidence, original)?;
    verify_release(&root, &options)?;

    let other_commit = Options {
        commit: Some("f".repeat(40)),
        ..options
    };
    assert!(
        verify_release(&root, &other_commit)
            .unwrap_err()
            .to_string()
            .contains("metadata mismatch")
    );
    Ok(())
}

#[test]
fn build_metadata_names_each_distribution_channel() -> Result<()> {
    let manifest = Manifest::load(&crate::workspace_root()?)?;
    let macos = manifest.target("aarch64-apple-darwin")?;
    for (variant, channel) in [
        (Variant::Full, "direct-download"),
        (Variant::Free, "github-release"),
        (Variant::AppStore, "mac-app-store"),
        (Variant::UnpackerFree, "mac-app-store"),
    ] {
        let target = macos.for_variant(variant)?;
        let build = build_info(&manifest, &target, Some(COMMIT), false);
        assert_eq!(build["channel"], channel, "{}", variant.name());
    }
    for target in &manifest.targets {
        if !target.target.ends_with("-apple-darwin") {
            let build = build_info(&manifest, target, Some(COMMIT), false);
            assert_eq!(build["channel"], "github-release", "{}", target.target);
        }
    }
    assert_eq!(
        build_info(&manifest, &manifest.universal, Some(COMMIT), false)["channel"],
        "direct-download"
    );
    Ok(())
}

/// Each Windows bundle carries the program that starts the self-extracting
/// archives ArcForge creates (#120), built in a Cargo run of its own so no
/// feature of another package reaches it: the inventory requires it, and a
/// copy for the other CPU or a GUI program is refused.
#[test]
fn windows_bundles_carry_the_self_extracting_program() -> Result<()> {
    let manifest = Manifest::load(&crate::workspace_root()?)?;
    for target in manifest
        .targets
        .iter()
        .filter(|target| target.target.contains("windows"))
    {
        let arm = target.target == "aarch64-pc-windows-msvc";
        let components = super::backends::components(target);
        assert!(components.contains(&"arcforge-sfx.exe".to_owned()));
        assert_eq!(components.contains(&"arcforge-sfx-x64.exe".to_owned()), arm);
        assert_eq!(target.helpers().len(), if arm { 2 } else { 1 });
        assert!(
            target
                .helpers()
                .iter()
                .all(|h| h.package == "arcforge-sfx" && h.alone)
        );
        let directory = Directory::new()?;
        let root = directory.0.join("source");
        let dist = directory.0.join("dist");
        fixture_root(&root)?;
        let expected = build_info(&manifest, target, Some(COMMIT), false);
        bundle_fixture(&root, &dist, target, &expected)?;
        let (unpacked, _) = inspect_package(&root, &dist, target, &expected)?;
        let program = unpacked.0.join("arcforge-sfx.exe");
        let cross = unpacked.0.join("arcforge-sfx-x64.exe");
        if arm {
            crate::package::verify_packaged_binary(&program, target)?;
            crate::package::verify_packaged_binary(&cross, target)?;
            crate::package::verify_binary(&cross, "x86_64-pc-windows-msvc")?;
            let good = fs::read(&cross)?;
            fs::remove_file(&cross)?;
            assert!(verify_bundle_inventory(&root, &unpacked.0, target).is_err());
            fs::copy(&program, &cross)?;
            assert!(crate::package::verify_packaged_binary(&cross, target).is_err());
            let mut gui = good.clone();
            gui[156..158].copy_from_slice(&2_u16.to_le_bytes());
            fs::write(&cross, gui)?;
            assert!(crate::package::verify_packaged_binary(&cross, target).is_err());
            fs::write(&cross, good)?;
        } else {
            assert!(!cross.exists());
        }
        let bytes = fs::read(&program)?;
        assert!(crate::package::verify_binary(&program, &target.target).is_ok());
        fs::remove_file(&program)?;
        assert!(verify_bundle_inventory(&root, &unpacked.0, target).is_err());
        // A GUI program in its place is refused: it would open no console.
        let mut gui = bytes.clone();
        gui[156..158].copy_from_slice(&2_u16.to_le_bytes());
        fs::write(&program, gui)?;
        assert!(crate::package::verify_binary(&program, &target.target).is_err());
        fs::write(&program, bytes)?;
        assert!(verify_bundle_inventory(&root, &unpacked.0, target).is_ok());
    }
    for target in manifest
        .targets
        .iter()
        .filter(|target| !target.target.contains("windows"))
    {
        assert!(
            target
                .helpers()
                .iter()
                .all(|helper| helper.package != "arcforge-sfx")
        );
    }
    Ok(())
}

#[test]
fn inspection_rejects_tampering_dirty_sources_and_wrong_target() -> Result<()> {
    let manifest = Manifest::load(&crate::workspace_root()?)?;
    let directory = Directory::new()?;
    let root = directory.0.join("source");
    let dist = directory.0.join("dist");
    fixture_root(&root)?;
    let target = &manifest.targets[0];
    let expected = build_info(&manifest, target, Some(COMMIT), false);
    bundle_fixture(&root, &dist, target, &expected)?;
    let (unpacked, _) = inspect_package(&root, &dist, target, &expected)?;
    // The Linux bundle carries the GTK alert helper next to the GUI.
    assert_eq!(
        target
            .helpers()
            .iter()
            .map(|helper| helper.file)
            .collect::<Vec<_>>(),
        ["arcforge-alert-gtk"]
    );
    let helper = unpacked.0.join("arcforge-alert-gtk");
    let bytes = fs::read(&helper)?;
    fs::remove_file(&helper)?;
    assert!(verify_bundle_inventory(&root, &unpacked.0, target).is_err());
    fs::write(&helper, bytes)?;
    assert!(verify_bundle_inventory(&root, &unpacked.0, target).is_ok());
    fs::write(unpacked.0.join("unexpected-runtime-file"), b"unexpected")?;
    assert!(verify_bundle_inventory(&root, &unpacked.0, target).is_err());
    fs::OpenOptions::new()
        .append(true)
        .open(dist.join(target.filename()))?
        .write_all(b"tamper")?;
    assert!(
        inspect_package(&root, &dist, target, &expected)
            .err()
            .unwrap()
            .to_string()
            .contains("checksum mismatch")
    );
    let dirty = build_info(&manifest, target, Some(COMMIT), true);
    bundle_fixture(&root, &dist, target, &dirty)?;
    assert!(inspect_package(&root, &dist, target, &expected).is_err());
    let wrong = build_info(&manifest, &manifest.targets[1], Some(COMMIT), false);
    bundle_fixture(&root, &dist, target, &wrong)?;
    assert!(inspect_package(&root, &dist, target, &expected).is_err());

    let mut wrong_channel = expected.clone();
    wrong_channel["channel"] = json!("mac-app-store");
    bundle_fixture(&root, &dist, target, &wrong_channel)?;
    let error = inspect_package(&root, &dist, target, &expected)
        .err()
        .expect("accepted the wrong distribution channel")
        .to_string();
    assert!(
        error.contains("channel") && error.contains("mac-app-store"),
        "{error}"
    );

    bundle_fixture(&root, &dist, target, &expected)?;
    fs::write(root.join("LICENSE"), b"changed license")?;
    assert!(inspect_package(&root, &dist, target, &expected).is_err());
    Ok(())
}

/// Neither variant's package passes for the other's, whatever it is renamed
/// to or rebuilt from.
#[test]
fn inspection_refuses_the_other_variant() -> Result<()> {
    let manifest = Manifest::load(&crate::workspace_root()?)?;
    let directory = Directory::new()?;
    let root = directory.0.join("source");
    fixture_root(&root)?;
    let full = manifest.target("aarch64-apple-darwin")?;
    let store = &full.for_variant(Variant::AppStore)?;
    let full_build = build_info(&manifest, full, Some(COMMIT), false);
    let store_build = build_info(&manifest, store, Some(COMMIT), false);
    assert_eq!(full_build["variant"], "full");
    assert_eq!(store_build["variant"], "app-store");
    let refused = |dist: &Path, target: &Target, build: &Value| {
        inspect_package(&root, dist, target, build)
            .err()
            .expect("accepted the other variant")
            .to_string()
    };

    let dist = directory.0.join("dist-app-store");
    bundle_fixture(&root, &dist, store, &store_build)?;
    let (unpacked, _) = inspect_package(&root, &dist, store, &store_build)?;
    assert_eq!(store.cli, None);
    assert!(!unpacked.0.join("afc").exists());
    let bundled_cli = "ArcForge.app/Contents/MacOS/afc";
    assert!(!unpacked.0.join(bundled_cli).exists());
    assert!(unpacked.0.join(crate::package::quicklook::APPEX).is_dir());

    let extra_cli = Directory::new()?;
    crate::package::copy_directory(&unpacked.0, &extra_cli.0)?;
    fs::write(
        extra_cli.0.join(bundled_cli),
        b"unexpected command-line tool",
    )?;
    let error = verify_bundle_inventory(&root, &extra_cli.0, store)
        .unwrap_err()
        .to_string();
    assert!(error.contains(bundled_cli), "{error}");
    // Nor an updater framework or a plugin the review did not see (#635).
    for (extra, named) in [
        (
            "ArcForge.app/Contents/Frameworks/Sparkle.framework/Sparkle",
            "Frameworks",
        ),
        (
            "ArcForge.app/Contents/PlugIns/Provider.bundle/Contents/MacOS/Provider",
            "Provider.bundle",
        ),
    ] {
        let copy = Directory::new()?;
        crate::package::copy_directory(&unpacked.0, &copy.0)?;
        let path = copy.0.join(extra);
        fs::create_dir_all(path.parent().expect("parent"))?;
        fs::write(&path, b"code the review did not see")?;
        let error = verify_bundle_inventory(&root, &copy.0, store)
            .unwrap_err()
            .to_string();
        assert!(error.contains(named), "{error}");
    }
    // The release gate reads `dist` and expects no such file there.
    let error = verify_inventory(&manifest, &dist, true, true, false)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("unexpected") && error.contains("-app-store.zip"),
        "{error}"
    );

    // Code of one variant in a bundle that claims to be the other: what a
    // reused Cargo output would produce.
    for (claimed, build, code) in [(store, &store_build, full), (full, &full_build, store)] {
        for relative in backends::components(claimed) {
            let dist = directory.0.join("mixed");
            let staging = Directory::new()?;
            bundle_fixture(&root, &dist, claimed, build)?;
            let good = unpack::unpack(
                &dist.join(claimed.filename()),
                &claimed.archive,
                &claimed.stem(),
            )?;
            crate::package::copy_directory(&good.0, &staging.0)?;
            let foreign = variant_executable(code, &staging.0.join(&relative));
            fs::write(staging.0.join(&relative), foreign)?;
            let error = crate::variant::verify_bundle(&staging.0, claimed)
                .unwrap_err()
                .to_string();
            assert!(
                error.contains(&relative)
                    && error.contains(&format!("as the {} variant", claimed.variant.name()))
                    && error.contains(&format!("names {}", code.variant.name())),
                "{error}"
            );
        }
        crate::variant::verify_bundle(
            &unpack::unpack(
                &directory.0.join("mixed").join(claimed.filename()),
                &claimed.archive,
                &claimed.stem(),
            )?
            .0,
            claimed,
        )?;
    }

    // A package renamed to the other variant's file name.
    for (from, build, to, expected) in [
        (store, &store_build, full, &full_build),
        (full, &full_build, store, &store_build),
    ] {
        let dist = directory.0.join(format!("renamed-{}", to.variant.name()));
        let digest = bundle_fixture(&root, &dist, from, build)?;
        fs::rename(dist.join(from.filename()), dist.join(to.filename()))?;
        fs::write(
            dist.join(format!("{}.sha256", to.filename())),
            format!("{digest}  {}\n", to.filename()),
        )?;
        refused(&dist, to, expected);
    }

    // The build record of the other variant.
    let dist = directory.0.join("record");
    bundle_fixture(&root, &dist, store, &full_build)?;
    assert!(refused(&dist, store, &store_build).contains("metadata mismatch"));

    // The evidence of Developer ID signing in an App Store bundle.
    let signed = Directory::new()?;
    crate::package::copy_directory(&unpacked.0, &signed.0)?;
    fs::write(signed.0.join(macos_signing::REPORT), b"{}")?;
    let error = verify_bundle_inventory(&root, &signed.0, store)
        .unwrap_err()
        .to_string();
    assert!(error.contains(macos_signing::REPORT), "{error}");
    Ok(())
}

/// ArcForge Unpacker's package is its application alone, under its own
/// name, and an App Store bundle does not pass for it (#643).
#[test]
fn the_unpacker_package_is_its_application_alone() -> Result<()> {
    let manifest = Manifest::load(&crate::workspace_root()?)?;
    let directory = Directory::new()?;
    let root = directory.0.join("source");
    fixture_root(&root)?;
    let full = manifest.target("aarch64-apple-darwin")?;
    let unpacker = &full.for_variant(Variant::UnpackerFree)?;
    let store = &full.for_variant(Variant::AppStore)?;
    assert_eq!(unpacker.cli, None);
    assert!(unpacker.cli().is_err());
    assert_eq!(
        unpacker.gui,
        "ArcForge Unpacker.app/Contents/MacOS/arcforge"
    );
    assert_eq!(
        backends::components(unpacker),
        std::slice::from_ref(&unpacker.gui)
    );
    assert!(smoke_commands(unpacker).is_empty());
    assert_eq!(unpacker.disk_image_filename(), None);
    assert!(unpacker.filename().ends_with("-unpacker-free.zip"));
    let build = build_info(&manifest, unpacker, Some(COMMIT), false);
    assert_eq!(build["variant"], "unpacker-free");
    assert_eq!(build["product"], "ArcForge Unpacker");

    let dist = directory.0.join("dist-unpacker-free");
    bundle_fixture(&root, &dist, unpacker, &build)?;
    let (unpacked, _) = inspect_package(&root, &dist, unpacker, &build)?;
    let app = unpacked.0.join("ArcForge Unpacker.app/Contents");
    assert!(app.join("Resources/ArcForgeUnpackerFree.icns").is_file());
    for absent in [
        "ArcForge.app",
        "afc",
        "ArcForge Unpacker.app/Contents/MacOS/afc",
        "ArcForge Unpacker.app/Contents/PlugIns",
    ] {
        assert!(!unpacked.0.join(absent).exists(), "{absent}");
    }
    // The other application's Info.plist under the unpacker's name.
    let plist = app.join("Info.plist");
    fs::write(
        &plist,
        crate::package::macos_bundle_info_plist(Variant::AppStore, full.minimum_macos()?),
    )?;
    let staging = Directory::new()?;
    crate::package::copy_directory(&unpacked.0, &staging.0)?;
    let dist = directory.0.join("changed");
    fs::create_dir_all(&dist)?;
    crate::package::write_zip(
        &staging.0,
        &unpacker.stem(),
        &dist.join(unpacker.filename()),
    )?;
    let digest = crate::package::hash_file(&dist.join(unpacker.filename()))?;
    fs::write(
        dist.join(format!("{}.sha256", unpacker.filename())),
        format!("{digest}  {}\n", unpacker.filename()),
    )?;
    let error = inspect_package(&root, &dist, unpacker, &build)
        .err()
        .ok_or("accepted another Info.plist")?
        .to_string();
    assert!(error.contains("Info.plist differs"), "{error}");
    // An App Store bundle under the unpacker's file name.
    let dist = directory.0.join("renamed");
    let store_build = build_info(&manifest, store, Some(COMMIT), false);
    let digest = bundle_fixture(&root, &dist, store, &store_build)?;
    fs::rename(dist.join(store.filename()), dist.join(unpacker.filename()))?;
    fs::write(
        dist.join(format!("{}.sha256", unpacker.filename())),
        format!("{digest}  {}\n", unpacker.filename()),
    )?;
    assert!(inspect_package(&root, &dist, unpacker, &build).is_err());
    Ok(())
}

#[test]
fn command_discovery_requires_mount_only_on_linux() -> Result<()> {
    let mut rows: Vec<_> = smoke_implemented_commands()
        .into_iter()
        .filter(|path| *path != "mount")
        .map(|path| json!({"path": path}))
        .collect();
    let check = |commands: &[Value]| -> Result<()> {
        let response = json!({"schema_version": 2, "kind": "commands",
            "data": {"program": "afc", "commands": commands}});
        validate_smoke_output(1, &serde_json::to_vec(&response)?)
    };
    assert_eq!(check(&rows).is_ok(), !cfg!(target_os = "linux"));
    rows.push(json!({"path": "mount"}));
    assert_eq!(check(&rows).is_ok(), cfg!(target_os = "linux"));
    Ok(())
}

#[test]
fn evidence_requires_the_actual_native_command_contract() -> Result<()> {
    let manifest = Manifest::load(&crate::workspace_root()?)?;
    let target = &manifest.targets[0];
    let build = build_info(&manifest, target, Some(COMMIT), false);
    let digest = "a".repeat(64);
    let evidence = evidence_fixture(target, &build, &digest);
    let commands = smoke_commands(target);
    assert_eq!(
        &commands[20..],
        &[
            (
                target.cli()?,
                vec!["list", "arcforge-smoke-reference.7z", "--json"]
            ),
            (
                target.cli()?,
                vec![
                    "preview",
                    "arcforge-smoke-reference.7z",
                    "--entry",
                    "4",
                    "--json"
                ],
            ),
            (
                target.cli()?,
                vec!["test", "arcforge-smoke-reference.7z", "--json"]
            ),
            (
                target.cli()?,
                vec![
                    "extract",
                    "arcforge-smoke-reference.7z",
                    "--output",
                    "arcforge-smoke-reference-7z-output",
                    "--json",
                ],
            ),
        ]
    );
    validate_evidence(&evidence, target, &build, &digest)?;
    for key in ["host_target", "evidence_class"] {
        let mut invalid = evidence.clone();
        invalid[key] = json!("cross-compiled");
        assert!(validate_evidence(&invalid, target, &build, &digest).is_err());
    }
    let mut incomplete = evidence.clone();
    incomplete["checks"].as_array_mut().unwrap().pop();
    assert!(validate_evidence(&incomplete, target, &build, &digest).is_err());
    for index in SMOKE_SEVENZ_CREATE..=SMOKE_REFERENCE_SEVENZ_EXTRACT {
        let mut inherited_path = evidence.clone();
        inherited_path["checks"][index]["empty_path"] = json!(false);
        assert!(validate_evidence(&inherited_path, target, &build, &digest).is_err());
    }
    let mut failed = evidence;
    failed["checks"][0]["exit_code"] = json!(1);
    assert!(validate_evidence(&failed, target, &build, &digest).is_err());
    assert!(validate_smoke_output(0, b"wrong version").is_err());
    validate_smoke_output(
        0,
        format!("ArcForge {VERSION} (zip-staged-editing)\n").as_bytes(),
    )?;
    assert!(
        validate_smoke_output(1, br#"{"schema_version":2,"kind":"commands","data":{}}"#).is_err()
    );
    let command_rows: Vec<_> = smoke_implemented_commands()
        .into_iter()
        .map(|path| json!({"path": path, "summary": "A command."}))
        .collect();
    let commands = json!({"schema_version":2,"kind":"commands",
        "data": {"program": "afc", "commands": command_rows}});
    validate_smoke_output(1, &serde_json::to_vec(&commands)?)?;
    for path in [
        "inventory",
        "export entry",
        "export message",
        "names preview",
        "names export-profile",
        "names convert",
        "convert",
        "cleanup",
        "password",
        "split",
        "preset import",
    ] {
        let mut missing = commands.clone();
        missing["data"]["commands"]
            .as_array_mut()
            .unwrap()
            .retain(|row| row["path"] != path);
        assert!(validate_smoke_output(1, &serde_json::to_vec(&missing)?).is_err());
    }
    let mut renamed = commands.clone();
    renamed["data"]["program"] = json!("arcforge-cli");
    assert!(validate_smoke_output(1, &serde_json::to_vec(&renamed)?).is_err());
    let mut unversioned = commands.clone();
    unversioned
        .as_object_mut()
        .unwrap()
        .remove("schema_version");
    assert!(validate_smoke_output(1, &serde_json::to_vec(&unversioned)?).is_err());
    let mut older = commands.clone();
    older["schema_version"] = json!(1);
    assert!(validate_smoke_output(1, &serde_json::to_vec(&older)?).is_err());
    let mut duplicate = commands.clone();
    duplicate["data"]["commands"][0] = duplicate["data"]["commands"][1].clone();
    assert!(validate_smoke_output(1, &serde_json::to_vec(&duplicate)?).is_err());
    assert!(
        validate_smoke_output(2, br#"{"schema_version":2,"kind":"doctor","data":{}}"#).is_err()
    );
    assert!(
        validate_smoke_output(
            4,
            br#"{"schema_version":2,"kind":"list","data":{"entries":[]}}"#
        )
        .is_err()
    );
    let mut preview = json!({"schema_version":2,"kind":"preview","data":{"preview":{
        "entry_id":1,"text":"Привет из ZIP.\n","crc32_verified":true
    }}});
    validate_smoke_output(5, &serde_json::to_vec(&preview)?)?;
    preview["data"]["preview"]["crc32_verified"] = json!(false);
    assert!(validate_smoke_output(5, &serde_json::to_vec(&preview)?).is_err());
    preview["data"]["preview"]["crc32_verified"] = json!(true);
    preview["data"]["preview"]["entry_id"] = json!(0);
    validate_smoke_output(8, &serde_json::to_vec(&preview)?)?;
    let mut deletion = json!({"schema_version":2,"kind":"delete","data":{
        "entries_removed":1,"entries_renamed":0,"entries_retained":1,"bytes_written":100,"retained_crc32_verified":true,
    }});
    validate_smoke_output(7, &serde_json::to_vec(&deletion)?)?;
    deletion["data"]["retained_crc32_verified"] = json!(false);
    assert!(validate_smoke_output(7, &serde_json::to_vec(&deletion)?).is_err());
    let mut rename = json!({"schema_version":2,"kind":"rename","data":{
        "entries_removed":0,"entries_renamed":1,"entries_retained":2,"bytes_written":120,"retained_crc32_verified":true,
    }});
    validate_smoke_output(9, &serde_json::to_vec(&rename)?)?;
    rename["data"]["entries_renamed"] = json!(0);
    assert!(validate_smoke_output(9, &serde_json::to_vec(&rename)?).is_err());
    let extraction = json!({"schema_version":2,"kind":"extract","data":{"report":{
        "status":"completed","destination_created":true,"entries_planned":2,
        "completed_entries":[0,1],"files_written":2,"directories_created":1,
        "bytes_written":SMOKE_EXTRACT_BYTES,"incomplete":null,"error":null,
    }}});
    validate_smoke_output(6, &serde_json::to_vec(&extraction)?)?;
    for status in ["failed", "cancelled"] {
        let mut failed = extraction.clone();
        failed["data"]["report"]["status"] = json!(status);
        assert!(validate_smoke_output(6, &serde_json::to_vec(&failed)?).is_err());
    }
    let mut incomplete = extraction;
    incomplete["data"]["report"]["completed_entries"] = json!([0]);
    assert!(validate_smoke_output(6, &serde_json::to_vec(&incomplete)?).is_err());
    assert!(
        validate_smoke_output(
            12,
            br#"{"schema_version":2,"kind":"test","data":{"report":{"whole_archive":true}}}"#
        )
        .is_err()
    );
    let tested = json!({"schema_version":2,"kind":"test","data":{"report":{
        "outcome":"verified","whole_archive":true,"verified":2,
        "bytes_verified":SMOKE_EXTRACT_BYTES,
        "entries":[
            {"entry_id":0,"name":"hello.txt","result":"verified","bytes":21},
            {"entry_id":1,"name":"привет.txt","result":"verified","bytes":26}
        ]
    }}});
    validate_smoke_output(12, &serde_json::to_vec(&tested)?)?;
    for (pointer, value) in [
        ("/data/report/outcome", json!("damaged")),
        ("/data/report/entries/1/result", json!("damaged")),
    ] {
        let mut failed = tested.clone();
        *failed.pointer_mut(pointer).unwrap() = value;
        assert!(validate_smoke_output(12, &serde_json::to_vec(&failed)?).is_err());
    }
    let hashed = json!({"schema_version":2,"kind":"hash","data":{
        "algorithm":"sha256","byte_domain":"uncompressed_entry","matches_expected":true,
        "report":{"entries":[
            {"entry_id":0,"name":"hello.txt","result":"verified","bytes":21,"sha256":SMOKE_SHA256}
        ]}
    }});
    validate_smoke_output(13, &serde_json::to_vec(&hashed)?)?;
    let mut unread = hashed.clone();
    unread["data"]["report"]["entries"][0]["result"] = json!("encrypted");
    assert!(validate_smoke_output(13, &serde_json::to_vec(&unread)?).is_err());
    assert!(
        validate_smoke_output(
            13,
            br#"{"schema_version":2,"kind":"hash","data":{"matches_expected":true}}"#
        )
        .is_err()
    );
    assert!(validate_smoke_output(14, b"entry_id,path\r\n0,hello.txt\r\n").is_err());
    let mut created = json!({"schema_version":2,"kind":"create","data":{"report":{
        "format":"zip","files":1,"folders":0,"skipped":0,"bytes_written":134
    }}});
    validate_smoke_output(15, &serde_json::to_vec(&created)?)?;
    created["data"]["report"]["files"] = json!(0);
    assert!(validate_smoke_output(15, &serde_json::to_vec(&created)?).is_err());
    let mut payload = json!({"schema_version":2,"kind":"preview","data":{"preview":{
        "entry_id":0,"text":SMOKE_CREATE_TEXT,"crc32_verified":true
    }}});
    validate_smoke_output(16, &serde_json::to_vec(&payload)?)?;
    payload["data"]["preview"]["text"] = json!("unexpected input bytes");
    assert!(validate_smoke_output(16, &serde_json::to_vec(&payload)?).is_err());
    Ok(())
}

#[test]
fn signed_macos_inventory_allows_only_the_complete_signature_additions() -> Result<()> {
    let manifest = Manifest::load(&crate::workspace_root()?)?;
    let directory = Directory::new()?;
    let root = directory.0.join("source");
    let dist = directory.0.join("dist");
    fixture_root(&root)?;
    let target = manifest.target("aarch64-apple-darwin")?;
    let expected = build_info(&manifest, target, Some(COMMIT), false);
    bundle_fixture(&root, &dist, target, &expected)?;
    let (unpacked, _) = inspect_package(&root, &dist, target, &expected)?;
    for relative in macos_signing::EXTRA_FILES {
        let path = unpacked.0.join(relative);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, b"fixture")?;
    }
    assert!(verify_bundle_inventory(&root, &unpacked.0, target).is_ok());
    let unexpected = unpacked
        .0
        .join("ArcForge.app/Contents/_CodeSignature/unexpected");
    fs::write(&unexpected, b"must not be allowed by a directory wildcard")?;
    assert!(verify_bundle_inventory(&root, &unpacked.0, target).is_err());
    fs::remove_file(unexpected)?;
    fs::remove_file(unpacked.0.join(macos_signing::EXTRA_FILES[2]))?;
    assert!(verify_bundle_inventory(&root, &unpacked.0, target).is_err());
    Ok(())
}

#[test]
fn macos_bundle_requires_the_quick_look_extension_and_its_contract() -> Result<()> {
    let manifest = Manifest::load(&crate::workspace_root()?)?;
    let directory = Directory::new()?;
    let root = directory.0.join("source");
    let dist = directory.0.join("dist");
    fixture_root(&root)?;
    for target in ["aarch64-apple-darwin", "x86_64-apple-darwin"] {
        let target = manifest.target(target)?;
        let expected = build_info(&manifest, target, Some(COMMIT), false);
        bundle_fixture(&root, &dist, target, &expected)?;
        let (unpacked, _) = inspect_package(&root, &dist, target, &expected)?;
        let extension = unpacked.0.join(crate::package::quicklook::APPEX);
        let plist = extension.join("Contents/Info.plist");
        fs::write(
            &plist,
            crate::package::quicklook::info_plist(&fixture_sdk(), "10.15"),
        )?;
        assert!(crate::package::quicklook::inspect(&unpacked.0, target).is_err());
        // A plist that does not record its SDK is refused too.
        fs::write(
            &plist,
            crate::package::quicklook::info_plist(&fixture_sdk(), "11.0")
                .replace("DTSDKName", "DTSDK"),
        )?;
        assert!(crate::package::quicklook::inspect(&unpacked.0, target).is_err());
        fs::write(
            &plist,
            crate::package::quicklook::info_plist(&fixture_sdk(), "11.0"),
        )?;
        crate::package::quicklook::inspect(&unpacked.0, target)?;
        let wrong = manifest.target(if target.target.starts_with("aarch64") {
            "x86_64-apple-darwin"
        } else {
            "aarch64-apple-darwin"
        })?;
        assert!(crate::package::quicklook::inspect(&unpacked.0, wrong).is_err());
        fs::remove_file(
            extension
                .join("Contents/MacOS")
                .join(crate::package::quicklook::EXECUTABLE),
        )?;
        assert!(verify_bundle_inventory(&root, &unpacked.0, target).is_err());
    }
    Ok(())
}

#[test]
fn release_requires_each_mac_bundle_to_name_its_quick_look_extension() -> Result<()> {
    let directory = Directory::new()?;
    let root = directory.0.join("source");
    let dist = directory.0.join("dist");
    let manifest = release_fixture(&root, &dist)?;
    let options = Options {
        directory: Some(dist.clone()),
        commit: Some(COMMIT.to_owned()),
        ..Options::default()
    };
    verify_release(&root, &options)?;
    let target = manifest.target("x86_64-apple-darwin")?;
    let path = dist.join(target.evidence_filename(&target.target));
    let original = fs::read(&path)?;
    let mut evidence: Value = serde_json::from_slice(&original)?;
    assert_eq!(evidence["preview_extensions"][0]["architecture"], "x86_64");
    for change in [
        "drop",
        "architecture",
        "executable_sha256",
        "signature",
        "extra",
    ] {
        let mut changed = evidence.clone();
        match change {
            "drop" => {
                changed
                    .as_object_mut()
                    .unwrap()
                    .remove("preview_extensions");
            }
            "extra" => {
                let record = changed["preview_extensions"][0].clone();
                changed["preview_extensions"]
                    .as_array_mut()
                    .unwrap()
                    .push(record);
            }
            field => changed["preview_extensions"][0][field] = json!("other"),
        }
        fs::write(&path, serde_json::to_vec(&changed)?)?;
        let error = verify_release(&root, &options).unwrap_err().to_string();
        assert!(
            error.contains("preview extension evidence"),
            "{change}: {error}"
        );
    }
    // A Linux bundle's evidence names no extension.
    fs::write(&path, &original)?;
    let linux = manifest.target("x86_64-unknown-linux-gnu")?;
    let linux_path = dist.join(linux.evidence_filename(&linux.target));
    evidence = serde_json::from_slice(&fs::read(&linux_path)?)?;
    evidence["preview_extensions"] = json!([]);
    fs::write(&linux_path, serde_json::to_vec(&evidence)?)?;
    assert!(verify_release(&root, &options).is_err());
    Ok(())
}

#[test]
fn packaged_doctor_requires_filename_operations_and_zip_decryption() -> Result<()> {
    // A list of its own: `json!` recurses once for each item.
    let formats: &[&str] = &[
        "zip",
        "zip64",
        "gzip",
        "zlib",
        "bzip2",
        "xz",
        "lzma-alone",
        "zstd",
        "brotli",
        "lzip",
        "lz4",
        "lzop",
        "compress",
        "szdd",
        "deflate-raw",
        "lzma2-raw",
        "rar",
        "7z",
        "tar-ustar",
        "tar-pax",
        "tar-gnu",
        "ar",
        "cpio",
        "aar",
        "xar",
        "deb",
        "rpm",
        "pkg",
        "nsis",
        "inno",
        "cab",
        "wim",
        "ole-cfb",
        "msi",
        "pe",
        "object-files",
        "ihex",
        "uefi",
        "quake-pak",
        "pdf",
        "eml",
        "mht",
        "mbox",
        "tnef",
        "tbb",
        "binhex",
        "macbinary",
        "applesingle",
        "appledouble",
        "stuffit",
        "mbr",
        "gpt",
        "apm",
        "raw-disk",
        "fat",
        "exfat",
        "ntfs",
        "ext2",
        "ext3",
        "ext4",
        "xfs",
        "btrfs",
        "btrfs-subvolumes",
        "hfs",
        "hfsplus",
        "hfsx",
        "apfs",
        "apfs-snapshots",
        "lvm",
        "dmg",
        "cramfs",
        "squashfs",
        "iso9660",
        "udf",
        "el-torito",
        "disc-sessions",
        "cue",
        "nrg",
        "mds",
        "isz",
        "cd-sectors",
        "vdi",
        "vhd",
        "vhdx",
        "vmdk",
        "qcow",
        "qcow2",
        "lha",
        "arj",
        "chm",
        "installshield-cab",
        "installshield-z",
        "installshield-setup",
        "install4j",
        "wise",
        "createinstall",
        "vpk",
        "bsp",
        "freespace-vp",
        "homeworld-big",
        "relic-sga",
        "zanzarah",
        "egosoft-cat",
        "egosoft-pck",
        "godot-pck",
        "renpy",
        "rpg-maker",
        "mpq",
        "unity",
        "asar",
        "pst",
        "pst-ansi",
        "ost",
        "ost-2013",
        "arc",
        "ace",
    ];
    let doctor = json!({"schema_version":2,"kind":"doctor", "data": {
        "application":{"name":"ArcForge","version":VERSION,"stage":SMOKE_STAGE},
        "ready_for_archive_operations":true,
        "archive_provider_count":26,
        "supported_archive_formats":formats,
        "providers":[{
            "operations":["list","info","preview","reinterpret_names","convert_filenames","create",
                "extract","delete","rename","copy_entries","new_folder","edit_comment","change_password",
                "test","add_files","hash"],
            "extraction_compression":["stored","deflate","deflate64","bzip2","lzma","zstd","xz","ppmd"],
            "write":true,
            "encrypted_content":true,
        }, {
            "name":"stream-rs",
            "operations":["list","info","preview","create","extract","test","hash"],
            "write":true,
        }, {
            "name":"rars",
            "operations":["list","info","preview","reinterpret_names","create","extract","delete",
                "rename","edit_comment","test","hash"],
            "write":true,
            "encrypted_content":true,
        }, {
            "name":"sevenz-rust2",
            "operations":["list","info","preview","create","extract","delete","rename","new_folder","change_password","test","add_files","hash"],
            "extraction_compression":["stored","lzma","lzma2","bzip2","deflate","deflate64","ppmd","zstd","brotli"],
            "write":true,
            "encrypted_content":true,
        }, {
            "name":"tar-rs",
            "operations":["list","info","preview","reinterpret_names","create","extract","delete",
                "rename","test","hash"],
            "write":true,
            "encrypted_content":false,
        }, {
            "name":"container-rs",
            "operations":["list","info","preview","reinterpret_names","extract","test","hash"],
            "write":false,
            "encrypted_content":false,
        }, {
            "name":"package-rs",
            "operations":["list","info","preview","reinterpret_names","extract","test","hash"],
            "write":false,
            "encrypted_content":true,
        }, {
            "name":"cab-rs",
            "operations":["list","info","preview","reinterpret_names","create","extract","test","hash"],
            "write":true,
            "variants":[{"write_compression":["stored"]}],
            "encrypted_content":false,
        }, {
            "name":"wim-rs",
            "operations":["list","info","preview","create","extract","delete","rename","new_folder","test","add_files","hash"],
            "extraction_compression":["stored","xpress","lzx","lzms"],
            "write":true,
            "variants":[{"write_compression":["stored","xpress","lzx"]}],
            "encrypted_content":false,
        }, {
            "name":"compound-rs",
            "operations":["list","info","preview","extract","test","hash"],
            "write":false,
            "encrypted_content":false,
        }, {
            "name":"object-views-rs",
            "operations":["list","info","preview","extract","test","hash"],
            "write":false,
            "encrypted_content":true,
        }, {
            "name":"mail-rs",
            "operations":["list","info","preview","extract","test","hash"],
            "write":false,
            "encrypted_content":false,
        }, {
            "name":"mac-files-rs",
            "operations":["list","info","preview","extract","test","hash"],
            "write":false,
            "encrypted_content":false,
        }, {
            "name":"stuffit-rs",
            "operations":["list","info","preview","extract","test","hash"],
            "write":false,
            "encrypted_content":false,
        }, {
            "name":"disk-images-rs",
            "operations":["list","info","preview","reinterpret_names","extract","test","hash"],
            "write":false,
            "encrypted_content":false,
        }, {
            "name":"lha-rs",
            "operations":["list","info","preview","extract","test","hash"],
            "write":false,
            "encrypted_content":false,
        }, {
            "name":"arj-rs",
            "operations":["list","info","preview","reinterpret_names","extract","test","hash"],
            "write":false,
            "encrypted_content":true,
        }, {
            "name":"chm-rs",
            "operations":["list","info","preview","extract","test","hash"],
            "write":false,
            "encrypted_content":false,
        }, {
            "name":"installshield-rs",
            "operations":["list","info","preview","reinterpret_names","extract","test","hash"],
            "write":false,
            "encrypted_content":false,
        }, {
            "name":"installers-rs",
            "operations":["list","info","preview","reinterpret_names","extract","test","hash"],
            "write":false,
            "encrypted_content":false,
        }, {
            "name":"game-archives-rs",
            "operations":["list","info","preview","reinterpret_names","extract","test","hash"],
            "write":false,
            "encrypted_content":false,
        }, {
            "name":"engines-rs",
            "operations":["list","info","preview","reinterpret_names","extract","test","hash"],
            "write":false,
            "encrypted_content":false,
        }, {
            "name":"asar-rs",
            "operations":["list","info","preview","extract","delete","rename","new_folder","test","add_files","hash"],
            "write":true,
            "encrypted_content":false,
        }, {
            "name":"outlook-rs",
            "operations":["list","info","preview","reinterpret_names","extract","test","hash"],
            "write":false,
            "encrypted_content":false,
        }, {
            "name":"arc-rs",
            "operations":["list","info","preview","reinterpret_names","extract","test","hash"],
            "write":false,
            "encrypted_content":true,
        }, {
            "name":"ace-rs",
            "operations":["list","info","preview","reinterpret_names","extract","test","hash"],
            "write":false,
            "encrypted_content":true,
        }],
    }});
    validate_smoke_output(2, &serde_json::to_vec(&doctor)?)?;
    for operation in ["reinterpret_names", "convert_filenames"] {
        let mut missing = doctor.clone();
        missing["data"]["providers"][0]["operations"]
            .as_array_mut()
            .unwrap()
            .retain(|value| value != operation);
        assert!(validate_smoke_output(2, &serde_json::to_vec(&missing)?).is_err());
    }
    let mut missing_create = doctor.clone();
    missing_create["data"]["providers"][0]["write"] = json!(false);
    assert!(validate_smoke_output(2, &serde_json::to_vec(&missing_create)?).is_err());
    // A build whose ZIP provider cannot decrypt, or lacks a method, fails.
    let mut narrowed = doctor.clone();
    narrowed["data"]["providers"][0]["encrypted_content"] = json!(false);
    assert!(validate_smoke_output(2, &serde_json::to_vec(&narrowed)?).is_err());
    let mut without_ppmd = doctor.clone();
    without_ppmd["data"]["providers"][0]["extraction_compression"]
        .as_array_mut()
        .unwrap()
        .retain(|value| value != "ppmd");
    assert!(validate_smoke_output(2, &serde_json::to_vec(&without_ppmd)?).is_err());
    // The stream provider takes no edits, and a build without it fails.
    let mut editable = doctor.clone();
    editable["data"]["providers"][1]["operations"]
        .as_array_mut()
        .unwrap()
        .push(json!("delete"));
    assert!(validate_smoke_output(2, &serde_json::to_vec(&editable)?).is_err());
    // A build without the RAR provider, or one whose RAR provider cannot
    // decrypt content, fails.
    let mut without_rar = doctor.clone();
    without_rar["data"]["archive_provider_count"] = json!(2);
    without_rar["data"]["providers"]
        .as_array_mut()
        .unwrap()
        .truncate(2);
    assert!(validate_smoke_output(2, &serde_json::to_vec(&without_rar)?).is_err());
    let mut not_decrypting = doctor.clone();
    not_decrypting["data"]["providers"][2]["encrypted_content"] = json!(false);
    assert!(validate_smoke_output(2, &serde_json::to_vec(&not_decrypting)?).is_err());
    // A build that does not list the LHA provider fails.
    let mut without_lha = doctor.clone();
    without_lha["data"]["archive_provider_count"] = json!(15);
    without_lha["data"]["providers"]
        .as_array_mut()
        .unwrap()
        .truncate(15);
    assert!(validate_smoke_output(2, &serde_json::to_vec(&without_lha)?).is_err());
    // A build without the TAR provider fails.
    let mut without_tar = doctor.clone();
    without_tar["data"]["archive_provider_count"] = json!(4);
    without_tar["data"]["providers"]
        .as_array_mut()
        .unwrap()
        .truncate(4);
    assert!(validate_smoke_output(2, &serde_json::to_vec(&without_tar)?).is_err());
    // A build without the package readers, or whose packages could be
    // written, fails.
    let mut without_packages = doctor.clone();
    without_packages["data"]["archive_provider_count"] = json!(5);
    without_packages["data"]["providers"]
        .as_array_mut()
        .unwrap()
        .truncate(5);
    assert!(validate_smoke_output(2, &serde_json::to_vec(&without_packages)?).is_err());
    let mut writing = doctor.clone();
    writing["data"]["providers"][6]["write"] = json!(true);
    assert!(validate_smoke_output(2, &serde_json::to_vec(&writing)?).is_err());
    let mut zip_only = doctor.clone();
    zip_only["data"]["archive_provider_count"] = json!(1);
    zip_only["data"]["supported_archive_formats"] = json!(["zip", "zip64"]);
    zip_only["data"]["providers"]
        .as_array_mut()
        .unwrap()
        .truncate(1);
    assert!(validate_smoke_output(2, &serde_json::to_vec(&zip_only)?).is_err());
    Ok(())
}

#[test]
fn extraction_smoke_checks_actual_delivered_bytes_and_source_preservation() -> Result<()> {
    let directory = Directory::new()?;
    let original = b"independent source bytes";
    fs::write(directory.0.join("arcforge-smoke.zip"), original)?;
    assert!(validate_extracted_fixture(&directory.0, original).is_err());
    let destination = directory.0.join(SMOKE_EXTRACT_DIRECTORY);
    fs::create_dir_all(destination.join("folder"))?;
    fs::write(destination.join("hello.txt"), b"Hello from ArcForge.\n")?;
    fs::write(destination.join("folder/Привет.txt"), "Привет из ZIP.\n")?;
    validate_extracted_fixture(&directory.0, original)?;
    fs::write(destination.join("hello.txt"), b"corrupt")?;
    assert!(validate_extracted_fixture(&directory.0, original).is_err());
    fs::write(destination.join("hello.txt"), b"Hello from ArcForge.\n")?;
    fs::write(destination.join("unexpected.txt"), b"unexpected")?;
    assert!(validate_extracted_fixture(&directory.0, original).is_err());
    fs::remove_file(destination.join("unexpected.txt"))?;
    fs::write(directory.0.join("arcforge-smoke.zip"), b"changed")?;
    assert!(validate_extracted_fixture(&directory.0, original).is_err());
    Ok(())
}

#[test]
fn sevenz_smoke_checks_extracted_bytes_and_source_preservation() -> Result<()> {
    let directory = Directory::new()?;
    let created = b"created 7z fixture bytes";
    let archive = directory.0.join(SMOKE_CREATED_SEVENZ);
    let input = directory.0.join(SMOKE_SEVENZ_INPUT);
    let destination = directory.0.join(SMOKE_SEVENZ_DESTINATION);
    let extracted = destination.join(SMOKE_SEVENZ_INPUT);
    fs::create_dir(&destination)?;
    fs::write(&archive, created)?;
    fs::write(&input, SMOKE_CREATE_TEXT)?;
    fs::write(&extracted, SMOKE_CREATE_TEXT)?;
    validate_sevenz_extraction(&directory.0, created)?;
    fs::write(&extracted, b"wrong bytes")?;
    assert!(validate_sevenz_extraction(&directory.0, created).is_err());
    fs::write(&extracted, SMOKE_CREATE_TEXT)?;
    fs::write(&archive, b"changed")?;
    assert!(validate_sevenz_extraction(&directory.0, created).is_err());
    fs::write(&archive, created)?;
    fs::write(&input, b"changed")?;
    assert!(validate_sevenz_extraction(&directory.0, created).is_err());
    Ok(())
}

#[test]
fn reference_sevenz_smoke_requires_empty_entries_and_an_unchanged_archive() -> Result<()> {
    let directory = Directory::new()?;
    let destination = directory.0.join(SMOKE_REFERENCE_SEVENZ_DESTINATION);
    let source = directory.0.join(SMOKE_REFERENCE_SEVENZ);
    let original =
        decode_smoke_fixture(include_str!("../../../tests/fixtures/7zip-26.06-solid.hex"))?;
    fs::write(&source, &original)?;
    fs::create_dir_all(destination.join("Docs"))?;
    fs::write(
        destination.join("Docs/Guide.txt"),
        b"ArcForge 7z reference fixture\n",
    )?;
    fs::write(
        destination.join("README.txt"),
        b"archive members stay separate\n",
    )?;
    fs::write(destination.join("Blank.txt"), [])?;
    assert!(validate_reference_sevenz_extraction(&directory.0, &original).is_err());
    fs::create_dir(destination.join("Empty"))?;
    validate_reference_sevenz_extraction(&directory.0, &original)?;
    let unexpected = destination.join("Empty/unexpected");
    fs::create_dir(&unexpected)?;
    assert!(validate_reference_sevenz_extraction(&directory.0, &original).is_err());
    fs::remove_dir(unexpected)?;
    fs::remove_file(destination.join("Blank.txt"))?;
    assert!(validate_reference_sevenz_extraction(&directory.0, &original).is_err());
    fs::write(destination.join("Blank.txt"), [])?;
    let mut changed = original.clone();
    changed[0] ^= 1;
    fs::write(source, changed)?;
    assert!(validate_reference_sevenz_extraction(&directory.0, &original).is_err());
    Ok(())
}

#[test]
fn unpack_rejects_zip64_locator_before_allocating_directory() -> Result<()> {
    let directory = Directory::new()?;
    let archive = directory.0.join("locator.zip");
    let mut writer = zip::ZipWriter::new(File::create(&archive)?);
    writer.start_file(
        "bundle/file",
        zip::write::SimpleFileOptions::default()
            .system(zip::System::Unix)
            .compression_method(zip::CompressionMethod::Stored)
            .unix_permissions(0o644),
    )?;
    writer.write_all(b"payload")?;
    writer.finish()?;
    let original = fs::read(&archive)?;
    let position = original
        .windows(4)
        .rposition(|bytes| bytes == b"PK\x05\x06")
        .unwrap();
    let mut invalid = original[..position].to_vec();
    let mut locator = [0; 20];
    locator[..4].copy_from_slice(b"PK\x06\x07");
    locator[16..20].copy_from_slice(&1_u32.to_le_bytes());
    invalid.extend_from_slice(&locator);
    invalid.extend_from_slice(&original[position..]);
    fs::write(&archive, invalid)?;
    assert!(
        unpack::unpack(&archive, "zip", "bundle")
            .err()
            .unwrap()
            .to_string()
            .contains("ZIP directory")
    );
    Ok(())
}

fn zip_name_fixture(path: &Path, names: &[&str]) -> Result<Vec<u8>> {
    let mut writer = zip::ZipWriter::new(File::create(path)?);
    for name in names {
        writer.start_file(
            *name,
            zip::write::SimpleFileOptions::default()
                .system(zip::System::Unix)
                .compression_method(zip::CompressionMethod::Stored)
                .unix_permissions(0o644),
        )?;
        writer.write_all(b"payload")?;
    }
    writer.finish()?;
    Ok(fs::read(path)?)
}

#[test]
fn unpack_rejects_duplicate_raw_zip_names_hidden_by_index() -> Result<()> {
    let directory = Directory::new()?;
    let path = directory.0.join("duplicate.zip");
    let mut bytes = zip_name_fixture(&path, &["bundle/first", "bundle/other"])?;
    let positions: Vec<_> = bytes
        .windows(12)
        .enumerate()
        .filter_map(|(index, bytes)| (bytes == b"bundle/other").then_some(index))
        .collect();
    assert_eq!(positions.len(), 2, "one local and one central filename");
    for index in positions {
        bytes[index..index + 12].copy_from_slice(b"bundle/first");
    }
    fs::write(&path, bytes)?;
    assert!(unpack::unpack(&path, "zip", "bundle").is_err());
    Ok(())
}

#[test]
fn unpack_rejects_disagreement_between_local_and_central_zip_names() -> Result<()> {
    let directory = Directory::new()?;
    let path = directory.0.join("disagreement.zip");
    let mut bytes = zip_name_fixture(&path, &["bundle/first"])?;
    let local = bytes
        .windows(12)
        .position(|bytes| bytes == b"bundle/first")
        .unwrap();
    bytes[local..local + 12].copy_from_slice(b"bundle/other");
    fs::write(&path, bytes)?;
    assert!(unpack::unpack(&path, "zip", "bundle").is_err());
    Ok(())
}

#[test]
fn unpack_preserves_generated_gnu_long_names() -> Result<()> {
    let directory = Directory::new()?;
    let stage = directory.0.join("stage");
    fs::create_dir(&stage)?;
    let name = format!("{}.txt", "long".repeat(30));
    fs::write(stage.join(&name), b"long-name payload")?;
    let path = directory.0.join("long.tar.gz");
    crate::package::write_tar(&stage, "bundle", &path)?;
    let unpacked = unpack::unpack(&path, "tar.gz", "bundle")?;
    assert_eq!(fs::read(unpacked.0.join(name))?, b"long-name payload");
    Ok(())
}

#[test]
fn unpack_rejects_unexpected_pax_metadata() -> Result<()> {
    let directory = Directory::new()?;
    let path = directory.0.join("pax.tar.gz");
    let gzip = flate2::write::GzEncoder::new(File::create(&path)?, flate2::Compression::default());
    let mut writer = tar::Builder::new(gzip);
    let payload = b"16 comment=note\n";
    let mut extension = tar::Header::new_gnu();
    extension.set_path("bundle/metadata")?;
    extension.set_entry_type(tar::EntryType::XHeader);
    extension.set_size(payload.len() as u64);
    extension.set_mode(0o644);
    extension.set_cksum();
    writer.append(&extension, &payload[..])?;
    let mut file = tar::Header::new_gnu();
    file.set_path("bundle/file")?;
    file.set_size(0);
    file.set_mode(0o644);
    file.set_cksum();
    writer.append(&file, std::io::empty())?;
    writer.into_inner()?.finish()?;
    assert!(unpack::unpack(&path, "tar.gz", "bundle").is_err());
    Ok(())
}

#[test]
fn unpack_rejects_paths_links_and_case_collisions() -> Result<()> {
    let directory = Directory::new()?;
    let archive = directory.0.join("test.zip");
    for names in [
        vec!["bundle/../escaped"],
        vec!["/absolute"],
        vec!["bundle/C:/file"],
        vec!["bundle/a\\b"],
        vec!["bundle/NUL.txt"],
        vec!["bundle/name."],
        vec!["bundle/A", "bundle/a"],
    ] {
        let mut writer = zip::ZipWriter::new(File::create(&archive)?);
        for name in names {
            writer.start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .system(zip::System::Unix)
                    .compression_method(zip::CompressionMethod::Stored)
                    .unix_permissions(0o644),
            )?;
            writer.write_all(b"payload")?;
        }
        writer.finish()?;
        assert!(unpack::unpack(&archive, "zip", "bundle").is_err());
    }
    let archive = directory.0.join("test.tar.gz");
    for entry_type in [tar::EntryType::Symlink, tar::EntryType::Link] {
        let gzip =
            flate2::write::GzEncoder::new(File::create(&archive)?, flate2::Compression::default());
        let mut writer = tar::Builder::new(gzip);
        let mut header = tar::Header::new_gnu();
        header.set_path("bundle/link")?;
        header.set_link_name("../../outside")?;
        header.set_entry_type(entry_type);
        header.set_size(0);
        header.set_mode(0o644);
        header.set_cksum();
        writer.append(&header, std::io::empty())?;
        writer.into_inner()?.finish()?;
        assert!(unpack::unpack(&archive, "tar.gz", "bundle").is_err());
    }
    assert!(!directory.0.join("escaped").exists());
    assert!(!directory.0.join("outside").exists());
    Ok(())
}

#[test]
fn sevenz_writer_evidence_is_reserved_for_package_verification() {
    fn parse(arguments: &[&str]) -> Result<crate::Options> {
        crate::parse_options(arguments.iter().map(std::ffi::OsString::from))
    }

    let arguments = ["--sevenz-write-evidence", "sevenz-proof"];
    let options = parse(&arguments).expect("a new output directory is accepted");
    assert!(crate::validate_options("verify-package", &options).is_ok());
    assert!(crate::validate_options("verify-release", &options).is_err());
    assert!(parse(&["--sevenz-write-evidence"]).is_err());
    assert!(parse(&["--sevenz-write-evidence", "--large-zip64"]).is_err());
    assert!(parse(&arguments.repeat(2)).is_err());
}

#[test]
fn sevenz_writer_evidence_checks_the_independent_reader_and_exact_payload() -> Result<()> {
    let version = b"\n7-Zip 26.06 (arm64)\nCodecs:\n";
    let archive = b"archive generated by the unpacked CLI";
    let payload = SMOKE_CREATE_TEXT.as_bytes();
    let checks = sevenz_write_checks(version, payload, archive)?;
    assert_eq!(checks["reader_version"], "7-Zip 26.06 (arm64)");
    assert_eq!(checks["member"], SMOKE_SEVENZ_INPUT);
    assert_eq!(
        checks["archive_sha256"],
        format!("{:x}", Sha256::digest(archive))
    );
    assert_eq!(checks["sha256"], format!("{:x}", Sha256::digest(payload)));
    assert!(sevenz_write_checks(b"ArcForge CLI", payload, archive).is_err());
    assert!(sevenz_write_checks(version, b"wrong bytes", archive).is_err());
    Ok(())
}

#[test]
fn only_x86_64_macos_may_run_under_rosetta_and_must_say_so() -> Result<()> {
    let manifest = Manifest::load(&crate::workspace_root()?)?;
    let build = json!({"target": "x"});
    let digest = "0".repeat(64);
    let intel = manifest.target("x86_64-apple-darwin")?;
    let mut translated = evidence_fixture(intel, &build, &digest);
    translated["host_target"] = json!("aarch64-apple-darwin");
    translated["translation"] = json!(crate::package::ROSETTA);
    validate_evidence(&translated, intel, &build, &digest)?;
    // The Apple silicon host without the record, or another translation.
    let mut unrecorded = translated.clone();
    unrecorded.as_object_mut().unwrap().remove("translation");
    assert!(validate_evidence(&unrecorded, intel, &build, &digest).is_err());
    let mut other = translated.clone();
    other["translation"] = json!("emulated");
    assert!(validate_evidence(&other, intel, &build, &digest).is_err());
    // A native record that claims a translation, and any other target.
    let mut claimed = evidence_fixture(intel, &build, &digest);
    claimed["translation"] = json!(crate::package::ROSETTA);
    assert!(validate_evidence(&claimed, intel, &build, &digest).is_err());
    for target in manifest
        .targets
        .iter()
        .filter(|target| target.target != intel.target)
    {
        let mut evidence = evidence_fixture(target, &build, &digest);
        evidence["host_target"] = json!("aarch64-apple-darwin");
        evidence["translation"] = json!(crate::package::ROSETTA);
        assert!(validate_evidence(&evidence, target, &build, &digest).is_err());
    }
    Ok(())
}

#[test]
fn a_host_runs_its_own_target_and_never_another_platform() {
    use crate::package::{Execution, execution};
    assert_eq!(
        execution("x86_64-unknown-linux-gnu", "x86_64-unknown-linux-gnu"),
        Some(Execution::Native)
    );
    assert_eq!(
        execution("aarch64-apple-darwin", "aarch64-unknown-linux-gnu"),
        None
    );
    assert_eq!(
        execution("x86_64-apple-darwin", "aarch64-apple-darwin"),
        None
    );
    for host in ["x86_64-apple-darwin", "aarch64-apple-darwin"] {
        assert_eq!(execution(host, UNIVERSAL), Some(Execution::Native));
    }
    assert_eq!(execution("x86_64-unknown-linux-gnu", UNIVERSAL), None);
    assert_eq!(
        execution("aarch64-pc-windows-msvc", "x86_64-pc-windows-msvc"),
        None
    );
}

#[test]
fn packaged_reads_cover_the_package_and_cabinet_reference_fixtures() -> Result<()> {
    let section = conformance::passing_section(LINUX)?;
    let cases = section["cases"].as_array().ok_or("no conformance cases")?;
    for fixture in [
        "ar/gnu-long.a",
        "ar/bsd-long.a",
        "cpio/newc.cpio",
        "cpio/ditto.cpgz",
        "deb/xz.deb",
        "deb/stored.deb",
        "rpm/v4-xz.rpm",
        "rpm/v6-gzip-signed.rpm",
        "xar/gzip-sha256.xar",
        "xar/bzip2-sha512.xar",
        "pkg/component.pkg",
        "cab/stored",
        "cab/mszip",
        "cab/lzx",
        "cab/stored-set",
        "cab/mszip-set",
        "cab/lzx-set",
        "wim/stored",
        "wim/xpress",
        "wim/lzx",
        "wim/lzms",
        "wim/two-images",
        "wim/solid",
        "wim/split",
        "deflate-raw/text.deflate",
        "lzma2-raw/text.lzma2",
        "ole-cfb/storage-v3",
        "ole-cfb/storage-v4",
        "msi/module",
        "pdf/stored-files",
        "pdf/no-images-aes-256",
        "pe/bitmap",
        "quake-pak/pack",
        "quake-pak/wad2",
        "object-files/elf",
        "nsis/solid-lzma",
        "inno/solid-zip",
        "aar/plain",
        "ihex/notes",
        "uefi/nested",
        "mbr/extended",
        "gpt/primary",
        "apm/apple",
        "raw-disk/whole",
        "el-torito/isohybrid",
        "fat/fat12",
        "fat/fat16",
        "fat/fat32",
        "exfat/volume",
        "ntfs/volume",
        "ext2/1024",
        "ext3/1024",
        "ext4/1024",
        "vdi/dynamic",
        "vdi/fixed",
        "vhd/dynamic",
        "vhd/fixed",
        "qcow/v1",
        "qcow2/v2",
        "qcow2/v3",
        "vmdk/sparse",
        "qcow2/zlib",
        "qcow2/zstd",
        "vmdk/stream",
        "vhdx/dynamic",
        "vhdx/fixed",
        "dmg/udro",
        "dmg/udzo",
        "dmg/udbz",
        "dmg/ulfo",
        "dmg/ulmo",
        "cramfs/little",
        "cramfs/big",
        "squashfs/fragment",
        "squashfs/stored",
        "squashfs/export",
        "squashfs/xz",
        "squashfs/zstd",
        "squashfs/lzo",
        "squashfs/lz4",
        "squashfs/lzma",
        "squashfs/tar2sqfs",
        "iso9660/rock-ridge",
        "udf/hdiutil-1.50",
        "udf/newfs-2.50",
        "cue/mode2-2336",
        "nrg/track-at-once",
        "mds/two-sessions",
        "isz/zlib",
        "cd-sectors/mode1",
        "disc-sessions/genisoimage",
    ] {
        for operation in ["list", "test", "raw_extract"] {
            let id = format!("{fixture}/{operation}");
            assert!(cases.iter().any(|case| case["id"] == id), "missing {id}");
        }
    }
    for (id, second_part, digest) in [
        (
            "cab/stored-set/list",
            "none-set2.cab",
            "2b3f4cba020cadc7d8b1dc0b6280191677de10aaa79f80b37f5aa23dd68fa708",
        ),
        (
            "cab/mszip-set/list",
            "mszip-set2.cab",
            "f366ed51dcdb4f3e471dbc9acc84d12e8d1ad3fefa896542a87c78779cbd9b8b",
        ),
        (
            "cab/lzx-set/list",
            "lzx-set2.cab",
            "72331a833a8f875909d1e25c3e9956b41b23df20bd245ace51ddf4409445bae8",
        ),
    ] {
        let case = cases.iter().find(|case| case["id"] == id).ok_or(id)?;
        assert_eq!(
            case["fixture"],
            format!("tests/fixtures/cab-corpus.txt#{second_part}"),
        );
        assert_eq!(case["input_sha256"], digest);
    }
    Ok(())
}

/// Runs the checks of `verify-package` that need only the CLI against one a
/// developer built, for example `ARCFORGE_CONFORMANCE_CLI=target/debug/afc`:
/// the smoke commands with the capability contract, the conformance cases, and
/// with `ARCFORGE_CONFORMANCE_READERS=1` the independent readers too.
/// Without the variable the test has nothing to run.
#[test]
fn packaged_conformance_passes_with_a_built_cli() -> Result<()> {
    let Some(cli) = std::env::var_os("ARCFORGE_CONFORMANCE_CLI") else {
        return Ok(());
    };
    let cli = std::path::absolute(PathBuf::from(cli))?;
    let bundle = Directory::new()?;
    let name = cli.file_name().ok_or("the CLI path has no file name")?;
    fs::copy(&cli, bundle.0.join(name))?;
    let name = name.to_str().ok_or("non-UTF-8 CLI name")?;
    let root = crate::workspace_root()?;
    let target = crate::package::host_target(&root)?;
    let mut programs = Manifest::load(&root)?.target(&target)?.clone();
    programs.cli = Some(name.into());
    // The window reports its version in the same words as the CLI, which
    // stands in for it here.
    programs.gui = name.into();
    smoke(&bundle.0, &programs)?;
    let mut run = conformance::run(&bundle.0, name)?;
    if std::env::var_os("ARCFORGE_CONFORMANCE_READERS").is_some() {
        let output = bundle.0.join("readers");
        conformance::read_independently(
            &root,
            &mut run,
            &output,
            &json!({"schema_version": 1}),
            &target,
        )?;
        conformance::validate(&conformance::section(run.cases.clone()), &target)?;
        println!("{}", serde_json::to_string_pretty(&run.cases)?);
    }
    Ok(())
}

const LINUX: &str = "x86_64-unknown-linux-gnu";
/// The one target without an UnRAR program, as the manifest's
/// `reader_exceptions` says.
const WITHOUT_UNRAR: &str = "aarch64-unknown-linux-gnu";

/// A packaged write counts only with an independent reader that passed,
/// on every target; a missing one is accepted where the manifest says that
/// the target has none, and there a reader that passed means the exception
/// must go.
#[test]
fn packaged_writes_need_an_independent_reader_that_passed() -> Result<()> {
    let check = |id: &str, target: &str, reader: Value| -> Result<()> {
        let mut section = conformance::passing_section(target)?;
        let case = section["cases"]
            .as_array_mut()
            .and_then(|cases| cases.iter_mut().find(|case| case["id"] == id))
            .ok_or("no such case")?;
        case["independent_reader"] = reader;
        conformance::validate(&section, target)
    };
    let passed = json!({"name": "UnRAR", "version": "7.23", "outcome": "passed"});
    let missing = json!({"outcome": "unavailable", "reason": "no program"});
    for target in [LINUX, WITHOUT_UNRAR] {
        conformance::validate(&conformance::passing_section(target)?, target)?;
        for id in [
            "brotli/packaged-inputs/create",
            "tar-pax/packaged-inputs-gzip/create",
        ] {
            check(id, target, passed.clone())?;
            for reader in [
                missing.clone(),
                Value::Null,
                json!({"outcome": "not_run"}),
                json!({"outcome": "deferred", "reason": "read on another branch"}),
                json!({"name": "", "version": "1", "outcome": "passed"}),
                json!({"name": "zstd", "version": "", "outcome": "passed"}),
            ] {
                let text = reader.to_string();
                assert!(check(id, target, reader).is_err(), "{id} {target} {text}");
            }
        }
    }
    let rar = "rar/packaged-inputs/create";
    check(rar, LINUX, passed.clone())?;
    assert!(check(rar, LINUX, missing.clone()).is_err());
    check(rar, WITHOUT_UNRAR, missing)?;
    assert!(check(rar, WITHOUT_UNRAR, json!({"outcome": "unavailable"})).is_err());
    let error = check(rar, WITHOUT_UNRAR, passed).expect_err("a needless exception");
    assert!(
        error.to_string().contains("remove the exception"),
        "{error}"
    );

    let mut short = conformance::passing_section(LINUX)?;
    short["cases"].as_array_mut().ok_or("no cases")?.pop();
    assert!(conformance::validate(&short, LINUX).is_err());
    let mut failed = conformance::passing_section(LINUX)?;
    failed["cases"][0]["outcome"] = json!("failed");
    assert!(conformance::validate(&failed, LINUX).is_err());
    Ok(())
}

/// Change a complete passing report and say why the release check refuses
/// it, or that it does not.
fn refused_core_report(target: &str, change: impl FnOnce(&mut Value)) -> Result<Option<String>> {
    let (mut report, manifest) = conformance::passing_core_report(target, COMMIT)?;
    change(&mut report);
    let checked = conformance::validate_core_report(&report, target, COMMIT, &manifest);
    Ok(checked.err().map(|error| error.to_string()))
}

fn core_case<'a>(report: &'a mut Value, id: &str) -> &'a mut Value {
    report["cases"]
        .as_array_mut()
        .expect("cases")
        .iter_mut()
        .find(|case| case["id"] == id)
        .expect(id)
}

#[test]
fn release_conformance_reports_must_come_from_this_revision_and_pass() -> Result<()> {
    for target in [LINUX, WITHOUT_UNRAR, "x86_64-apple-darwin"] {
        assert_eq!(refused_core_report(target, |_| ())?, None);
    }
    let broken: [(&str, Value); 8] = [
        ("target", json!(WITHOUT_UNRAR)),
        (
            "source",
            json!({"revision": "0".repeat(40), "dirty": false}),
        ),
        ("source", json!({"revision": COMMIT, "dirty": true})),
        ("manifest_sha256", json!("n".repeat(64))),
        ("failed", json!(1)),
        ("passed", json!(3)),
        ("version", json!(2)),
        ("translation", json!("rosetta-2")),
    ];
    for (name, value) in broken {
        let error = refused_core_report(LINUX, |report| report[name] = value)?.expect(name);
        assert!(error.starts_with(LINUX), "{name}: {error}");
    }
    // Only x86_64 macOS is released from a machine that translates it.
    let rosetta = |report: &mut Value| report["translation"] = json!("rosetta-2");
    assert_eq!(refused_core_report("x86_64-apple-darwin", rosetta)?, None);
    Ok(())
}

/// A report that leaves cases out proves nothing about them, however many
/// of its own cases passed; and a case must be the one the manifest
/// describes now.
#[test]
fn a_core_report_must_hold_every_case_of_the_manifest() -> Result<()> {
    let one = refused_core_report(LINUX, |report| {
        report["cases"].as_array_mut().expect("cases").truncate(1);
        report["passed"] = json!(1);
    })?
    .expect("one case stands for all");
    assert!(one.contains("gzip/no-name.gz/detect"), "{one}");
    let added = refused_core_report(LINUX, |report| {
        let case = report["cases"][0].clone();
        let cases = report["cases"].as_array_mut().expect("cases");
        cases.push(case);
        let count = cases.len();
        report["passed"] = json!(count);
    })?;
    assert!(added.expect("a case twice").contains("twice"));
    for (id, name, value) in [
        ("zip/cpython-zipfile/list", "outcome", json!("failed")),
        (
            "zip/cpython-zipfile/list",
            "case_sha256",
            json!("0".repeat(64)),
        ),
        (
            "zip/cpython-zipfile/list",
            "input_sha256",
            json!("0".repeat(64)),
        ),
        ("zip/cpython-zipfile/list", "fixture", json!("other.zip")),
        ("zip/cpython-zipfile/list", "provider", json!("zip-scan")),
        ("zip/cpython-zipfile/raw_extract", "assertion", Value::Null),
        ("zip/cpython-zipfile/truncated", "category", Value::Null),
        ("zip/cpython-zipfile/truncated", "input_sha256", Value::Null),
        ("zip/cpython-zipfile/truncated", "operation", json!("list")),
    ] {
        let error = refused_core_report(LINUX, |report| core_case(report, id)[name] = value)?
            .unwrap_or_else(|| panic!("{id} {name} is accepted"));
        assert!(error.contains(id), "{name}: {error}");
    }
    Ok(())
}

/// A report from a machine without the reading programs, and one whose
/// writes name no reader at all.
#[test]
fn a_core_report_needs_an_independent_reader_that_passed_for_every_write() -> Result<()> {
    let missing =
        json!({"name": "", "version": "", "outcome": "unavailable", "reason": "not installed"});
    let with_readers = |target: &str, formats: Option<&str>, reader: &Value| {
        refused_core_report(target, |report| {
            for case in report["cases"].as_array_mut().expect("cases") {
                let wanted = formats.is_none_or(|format| case["format"] == format);
                if wanted && case.get("independent_reader").is_some() {
                    case["independent_reader"] = reader.clone();
                }
            }
        })
    };
    for reader in [&missing, &Value::Null] {
        for format in [None, Some("zip"), Some("rar")] {
            let refused = with_readers(LINUX, format, reader)?;
            assert!(refused.is_some(), "{format:?} {reader}");
        }
    }
    assert_eq!(with_readers(WITHOUT_UNRAR, Some("rar"), &missing)?, None);
    assert!(with_readers(WITHOUT_UNRAR, Some("zip"), &missing)?.is_some());
    let passed = json!({"name": "UnRAR", "version": "7.23", "outcome": "passed"});
    let needless = with_readers(WITHOUT_UNRAR, Some("rar"), &passed)?;
    assert!(
        needless
            .expect("a needless exception")
            .contains("remove the exception")
    );
    Ok(())
}

/// Checks a report the core harness wrote, named by
/// `ARCFORGE_CORE_CONFORMANCE_REPORT`, against this checkout's commit and
/// manifest for the host target. Without the variable the test has
/// nothing to check.
#[test]
fn a_core_conformance_report_from_this_checkout_validates() -> Result<()> {
    let Some(path) = std::env::var_os("ARCFORGE_CORE_CONFORMANCE_REPORT") else {
        return Ok(());
    };
    let root = crate::workspace_root()?;
    let report: Value = serde_json::from_slice(&fs::read(path)?)?;
    let (commit, _) = source_state(&root)?;
    let cases = conformance::validate_core_report(
        &report,
        &crate::package::host_target(&root)?,
        &commit.ok_or("no commit")?,
        &conformance::CoreManifest::read(&root)?,
    )?;
    println!("{cases} cases");
    Ok(())
}

#[test]
fn the_msi_script_runs_every_required_check_in_order() {
    let script = include_str!("../../../scripts/check_windows_msi.ps1");
    let checks: Vec<_> = script
        .lines()
        .filter_map(|line| line.strip_prefix("Invoke-Check '"))
        .filter_map(|line| line.split('\'').next())
        .collect();
    assert_eq!(checks, super::msi::REQUIRED);
}

/// The release gate's universal bundle (#570): it needs all its assets, the
/// per-architecture bundles it was merged from, and evidence recorded on
/// both kinds of Mac.
#[test]
fn release_requires_the_universal_bundle_and_evidence_from_both_macs() -> Result<()> {
    let directory = Directory::new()?;
    let root = directory.0.join("source");
    let dist = directory.0.join("dist");
    let manifest = release_fixture(&root, &dist)?;
    let target = &manifest.universal;
    let options = Options {
        directory: Some(dist.clone()),
        commit: Some(COMMIT.to_owned()),
        ..Options::default()
    };
    verify_release(&root, &options)?;
    let refused = |expected: &str| {
        let error = verify_release(&root, &options)
            .err()
            .unwrap_or_else(|| panic!("accepted: {expected}"))
            .to_string();
        assert!(error.contains(expected), "{expected}: {error}");
    };

    // Every asset of the universal bundle is required.
    let assets: Vec<_> = target
        .asset_names()
        .into_iter()
        .chain(target.disk_image_asset_names())
        .collect();
    assert_eq!(assets.len(), 8);
    for name in &assets {
        let held = directory.0.join("held");
        fs::rename(dist.join(name), &held)?;
        refused(&format!("missing: [\"{name}\"]"));
        fs::rename(&held, dist.join(name))?;
    }
    // A run that does not merge it says so, and then has none of its files.
    let without = Options {
        without_universal: true,
        directory: options.directory.clone(),
        commit: options.commit.clone(),
        ..Options::default()
    };
    let error = verify_release(&root, &without).unwrap_err().to_string();
    assert!(
        error.contains("unexpected") && error.contains(&target.filename()),
        "{error}"
    );

    let [intel, arm] = ["x86_64-apple-darwin", "aarch64-apple-darwin"];
    for name in [
        target.evidence_filename(intel),
        target.disk_image_evidence_filename(intel).unwrap(),
    ] {
        let path = dist.join(&name);
        let original = fs::read(&path)?;
        let with = |change: &dyn Fn(&mut Value), expected: &str| -> Result<()> {
            let mut evidence: Value = serde_json::from_slice(&original)?;
            change(&mut evidence);
            fs::write(&path, serde_json::to_vec(&evidence)?)?;
            refused(expected);
            Ok(())
        };
        // Rosetta 2 does not count as the Intel check, recorded as a
        // translation or not.
        with(
            &|evidence| evidence["translation"] = json!(crate::package::ROSETTA),
            "evidence for universal-apple-darwin",
        )?;
        with(
            &|evidence| evidence["machine"]["apple_silicon"] = json!(true),
            "evidence for universal-apple-darwin",
        )?;
        with(
            &|evidence| {
                evidence.as_object_mut().unwrap().remove("machine");
            },
            "evidence for universal-apple-darwin",
        )?;
        // Nor does the other architecture's evidence under this name.
        with(
            &|evidence| {
                record_host(evidence, target, arm).unwrap();
            },
            "was recorded on",
        )?;
        fs::write(&path, &original)?;
    }
    let path = dist.join(target.evidence_filename(arm));
    let original = fs::read(&path)?;
    let mut evidence: Value = serde_json::from_slice(&original)?;
    evidence["slices"][0]["code_sha256"] = json!("0".repeat(64));
    fs::write(&path, serde_json::to_vec(&evidence)?)?;
    refused("names other code");
    fs::write(&path, &original)?;
    verify_release(&root, &options)?;

    // A per-architecture bundle packaged again after the merge: the build
    // record names the archives the universal bundle comes from.
    let built = manifest.target(arm)?;
    fs::write(root.join("docs/example.md"), b"changed\n")?;
    for target in &manifest.targets {
        let build = build_info(&manifest, target, Some(COMMIT), false);
        bundle_fixture(&root, &dist, target, &build)?;
    }
    refused("merged_from");
    universal_fixture(&root, &dist, &manifest)?;
    verify_release(&root, &options)?;

    // Without the universal bundle, when the run says so.
    for name in &assets {
        fs::remove_file(dist.join(name))?;
    }
    refused("missing");
    verify_release(&root, &without)?;
    // Both architectures must be the checkout's own revision to merge.
    let dirty = build_info(&manifest, built, Some(COMMIT), true);
    bundle_fixture(&root, &dist, built, &dirty)?;
    let error = universal::parts(&root, &dist, &manifest, Some(COMMIT), false)
        .err()
        .unwrap()
        .to_string();
    assert!(
        error.contains("needs the aarch64-apple-darwin bundle of this revision")
            && error.contains("source_dirty is true instead of false"),
        "{error}"
    );
    let other = build_info(&manifest, built, Some(&"f".repeat(40)), false);
    bundle_fixture(&root, &dist, built, &other)?;
    let error = universal::parts(&root, &dist, &manifest, Some(COMMIT), false)
        .err()
        .unwrap()
        .to_string();
    assert!(
        error.contains("source_commit is \"ffff") && error.contains(COMMIT),
        "{error}"
    );
    Ok(())
}

/// Unpacked per-architecture bundles, without their archives.
fn unpacked_parts<'a>(
    root: &Path,
    dist: &Path,
    manifest: &'a Manifest,
) -> Result<Vec<universal::Part<'a>>> {
    fixture_root(root)?;
    for slice in &manifest.universal.slices {
        let target = manifest.target(&slice.target)?;
        let build = build_info(manifest, target, Some(COMMIT), false);
        bundle_fixture(root, dist, target, &build)?;
    }
    universal::parts(root, dist, manifest, Some(COMMIT), false)
}

/// What `lipo -create` and signing again do, without Apple's tools.
fn join(sources: &[PathBuf], destination: &Path) -> Result<()> {
    let images = sources
        .iter()
        .map(fs::read)
        .collect::<std::io::Result<Vec<_>>>()?;
    Ok(fs::write(
        destination,
        crate::package::macho::fixtures::universal(&images),
    )?)
}

const GUI: &str = "ArcForge.app/Contents/MacOS/arcforge";

#[test]
fn merging_needs_the_same_files_in_both_bundles() -> Result<()> {
    let manifest = Manifest::load(&crate::workspace_root()?)?;
    let directory = Directory::new()?;
    let root = directory.0.join("source");
    let dist = directory.0.join("dist");
    let parts = unpacked_parts(&root, &dist, &manifest)?;
    let staging = directory.0.join("staging");
    crate::package::universal::merge(&parts, &staging, &join)?;
    let merged = relative_files(&staging, &staging)?;
    assert!(merged.contains(GUI) && merged.contains("docs/example.md"));
    // The packager writes these for the universal bundle itself.
    for own in [
        "BUILD-INFO.json",
        "DEPENDENCIES.json",
        "DEVELOPMENT-BUNDLE.txt",
        "ArcForge.app/Contents/Resources/BUILD-INFO.json",
        macos_signing::EXTRA_FILES[1],
    ] {
        assert!(!merged.contains(own), "{own}");
    }
    let refused = |expected: &str| {
        let staging = directory.0.join("refused");
        let error = crate::package::universal::merge(&parts, &staging, &join)
            .err()
            .unwrap_or_else(|| panic!("accepted: {expected}"))
            .to_string();
        assert!(error.contains(expected), "{expected}: {error}");
    };

    let arm = &parts[1].directory.0;
    // A file that depends on the architecture, and a script in place of
    // one architecture's executable.
    for file in ["ArcForge.app/Contents/Info.plist", GUI] {
        let path = arm.join(file);
        let original = fs::read(&path)?;
        fs::write(&path, b"#!/bin/sh\n")?;
        refused(&format!("{file} differs between"));
        fs::write(&path, original)?;
    }
    // A file only one of them has.
    let extra = arm.join("ArcForge.app/Contents/MacOS/helper");
    fs::write(&extra, b"helper")?;
    refused("only in the second: [\"ArcForge.app/Contents/MacOS/helper\"]");
    fs::remove_file(extra)?;
    fs::remove_file(arm.join("docs/example.md"))?;
    refused("only in the first: [\"docs/example.md\"]");
    Ok(())
}

#[test]
fn the_universal_bundle_holds_the_code_and_files_of_its_parts() -> Result<()> {
    use crate::package::macho::{CPU_ARM64, CPU_X86_64, fixtures};
    let manifest = Manifest::load(&crate::workspace_root()?)?;
    let directory = Directory::new()?;
    let root = directory.0.join("source");
    let dist = directory.0.join("dist");
    let parts = unpacked_parts(&root, &dist, &manifest)?;
    let merged = directory.0.join("merged");
    crate::package::universal::merge(&parts, &merged, &join)?;
    fs::write(
        merged.join("DEPENDENCIES.json"),
        br#"{"target": "universal-apple-darwin"}"#,
    )?;

    let records = universal::compare(&merged, &parts)?;
    // Two slices each of the app, its CLI, the standalone CLI, the Quick
    // Look extension, the Spotlight importer, and the Share and Shortcuts
    // extensions.
    assert_eq!(records.len(), 14);
    // The two slices of one file are next to each other, Intel first.
    let gui = |records: &[Value]| {
        records
            .iter()
            .position(|record| record["file"] == GUI)
            .expect("the app is in the records")
    };
    let first = gui(&records);
    assert_eq!(records[first]["architecture"], "x86_64");
    assert_eq!(records[first + 1]["file"], GUI);
    assert_eq!(records[first + 1]["architecture"], "arm64");
    assert_ne!(
        records[first]["code_sha256"],
        records[first + 1]["code_sha256"]
    );

    let refused = |expected: &str| {
        let error = universal::compare(&merged, &parts)
            .err()
            .unwrap_or_else(|| panic!("accepted: {expected}"))
            .to_string();
        assert!(error.contains(expected), "{expected}: {error}");
    };
    let path = merged.join(GUI);
    let original = fs::read(&path)?;
    let built = |index: usize| fs::read(parts[index].directory.0.join(GUI));
    let [intel, arm] = [built(0)?, built(1)?];

    // Signed again: other signatures over the same code.
    let code = |cpu| mac_fixture_code("arcforge", cpu, Variant::Full).into_bytes();
    let sign = |cpu: u32, code: &[u8]| fixtures::signed(cpu, code, &[9; 500]);
    fs::write(
        &path,
        fixtures::universal(&[
            sign(CPU_X86_64, &code(CPU_X86_64)),
            sign(CPU_ARM64, &code(CPU_ARM64)),
        ]),
    )?;
    let signed = universal::compare(&merged, &parts)?;
    let again = gui(&signed);
    assert_eq!(signed[again]["code_sha256"], records[first]["code_sha256"]);
    assert_ne!(signed[again]["bytes"], records[first]["bytes"]);

    // One architecture's code from another build.
    let mut other = code(CPU_ARM64);
    other[0] ^= 1;
    fs::write(
        &path,
        fixtures::universal(&[intel.clone(), sign(CPU_ARM64, &other)]),
    )?;
    refused(&format!("the arm64 code of {GUI}"));
    // A missing slice, and a third one.
    fs::write(&path, &intel)?;
    refused("it holds x86_64");
    fs::write(
        &path,
        fixtures::universal(&[intel.clone(), arm.clone(), arm]),
    )?;
    refused("it holds x86_64, arm64, arm64");
    fs::write(&path, &original)?;

    // Another file, one that is not delivered, and a missing one.
    let license = merged.join("LICENSE");
    let text = fs::read(&license)?;
    fs::write(&license, b"changed")?;
    refused("LICENSE in the universal bundle differs");
    fs::write(&license, text)?;
    let extra = merged.join("ArcForge.app/Contents/Resources/extra");
    fs::write(&extra, b"extra")?;
    refused("unexpected: [\"ArcForge.app/Contents/Resources/extra\"]");
    fs::remove_file(extra)?;
    fs::write(
        merged.join("DEPENDENCIES.json"),
        br#"{"target": "universal-apple-darwin", "packages": []}"#,
    )?;
    refused("list different packages");
    fs::write(
        merged.join("DEPENDENCIES.json"),
        br#"{"target":"universal-apple-darwin"}"#,
    )?;
    universal::compare(&merged, &parts)?;
    fs::remove_file(merged.join("docs/example.md"))?;
    refused("missing: [\"docs/example.md\"]");
    Ok(())
}

#[test]
fn universal_store_bundles_keep_their_own_files_and_thin_code() -> Result<()> {
    for variant in [Variant::AppStore, Variant::UnpackerFree] {
        let manifest = Manifest::load(&crate::workspace_root()?)?.for_macos_variant(variant)?;
        let target = &manifest.universal;
        let directory = Directory::new()?;
        let root = directory.0.join("source");
        let dist = directory.0.join("dist");
        let parts = unpacked_parts(&root, &dist, &manifest)?;
        let merged = directory.0.join("merged");
        crate::package::universal::merge(&parts, &merged, &join)?;

        let application = variant.application();
        let files = relative_files(&merged, &merged)?;
        assert!(files.contains(&target.gui));
        assert!(files.iter().all(|file| !file.ends_with("afc")));
        assert!(!files.contains(&application.contents("Resources/BUILD-INFO.json")));
        assert!(!files.contains(&application.contents("_CodeSignature/CodeResources")));
        assert_eq!(
            files.iter().any(|file| file.contains("/Contents/PlugIns/")),
            variant == Variant::AppStore
        );
        assert!(target.disk_image_filename().is_none());

        // The build record binds each product to its own two input archives.
        let build = universal::build_info(&manifest, &parts, Some(COMMIT), false);
        assert_eq!(build["variant"], variant.name());
        assert_eq!(build["merged_from"].as_array().unwrap().len(), 2);
        for (slice, part) in build["merged_from"].as_array().unwrap().iter().zip(&parts) {
            assert_eq!(slice["archive"], part.target.filename());
            assert_eq!(slice["archive_sha256"], part.digest);
            assert_eq!(part.target.variant, variant);
        }
        fs::write(
            merged.join("DEPENDENCIES.json"),
            br#"{"target":"x86_64-apple-darwin"}"#,
        )?;
        let error = universal::compare(&merged, &parts)
            .expect_err("the universal dependency inventory names a thin target")
            .to_string();
        assert!(error.contains("expected universal-apple-darwin"), "{error}");
        fs::write(
            merged.join("DEPENDENCIES.json"),
            br#"{"target":"universal-apple-darwin"}"#,
        )?;
        let slices = universal::compare(&merged, &parts)?;
        assert_eq!(
            slices.len(),
            if variant == Variant::AppStore { 4 } else { 2 }
        );
        assert!(slices.iter().any(|slice| slice["architecture"] == "arm64"));
        assert!(slices.iter().any(|slice| slice["architecture"] == "x86_64"));
    }
    Ok(())
}

#[test]
fn universal_store_bundles_refuse_two_dirty_inputs_at_the_same_commit() -> Result<()> {
    for variant in [Variant::AppStore, Variant::UnpackerFree] {
        let manifest = Manifest::load(&crate::workspace_root()?)?.for_macos_variant(variant)?;
        let directory = Directory::new()?;
        let root = directory.0.join("source");
        let dist = directory.0.join("dist");
        fixture_root(&root)?;
        for slice in &manifest.universal.slices {
            let target = manifest.target(&slice.target)?;
            let build = build_info(&manifest, target, Some(COMMIT), true);
            bundle_fixture(&root, &dist, target, &build)?;
        }

        let error = universal::parts(&root, &dist, &manifest, Some(COMMIT), true)
            .err()
            .expect("accepted dirty store input")
            .to_string();
        assert!(error.contains("clean source checkout"), "{error}");
    }
    Ok(())
}

/// The machine record follows the hardware, so an x86_64 build under
/// Rosetta 2 cannot pass for an Intel Mac.
#[test]
#[cfg(target_os = "macos")]
fn only_the_macs_own_architecture_counts_as_native() -> Result<()> {
    // CI runs these tests for x86_64 under Rosetta 2, so the architecture
    // they are compiled for does not name the Mac.
    let translated = std::process::Command::new("/usr/sbin/sysctl")
        .args(["-n", "sysctl.proc_translated"])
        .output()?;
    let apple_silicon =
        cfg!(target_arch = "aarch64") || String::from_utf8(translated.stdout)?.trim() == "1";
    let (own, other) = if apple_silicon {
        ("aarch64-apple-darwin", "x86_64-apple-darwin")
    } else {
        ("x86_64-apple-darwin", "aarch64-apple-darwin")
    };
    let machine = universal::machine(own)?;
    assert_eq!(machine["apple_silicon"], apple_silicon);
    assert!(machine["os_version"].is_string() && machine["model"].is_string());
    assert!(universal::machine(other).is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn the_bundled_helpers_report_the_installed_file_names() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let manifest = Manifest::load(&crate::workspace_root()?)?;
    let target = manifest.target("aarch64-pc-windows-msvc")?;
    let folder = Directory::new()?;
    // The program reports its own file stem before any archive data is read.
    for helper in target.helpers() {
        let path = folder.0.join(helper.file);
        fs::write(
            &path,
            "#!/bin/sh\nname=${0##*/}\necho \"${name%.exe}: no archive\" >&2\nexit 2\n",
        )?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    check_helpers(&folder.0, target)?;
    let alternate = folder.0.join("arcforge-sfx-x64.exe");
    fs::write(
        alternate,
        "#!/bin/sh\necho 'arcforge-sfx: wrong name' >&2\nexit 2\n",
    )?;
    assert!(check_helpers(&folder.0, target).is_err());
    Ok(())
}

#[test]
fn public_ci_checks_windows_on_the_native_host_only_and_binds_the_reports() -> Result<()> {
    let directory = Directory::new()?;
    let root = directory.0.join("source");
    let dist = directory.0.join("dist");
    let manifest = release_fixture(&root, &dist)?;
    let mut options = Options {
        directory: Some(dist.clone()),
        commit: Some(COMMIT.to_owned()),
        ..Options::default()
    };
    let mut reports = Vec::new();
    for target in manifest.targets.iter().filter(|t| t.installer.is_some()) {
        let folder = directory.0.join(&target.target);
        options.target = Some(target.target.clone());
        options.report = Some(folder.clone());
        let installer = dist.join(target.installer_filename().unwrap());
        let original = fs::read(&installer)?;
        fs::write(&installer, b"wrong bytes")?;
        assert!(verify_ci(&root, &options).is_err());
        assert!(!folder.exists());
        fs::write(&installer, original)?;
        verify_ci(&root, &options)?;
        for name in target
            .asset_names()
            .into_iter()
            .chain(target.library_asset_names())
        {
            fs::remove_file(dist.join(name))?;
        }
        assert!(!folder.join(target.filename()).exists());
        assert!(!folder.join(target.installer_filename().unwrap()).exists());
        reports.push(dist.join(target.installer_evidence_filename().unwrap()));
        for file in fs::read_dir(folder)? {
            let file = file?;
            fs::rename(file.path(), dist.join(file.file_name()))?;
        }
    }
    assert_eq!(reports.len(), 2);
    options.target = None;
    options.report = None;
    verify_ci(&root, &options)?;
    assert!(verify_release(&root, &options).is_err());
    fs::write(dist.join("surprise.msi"), b"unexpected")?;
    assert!(verify_ci(&root, &options).is_err());
    fs::remove_file(dist.join("surprise.msi"))?;
    fs::write(&reports[0], b"{}")?;
    assert!(
        verify_ci(&root, &options)
            .unwrap_err()
            .to_string()
            .contains("changed Windows")
    );
    Ok(())
}
