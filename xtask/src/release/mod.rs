//! Release inventory and evidence for the actual delivered development bundles.

pub(crate) mod appimage;
pub(crate) mod backends;
pub(crate) mod bench;
mod ci;
pub(crate) mod conformance;
pub(crate) mod debian;
pub(crate) mod disk_image;
pub(crate) mod exclusions;
pub(crate) mod extensions;
pub(crate) use ci::verify_ci;
mod library;
mod linux_package;
pub(crate) mod macos_signing;
mod manifest;
pub(crate) mod msi;
pub(crate) mod rpm;
mod self_extracting;
pub(crate) mod store_installer;
pub(crate) mod universal;
pub(crate) mod unpack;

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(crate) use library::verify as verify_library;
pub(crate) use manifest::{Manifest, Target, UNIVERSAL, VERSION};
use unpack::{Directory, read_small, regular_file};

use crate::variant::Variant;
use crate::{Options, Result};

const EVIDENCE_CLASS: &str = "native-command-smoke";
/// Version 2 added the packaged provider conformance cases (#43).
const EVIDENCE_SCHEMA: u64 = 2;
/// The most a bundle's evidence file may hold. It carries a record of every
/// packaged conformance case, which grows with each format: 303 cases came
/// to 262,480 bytes on Windows x64, past the earlier 256 KiB.
const EVIDENCE_LIMIT: u64 = 1024 * 1024;
const SMOKE_STAGE: &str = "zip-staged-editing";
const SMOKE_RENAMED_ZIP: &str = "arcforge-smoke-renamed.zip";
const SMOKE_EXTRACT_DIRECTORY: &str = "arcforge-smoke-output";
const SMOKE_EDITED_ZIP: &str = "arcforge-smoke-edited.zip";
const SMOKE_CREATED_ZIP: &str = "arcforge-smoke-created.zip";
const SMOKE_CREATE_INPUT: &str = "arcforge-smoke-create.txt";
const SMOKE_CREATE_TEXT: &str = "Verified creation from the unpacked CLI.\n";
const SMOKE_CREATED_SEVENZ: &str = "arcforge-smoke-created.7z";
const SMOKE_SEVENZ_INPUT: &str = "ArcForge Привет.txt";
const SMOKE_SEVENZ_DESTINATION: &str = "arcforge-smoke-7z-output";
const SMOKE_SEVENZ_MAX_BYTES: u64 = 64 * 1024;
const SMOKE_SEVENZ_CREATE: usize = 17;
const SMOKE_SEVENZ_TEST: usize = 18;
const SMOKE_SEVENZ_EXTRACT: usize = 19;
const SMOKE_REFERENCE_SEVENZ: &str = "arcforge-smoke-reference.7z";
const SMOKE_REFERENCE_SEVENZ_DESTINATION: &str = "arcforge-smoke-reference-7z-output";
const SMOKE_REFERENCE_SEVENZ_ENTRIES: [(&str, &str, &str); 5] = [
    ("Docs/", "directory", ""),
    ("Empty/", "directory", ""),
    ("Blank.txt", "file", ""),
    ("Docs/Guide.txt", "file", "ArcForge 7z reference fixture\n"),
    ("README.txt", "file", "archive members stay separate\n"),
];
const SMOKE_REFERENCE_SEVENZ_LIST: usize = 20;
const SMOKE_REFERENCE_SEVENZ_PREVIEW: usize = 21;
const SMOKE_REFERENCE_SEVENZ_TEST: usize = 22;
const SMOKE_REFERENCE_SEVENZ_EXTRACT: usize = 23;
const SMOKE_SHA256: &str = "10bc4978287c4ed20b57480eeaa7353c4fa765b6236da396e2d77280c58f642d";
const SMOKE_EXTRACT_BYTES: u64 =
    (b"Hello from ArcForge.\n".len() + "Привет из ZIP.\n".len()) as u64;

pub fn matrix(root: &Path) -> Result<()> {
    println!("{}", Manifest::load(root)?.matrix());
    Ok(())
}

/// The runners that check the universal bundle natively.
pub fn universal_matrix(root: &Path) -> Result<()> {
    println!("{}", Manifest::load(root)?.universal_matrix());
    Ok(())
}

pub(crate) fn source_state(root: &Path) -> Result<(Option<String>, bool)> {
    let commit = match Command::new("git")
        .args(["rev-parse", "--show-toplevel", "HEAD"])
        .current_dir(root)
        .output()
    {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok((None, true)),
        Err(error) => return Err(error.into()),
    };
    if !commit.status.success() {
        return Ok((None, true));
    }
    let output = String::from_utf8(commit.stdout)?;
    let mut lines = output.lines();
    let source_root = lines.next().ok_or("git returned no source root")?;
    // A source export nested inside another checkout must not inherit its identity.
    if fs::canonicalize(source_root)? != fs::canonicalize(root)? {
        return Ok((None, true));
    }
    let commit = lines
        .next()
        .ok_or("git returned no source commit")?
        .trim()
        .to_owned();
    if !valid_commit(&commit) {
        return Err("git returned an invalid source commit".into());
    }
    let status = Command::new("git")
        .args(["status", "--porcelain=v1", "--untracked-files=normal"])
        .current_dir(root)
        .output()?;
    if !status.status.success() {
        return Err("git could not establish source cleanliness".into());
    }
    Ok((Some(commit), !status.stdout.is_empty()))
}

pub(crate) fn valid_commit(commit: &str) -> bool {
    commit.len() == 40
        && commit
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub(crate) fn build_info(
    manifest: &Manifest,
    target: &Target,
    commit: Option<&str>,
    dirty: bool,
) -> Value {
    let channel = match target.variant {
        Variant::AppStore | Variant::UnpackerFree => "mac-app-store",
        Variant::Full if target.target.ends_with("-apple-darwin") => "direct-download",
        Variant::Full | Variant::Free => "github-release",
    };
    json!({
        "schema_version": 1,
        "product": target.variant.product(),
        "variant": target.variant.name(),
        "channel": channel,
        "version": VERSION,
        "target": target.target,
        "source_commit": commit,
        "source_dirty": dirty,
        "target_manifest_sha256": manifest.sha256,
    })
}

/// A delivered bundle, unpacked and inspected.
struct Delivery {
    directory: Directory,
    /// The archive's SHA-256.
    digest: String,
    /// The build record it carries, which is the expected one.
    build: Value,
    /// The code of each architecture, for the universal bundle only.
    slices: Vec<Value>,
}

/// Inspect a target's bundle in `dist`. The universal one is also compared
/// with the bundles it was merged from, which must lie beside it.
fn inspect(
    root: &Path,
    dist: &Path,
    manifest: &Manifest,
    target: &Target,
    commit: Option<&str>,
    dirty: bool,
) -> Result<Delivery> {
    if target.is_universal() {
        let parts = universal::parts(root, dist, manifest, commit, dirty)?;
        return universal::inspect(root, dist, manifest, &parts, commit, dirty);
    }
    let build = build_info(manifest, target, commit, dirty);
    let (directory, digest) = inspect_package(root, dist, target, &build)?;
    Ok(Delivery {
        directory,
        digest,
        build,
        slices: Vec::new(),
    })
}

pub fn verify_package(root: &Path, options: &Options) -> Result<()> {
    let manifest = Manifest::load(root)?;
    let host = crate::package::host_target(root)?;
    let requested = options.target.as_deref().unwrap_or(&host);
    let manifest = if manifest.target(requested)?.is_universal() {
        manifest.for_macos_variant(options.variant())?
    } else {
        manifest
    };
    let target = &manifest.target(requested)?.for_variant(options.variant())?;
    if target.variant.sandboxed() {
        return verify_app_store_package(root, options, &manifest, target);
    }
    let dist = options
        .directory
        .clone()
        .unwrap_or_else(|| target.variant.delivery_directory(root));
    let evidence_path = dist.join(target.evidence_filename(&host));
    // A failing attempt must never leave an earlier success eligible for release.
    remove_if_present(&evidence_path)?;
    let Some(execution) = crate::package::execution(&host, &target.target) else {
        return Err(format!(
            "native delivery smoke requires {0}; host is {host}",
            target.target
        )
        .into());
    };
    let machine = target
        .is_universal()
        .then(|| universal::machine(&host))
        .transpose()?;
    let (commit, dirty) = source_state(root)?;
    let Delivery {
        directory,
        digest,
        build: expected_build,
        slices,
    } = inspect(root, &dist, &manifest, target, commit.as_deref(), dirty)?;
    if target.target.ends_with("-apple-darwin") {
        let signed = macos_signing::validate(&directory.0, &expected_build)?;
        if options.sign_macos && !signed {
            return Err("macOS release requires Developer ID signing and notarization".into());
        }
        if signed {
            macos_signing::native_verify(root, &directory.0)?;
        }
        // The extension loads only with a valid signature that carries the
        // App Sandbox entitlement, ad hoc or Developer ID.
        crate::package::quicklook::verify_signatures(&directory.0, target, signed)?;
    }
    // Fail early, before any archive command, on a missing, damaged or
    // foreign component or a backend that was not compiled in.
    backends::check_components(&directory.0, target)?;
    check_helpers(&directory.0, target)?;
    let (providers, reports) = backends::probe(root, &directory.0, target, &host)?;
    let faults = backends::inject_faults(root, &directory.0, target, &reports)?;
    let checks = smoke(&directory.0, target)?;
    let mut conformance = conformance::run(&directory.0, target.cli()?)?;
    let package = json!({
        "schema_version": 1,
        "archive": target.filename(),
        "archive_sha256": digest,
        "build": expected_build,
        "host_target": host,
    });
    if let Some(output) = &options.zip_write_evidence {
        verify_zip_writes(
            root,
            &directory.0.join(target.cli()?),
            &std::path::absolute(output)?,
            options.large_zip64,
            &package,
        )?;
    }
    if let Some(output) = &options.sevenz_write_evidence {
        verify_sevenz_write(
            &directory.0,
            target,
            &std::path::absolute(output)?,
            &package,
        )?;
    }
    if let Some(output) = &options.conformance_evidence {
        conformance::read_independently(
            root,
            &mut conformance,
            &std::path::absolute(output)?,
            &package,
            target.runs_as(&host),
        )?;
    }
    let cases = conformance.cases.len();
    let mut evidence = json!({
        "schema_version": EVIDENCE_SCHEMA,
        "evidence_class": EVIDENCE_CLASS,
        "archive": target.filename(),
        "archive_sha256": digest,
        "build": expected_build,
        "host_target": host,
        "checks": checks,
        "backends": {"providers": providers, "faults": faults},
        "conformance": conformance::section(conformance.cases),
    });
    if let Some(translation) = execution.translation() {
        evidence["translation"] = json!(translation);
    }
    if let Some(machine) = machine {
        evidence["machine"] = machine;
        evidence["slices"] = json!(slices);
    }
    // Each preview extension as a component of its own (#98).
    let extensions = extensions::records(&directory.0, target)?;
    if !extensions.is_empty() {
        evidence["preview_extensions"] = json!(extensions);
    }
    let temporary = evidence_path.with_extension("json.partial");
    remove_if_present(&temporary)?;
    fs::write(&temporary, serde_json::to_vec_pretty(&evidence)?)?;
    fs::rename(&temporary, &evidence_path)?;
    println!("Verified unpacked bundle: {}", target.filename());
    println!("Packaged conformance: {cases} cases passed");
    println!(
        "Evidence: {} ({EVIDENCE_CLASS}; no desktop interaction)",
        evidence_path.display()
    );
    Ok(())
}

/// Inspect the App Store variant's package. Its sandboxed code is not
/// started: the app would create a container in the user's Library.
fn verify_app_store_package(
    root: &Path,
    options: &Options,
    manifest: &Manifest,
    target: &Target,
) -> Result<()> {
    if !cfg!(target_os = "macos") {
        return Err("the App Store variant's signatures are checked on a macOS host".into());
    }
    let dist = options
        .directory
        .clone()
        .unwrap_or_else(|| target.variant.delivery_directory(root));
    let (commit, dirty) = source_state(root)?;
    let Delivery {
        directory, digest, ..
    } = inspect(root, &dist, manifest, target, commit.as_deref(), dirty)?;
    crate::package::quicklook::verify_signatures(&directory.0, target, false)?;
    backends::check_components(&directory.0, target)?;
    exclusions::check(root, &directory.0, target)?;
    println!(
        "Inspected {} variant: {} (SHA-256 {digest}; its sandboxed code was not started)",
        target.variant.name(),
        target.filename()
    );
    Ok(())
}

fn verify_zip_writes(
    root: &Path,
    cli: &Path,
    output: &Path,
    large_zip64: bool,
    package: &Value,
) -> Result<()> {
    let python = if cfg!(windows) { "python" } else { "python3" };
    let mut command = Command::new(python);
    command
        .current_dir(root)
        .args(["-E", "-B"])
        .arg(root.join("scripts/verify_zip_creation.py"))
        .arg("--cli")
        .arg(cli)
        .arg("--directory")
        .arg(output);
    if large_zip64 {
        command.args(["--large-offset", "--entry-count"]);
    }
    crate::run(&mut command)?;
    let report_path = output.join("evidence.json");
    let report: Value = serde_json::from_slice(&read_small(&report_path, 64 * 1024)?)?;
    let evidence = json!({
        "schema_version": 1,
        "evidence_class": "native-zip-write-conformance",
        "package": package,
        "checks": report,
    });
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output.join("bundle-evidence.json"))?;
    serde_json::to_writer_pretty(file, &evidence)?;
    Ok(())
}

fn sevenz_reference_program() -> PathBuf {
    #[cfg(windows)]
    if let Some(directory) = std::env::var_os("ProgramFiles") {
        let reader = PathBuf::from(directory).join("7-Zip").join("7z.exe");
        if reader.is_file() {
            return reader;
        }
    }
    PathBuf::from(if cfg!(target_os = "macos") {
        "7zz"
    } else {
        "7z"
    })
}

/// 7-Zip reads the 7z the unpacked CLI wrote, and on Windows a
/// self-extracting one runs, extracts what it holds, and 7-Zip lists and
/// tests it (#120).
fn verify_sevenz_write(
    directory: &Path,
    target: &Target,
    output: &Path,
    package: &Value,
) -> Result<()> {
    let source = directory.join(SMOKE_CREATED_SEVENZ);
    let archive_bytes = read_small(&source, SMOKE_SEVENZ_MAX_BYTES)?;
    let reader = sevenz_reference_program();
    let version = run_smoke_command(
        directory,
        "7z-reference-version",
        Command::new(&reader).arg("i"),
    )?;
    let arguments = ["x", "-so", "-y", SMOKE_CREATED_SEVENZ, SMOKE_SEVENZ_INPUT];
    let payload = run_smoke_command(
        directory,
        "7z-reference-extract",
        Command::new(&reader).args(arguments),
    )?;
    let checks = sevenz_write_checks(&version, &payload, &archive_bytes)?;
    let program = reader
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .ok_or("the 7-Zip reader's program name must be UTF-8")?;
    if read_small(&source, archive_bytes.len() as u64)? != archive_bytes {
        return Err("the independent 7-Zip reader changed the archive".into());
    }
    let self_extracting = self_extracting::verify(directory, target)?;
    fs::create_dir(output)?;
    fs::write(output.join(SMOKE_CREATED_SEVENZ), &archive_bytes)?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output.join("bundle-evidence.json"))?;
    serde_json::to_writer_pretty(
        file,
        &json!({
            "schema_version": 1,
            "evidence_class": "native-sevenz-write-conformance",
            "package": package,
        "reader_command": { "program": program, "arguments": arguments },
        "created_archive": SMOKE_CREATED_SEVENZ,
            "checks": checks,
            "self_extracting": self_extracting,
        }),
    )?;
    Ok(())
}

fn sevenz_write_checks(version: &[u8], payload: &[u8], archive: &[u8]) -> Result<Value> {
    let reader_output = String::from_utf8_lossy(version);
    let reader_version = reader_output
        .lines()
        .find(|line| line.starts_with("7-Zip "))
        .ok_or("the independent reader did not report a 7-Zip version")?;
    if payload != SMOKE_CREATE_TEXT.as_bytes() {
        return Err("the independent 7-Zip reader returned unexpected entry bytes".into());
    }
    Ok(json!({
        "reader_version": reader_version,
        "archive_sha256": format!("{:x}", Sha256::digest(archive)),
        "member": SMOKE_SEVENZ_INPUT,
        "bytes": payload.len(),
        "sha256": format!("{:x}", Sha256::digest(payload)),
    }))
}

pub fn verify_release(root: &Path, options: &Options) -> Result<()> {
    verify_set(root, options, false)
}

fn verify_set(root: &Path, options: &Options, public_ci: bool) -> Result<()> {
    let commit = options
        .commit
        .as_deref()
        .ok_or("verify-release requires --commit FULL_SHA")?;
    let variant = if options.sign_macos {
        Variant::Full
    } else {
        Variant::Free
    };
    let manifest = Manifest::load(root)?.for_macos_variant(variant)?;
    let dist = options
        .directory
        .clone()
        .unwrap_or_else(|| root.join("dist"));
    // The unsigned development disk images are part of a development
    // release only; Developer ID signing delivers its own image (#61).
    let disk_images = !options.sign_macos;
    let with_universal = !options.without_universal;
    let assets = verify_inventory(&manifest, &dist, disk_images, with_universal, public_ci)?;
    let mut parts = Vec::new();
    for target in &manifest.targets {
        if public_ci && target.installer.is_some() {
            ci::check_report(root, &dist, &manifest, target, commit)?;
            continue;
        }
        let delivery = inspect(root, &dist, &manifest, target, Some(commit), false)?;
        verify_delivery(&dist, target, &delivery, options)?;
        library::validate(root, &dist, target, &delivery.build)?;
        // Kept unpacked for the comparison with the universal bundle.
        if with_universal
            && manifest
                .universal
                .slices
                .iter()
                .any(|slice| slice.target == target.target)
        {
            parts.push(universal::Part {
                target,
                directory: delivery.directory,
                digest: delivery.digest,
            });
        }
    }
    if with_universal {
        let delivery = universal::inspect(root, &dist, &manifest, &parts, Some(commit), false)?;
        verify_delivery(&dist, &manifest.universal, &delivery, options)?;
    }
    let reports = match &options.conformance_reports {
        Some(directory) => {
            let expected = conformance::CoreManifest::read(root)?;
            let mut cases = 0;
            let mut recording = 0;
            for target in &manifest.targets {
                let path = directory.join(format!("{}.json", target.target));
                let report: Value = serde_json::from_slice(
                    &read_small(&path, 64 * 1024 * 1024).map_err(|error| {
                        format!("{}: no provider conformance report: {error}", target.target)
                    })?,
                )?;
                cases +=
                    conformance::validate_core_report(&report, &target.target, commit, &expected)?;
                // A dispatched run that records support evidence lets stale
                // evidence through; the release workflow never records.
                recording += usize::from(report["recording"] == true);
            }
            format!(
                "{cases} provider conformance cases ({recording} reports from a run that records support evidence)"
            )
        }
        None => "provider conformance reports not checked (no --conformance-reports)".to_owned(),
    };
    let installers = manifest
        .targets
        .iter()
        .filter(|target| target.installer.is_some())
        .count();
    println!(
        "Verified {}: {} native targets, {}, {installers} installers, {assets} exact assets, {reports}, source {commit}",
        if public_ci {
            "public CI set with native Windows reports"
        } else {
            "complete release"
        },
        manifest.targets.len(),
        if with_universal {
            "the universal macOS bundle"
        } else {
            "no universal macOS bundle (--without-universal)"
        },
    );
    Ok(())
}

/// Check one inspected bundle's signature, disk image, installer and native
/// evidence in `dist`.
fn verify_delivery(
    dist: &Path,
    target: &Target,
    delivery: &Delivery,
    options: &Options,
) -> Result<()> {
    let Delivery {
        directory,
        digest,
        build,
        slices,
    } = delivery;
    if !options.sign_macos && target.disk_image_filename().is_some() {
        disk_image::validate_release(dist, target, build, digest, &directory.0)?;
    }
    if options.sign_macos
        && target.target.ends_with("-apple-darwin")
        && !macos_signing::validate(&directory.0, build)?
    {
        return Err("macOS release requires Developer ID signing and notarization".into());
    }
    for host in target.evidence_hosts() {
        let evidence: Value = serde_json::from_slice(&read_small(
            &dist.join(target.evidence_filename(host)),
            EVIDENCE_LIMIT,
        )?)?;
        extensions::validate(&evidence, &directory.0, target)?;
        validate_evidence(&evidence, target, build, digest)?;
        if target.is_universal() {
            universal::validate_evidence(&evidence, host, slices)?;
        }
    }
    if let Some(evidence_name) = target.installer_evidence_filename() {
        let installer = msi::installer_digest(dist, target)?;
        let evidence: Value =
            serde_json::from_slice(&read_small(&dist.join(evidence_name), 16 * 1024 * 1024)?)?;
        msi::validate(
            &evidence,
            target,
            build,
            digest,
            &installer,
            &msi::bundle_inventory(&directory.0)?,
        )?;
    }
    Ok(())
}

/// Check that `dist` holds exactly the release assets; return their number.
fn verify_inventory(
    manifest: &Manifest,
    dist: &Path,
    disk_images: bool,
    with_universal: bool,
    public_ci: bool,
) -> Result<usize> {
    let mut expected = BTreeSet::new();
    for target in manifest
        .targets
        .iter()
        .chain(with_universal.then_some(&manifest.universal))
    {
        if public_ci && target.installer.is_some() {
            expected.extend(ci::report_files(target));
            expected.insert(ci::receipt(target));
        } else {
            expected.extend(target.asset_names());
        }
        expected.extend(target.library_asset_names());
        if disk_images {
            expected.extend(target.disk_image_asset_names());
        }
    }
    let mut actual = BTreeSet::new();
    for entry in fs::read_dir(dist)? {
        let entry = entry?;
        regular_file(&entry.path())?;
        actual.insert(
            entry
                .file_name()
                .into_string()
                .map_err(|_| "non-UTF-8 release asset")?,
        );
    }
    if expected != actual {
        return Err(format!(
            "release asset mismatch; missing: {:?}; unexpected: {:?}",
            expected.difference(&actual).collect::<Vec<_>>(),
            actual.difference(&expected).collect::<Vec<_>>()
        )
        .into());
    }
    Ok(expected.len())
}

fn inspect_package(
    root: &Path,
    dist: &Path,
    target: &Target,
    expected_build: &Value,
) -> Result<(Directory, String)> {
    let archive = dist.join(target.filename());
    unpack::check_archive(&archive)?;
    let digest = crate::package::hash_file(&archive)?;
    let checksum = read_small(&dist.join(format!("{}.sha256", target.filename())), 512)?;
    if checksum != format!("{digest}  {}\n", target.filename()).as_bytes() {
        return Err(format!("checksum mismatch for {}", target.filename()).into());
    }
    let directory = unpack::unpack(&archive, &target.archive, &target.stem())?;
    let delivered_build: Value = serde_json::from_slice(&read_small(
        &directory.0.join("BUILD-INFO.json"),
        64 * 1024,
    )?)?;
    if &delivered_build != expected_build {
        return Err(format!(
            "source/version/target metadata mismatch for {}: {}",
            target.filename(),
            record_differences(&delivered_build, expected_build)
        )
        .into());
    }
    verify_bundle_inventory(root, &directory.0, target)?;
    crate::variant::verify_bundle(&directory.0, target)?;
    for relative in target.cli.iter().chain([&target.gui]) {
        crate::package::verify_packaged_binary(&directory.0.join(relative), target)?;
    }
    for helper in target.helpers() {
        crate::package::verify_packaged_binary(&directory.0.join(helper.file), target)?;
    }
    for library in target.libraries() {
        crate::package::verify_library(
            &directory.0.join(library.file),
            &target.target,
            library.exports,
        )?;
    }
    for filename in ["LICENSE", "NOTICE", "THIRD_PARTY_NOTICES.md", "README.md"] {
        same_file(&root.join(filename), &directory.0.join(filename))?;
    }
    for relative in ["licenses", "docs"] {
        same_directory(&root.join(relative), &directory.0.join(relative))?;
    }
    for filename in ["DEPENDENCIES.json", "DEVELOPMENT-BUNDLE.txt"] {
        regular_file(&directory.0.join(filename))?;
    }
    for (source, destination) in
        crate::package::application_icon_files(&target.target, target.variant)
    {
        same_file(&root.join(source), &directory.0.join(destination))?;
    }
    if target.target.contains("apple") {
        macos_signing::validate(&directory.0, expected_build)?;
        let application = target.variant.application();
        let resources = directory.0.join(application.contents("Resources"));
        for filename in [
            "LICENSE",
            "NOTICE",
            "THIRD_PARTY_NOTICES.md",
            "DEPENDENCIES.json",
            "BUILD-INFO.json",
        ] {
            same_file(&directory.0.join(filename), &resources.join(filename))?;
        }
        same_directory(&directory.0.join("licenses"), &resources.join("licenses"))?;
        if let Some(cli) = &target.cli {
            same_file(
                &directory.0.join(cli),
                &directory.0.join(application.contents("MacOS/afc")),
            )?;
        }
        let plist = directory.0.join(application.contents("Info.plist"));
        regular_file(&plist)?;
        if fs::read_to_string(plist)?
            != crate::package::macos_bundle_info_plist(target.variant, target.minimum_macos()?)
        {
            return Err("macOS application Info.plist differs from the package contract".into());
        }
        if target.variant.has_quick_look_extension() {
            crate::package::quicklook::inspect(&directory.0, target)?;
        }
        if target.variant.has_spotlight_importer() {
            crate::package::spotlight::inspect(&directory.0, target)?;
        }
        if target.variant.has_share_extension() {
            crate::package::share::inspect(&directory.0, target)?;
        }
        if target.variant.has_shortcuts_extension() {
            crate::package::shortcuts::inspect(&directory.0, target)?;
        }
    }
    Ok((directory, digest))
}

/// The fields in which a bundle's build record differs from the expected
/// one, with both values.
fn record_differences(delivered: &Value, expected: &Value) -> String {
    let keys: BTreeSet<_> = [delivered, expected]
        .into_iter()
        .filter_map(Value::as_object)
        .flat_map(|record| record.keys())
        .collect();
    keys.into_iter()
        .filter(|key| delivered[key.as_str()] != expected[key.as_str()])
        .map(|key| {
            format!(
                "{key} is {} instead of {}",
                delivered[key.as_str()],
                expected[key.as_str()]
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn relative_files(root: &Path, directory: &Path) -> Result<BTreeSet<String>> {
    let mut files = BTreeSet::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            files.extend(relative_files(root, &entry.path())?);
        } else {
            regular_file(&entry.path())?;
            let relative = entry
                .path()
                .strip_prefix(root)?
                .iter()
                .map(|part| part.to_str().ok_or("non-UTF-8 packaged filename"))
                .collect::<std::result::Result<Vec<_>, _>>()?
                .join("/");
            files.insert(relative);
        }
    }
    Ok(files)
}

fn verify_bundle_inventory(root: &Path, delivered: &Path, target: &Target) -> Result<()> {
    let mut expected: BTreeSet<String> = [
        "LICENSE",
        "NOTICE",
        "THIRD_PARTY_NOTICES.md",
        "README.md",
        "BUILD-INFO.json",
        "DEPENDENCIES.json",
        "DEVELOPMENT-BUNDLE.txt",
        &target.gui,
    ]
    .into_iter()
    .chain(target.cli.as_deref())
    .chain(target.helpers().iter().map(|helper| helper.file))
    .chain(target.libraries().iter().map(|library| library.file))
    .map(str::to_owned)
    .collect();
    for relative in ["docs", "licenses"] {
        expected.extend(relative_files(root, &root.join(relative))?);
    }
    if target.target.contains("apple") {
        // Only the full variant is signed for direct distribution.
        if target.variant == Variant::Full && delivered.join(macos_signing::REPORT).try_exists()? {
            expected.extend(macos_signing::EXTRA_FILES.into_iter().map(str::to_owned));
        }
        let application = target.variant.application();
        expected.insert(application.contents("Info.plist"));
        if target.cli.is_some() {
            expected.insert(application.contents("MacOS/afc"));
        }
        expected.extend(crate::package::quicklook::bundle_files(target.variant));
        expected.extend(crate::package::spotlight::bundle_files(target.variant));
        expected.extend(crate::package::share::bundle_files(target.variant));
        expected.extend(crate::package::shortcuts::bundle_files(target.variant));
        for relative in [
            "LICENSE",
            "NOTICE",
            "THIRD_PARTY_NOTICES.md",
            "DEPENDENCIES.json",
            "BUILD-INFO.json",
        ] {
            expected.insert(application.contents(&format!("Resources/{relative}")));
        }
        for relative in relative_files(root, &root.join("licenses"))? {
            expected.insert(application.contents(&format!("Resources/{relative}")));
        }
    }
    expected.extend(
        crate::package::application_icon_files(&target.target, target.variant)
            .into_iter()
            .map(|(_, destination)| destination),
    );
    let actual = relative_files(delivered, delivered)?;
    if actual != expected {
        return Err(format!(
            "bundle layout mismatch; missing: {:?}; unexpected: {:?}; {}",
            expected.difference(&actual).collect::<Vec<_>>(),
            actual.difference(&expected).collect::<Vec<_>>(),
            target.rebuild()
        )
        .into());
    }
    Ok(())
}

fn same_file(expected: &Path, delivered: &Path) -> Result<()> {
    regular_file(expected)?;
    regular_file(delivered)?;
    if crate::package::hash_file(expected)? != crate::package::hash_file(delivered)? {
        return Err(format!(
            "delivered content differs from source: {}",
            delivered.display()
        )
        .into());
    }
    Ok(())
}

fn same_directory(expected: &Path, delivered: &Path) -> Result<()> {
    for entry in fs::read_dir(expected)? {
        let entry = entry?;
        let destination = delivered.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            same_directory(&entry.path(), &destination)?;
        } else {
            same_file(&entry.path(), &destination)?;
        }
    }
    Ok(())
}

fn smoke_commands(target: &Target) -> Vec<(&str, Vec<&'static str>)> {
    // Only a sandboxed bundle, which is not started, has no CLI.
    let Some(cli) = target.cli.as_deref() else {
        return Vec::new();
    };
    vec![
        (cli, vec!["--version"]),
        (cli, vec!["commands", "--json"]),
        (cli, vec!["doctor", "--json"]),
        (&target.gui, vec!["--version"]),
        (cli, vec!["list", "arcforge-smoke.zip", "--json"]),
        (
            cli,
            vec!["preview", "arcforge-smoke.zip", "--entry", "1", "--json"],
        ),
        (
            cli,
            vec![
                "extract",
                "arcforge-smoke.zip",
                "--output",
                SMOKE_EXTRACT_DIRECTORY,
                "--json",
            ],
        ),
        (
            cli,
            vec![
                "delete",
                "arcforge-smoke.zip",
                "--entry",
                "0",
                "--output",
                SMOKE_EDITED_ZIP,
                "--json",
            ],
        ),
        (
            cli,
            vec!["preview", SMOKE_EDITED_ZIP, "--entry", "0", "--json"],
        ),
        (
            cli,
            vec![
                "rename",
                "arcforge-smoke.zip",
                "--entry",
                "1",
                "--name",
                "renamed.txt",
                "--output",
                SMOKE_RENAMED_ZIP,
                "--json",
            ],
        ),
        (cli, vec!["list", SMOKE_RENAMED_ZIP, "--json"]),
        (
            cli,
            vec!["preview", SMOKE_RENAMED_ZIP, "--entry", "1", "--json"],
        ),
        (cli, vec!["test", "arcforge-smoke.zip", "--json"]),
        (
            cli,
            vec![
                "hash",
                "arcforge-smoke.zip",
                "--entry",
                "0",
                "--expect",
                SMOKE_SHA256,
                "--json",
            ],
        ),
        (cli, vec!["list", "arcforge-smoke.zip", "--csv"]),
        (
            cli,
            vec![
                "create",
                "--compression",
                "stored",
                "--json",
                "--",
                SMOKE_CREATED_ZIP,
                SMOKE_CREATE_INPUT,
            ],
        ),
        (
            cli,
            vec!["preview", SMOKE_CREATED_ZIP, "--entry", "0", "--json"],
        ),
        (
            cli,
            vec![
                "create",
                "--format",
                "7z",
                "--level",
                "5",
                "--json",
                "--",
                SMOKE_CREATED_SEVENZ,
                SMOKE_SEVENZ_INPUT,
            ],
        ),
        (cli, vec!["test", SMOKE_CREATED_SEVENZ, "--json"]),
        (
            cli,
            vec![
                "extract",
                SMOKE_CREATED_SEVENZ,
                "--output",
                SMOKE_SEVENZ_DESTINATION,
                "--json",
            ],
        ),
        (cli, vec!["list", SMOKE_REFERENCE_SEVENZ, "--json"]),
        (
            cli,
            vec!["preview", SMOKE_REFERENCE_SEVENZ, "--entry", "4", "--json"],
        ),
        (cli, vec!["test", SMOKE_REFERENCE_SEVENZ, "--json"]),
        (
            cli,
            vec![
                "extract",
                SMOKE_REFERENCE_SEVENZ,
                "--output",
                SMOKE_REFERENCE_SEVENZ_DESTINATION,
                "--json",
            ],
        ),
    ]
}

fn smoke_uses_empty_path(arguments: &[&str]) -> bool {
    arguments.contains(&SMOKE_CREATED_SEVENZ) || arguments.contains(&SMOKE_REFERENCE_SEVENZ)
}

/// Run each bundled helper without a request: it must load its libraries
/// and refuse the request with its usage (exit 2), not fail to start.
fn check_helpers(directory: &Path, target: &Target) -> Result<()> {
    for helper in target.helpers() {
        let file = helper.file;
        // A self-extracting program reports the installed stem. Both CPU
        // builds come from the same Cargo package.
        let helper = file.strip_suffix(".exe").unwrap_or(file);
        let rebuild = target.rebuild();
        let output = Command::new(directory.join(file))
            .current_dir(directory)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("the bundled {helper} did not start: {error}; {rebuild}"))?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        if output.status.code() != Some(2) || !stderr.starts_with(&format!("{helper}: ")) {
            return Err(format!(
                "the bundled {helper} did not start: {}; {stderr}; {rebuild}",
                output.status
            )
            .into());
        }
    }
    Ok(())
}

fn decode_smoke_fixture(hex: &str) -> Result<Vec<u8>> {
    let hex: String = hex.split_whitespace().collect();
    (0..hex.len())
        .step_by(2)
        .map(|index| {
            Ok(u8::from_str_radix(
                hex.get(index..index + 2).ok_or("incomplete hex byte")?,
                16,
            )?)
        })
        .collect()
}

fn smoke(directory: &Path, target: &Target) -> Result<Vec<Value>> {
    // Materialize the independently authored fixtures after inventory validation.
    let fixture = decode_smoke_fixture(include_str!("../../../tests/fixtures/python-zipfile.hex"))?;
    let reference_sevenz =
        decode_smoke_fixture(include_str!("../../../tests/fixtures/7zip-26.06-solid.hex"))?;
    fs::write(directory.join("arcforge-smoke.zip"), &fixture)?;
    fs::write(directory.join(SMOKE_REFERENCE_SEVENZ), &reference_sevenz)?;
    fs::write(directory.join(SMOKE_CREATE_INPUT), SMOKE_CREATE_TEXT)?;
    fs::write(directory.join(SMOKE_SEVENZ_INPUT), SMOKE_CREATE_TEXT)?;
    let mut checks = Vec::new();
    let mut created_sevenz = None;
    for (index, (program, arguments)) in smoke_commands(target).iter().enumerate() {
        let empty_path = smoke_uses_empty_path(arguments);
        let mut command = Command::new(directory.join(program));
        if empty_path {
            command.env("PATH", "");
        }
        let stdout = run_smoke_command(
            directory,
            &format!("smoke-{index}"),
            command.args(arguments),
        )?;
        validate_smoke_output(index, &stdout)?;
        match index {
            6 => validate_extracted_fixture(directory, &fixture)?,
            8 | 11 | 14 => validate_smoke_source(directory, &fixture)?,
            16 => {
                validate_smoke_source(directory, &fixture)?;
                if read_small(
                    &directory.join(SMOKE_CREATE_INPUT),
                    SMOKE_CREATE_TEXT.len() as u64,
                )? != SMOKE_CREATE_TEXT.as_bytes()
                {
                    return Err("unpacked CLI changed the new archive's disk input".into());
                }
            }
            SMOKE_SEVENZ_CREATE => {
                let bytes = read_small(
                    &directory.join(SMOKE_CREATED_SEVENZ),
                    SMOKE_SEVENZ_MAX_BYTES,
                )?;
                if !bytes.starts_with(b"7z\xbc\xaf\x27\x1c") {
                    return Err("unpacked CLI did not write a 7z archive signature".into());
                }
                created_sevenz = Some(bytes);
            }
            SMOKE_SEVENZ_EXTRACT => validate_sevenz_extraction(
                directory,
                created_sevenz
                    .as_deref()
                    .ok_or("missing created 7z fixture")?,
            )?,
            SMOKE_REFERENCE_SEVENZ_EXTRACT => {
                validate_reference_sevenz_extraction(directory, &reference_sevenz)?;
            }
            _ => {}
        }
        checks.push(json!({
            "program": program,
            "arguments": arguments,
            "exit_code": 0,
            "empty_path": empty_path,
            "stdout_sha256": format!("{:x}", Sha256::digest(&stdout)),
        }));
    }
    Ok(checks)
}

fn run_smoke_command(directory: &Path, name: &str, command: &mut Command) -> Result<Vec<u8>> {
    let description = format!("{:?} {:?}", command.get_program(), command.get_args());
    let (status, stdout, stderr) = run_bounded(directory, name, command)?;
    if !status.success() || !stderr.is_empty() {
        return Err(format!(
            "unpacked smoke failed: {description}: {status}; {}",
            String::from_utf8_lossy(&stderr)
        )
        .into());
    }
    Ok(stdout)
}

/// Run `command` in `directory` with its output in `{name}.stdout` and
/// `{name}.stderr`, at most 30 seconds and 1 MiB of each; return its
/// status and output.
pub(crate) fn run_bounded(
    directory: &Path,
    name: &str,
    command: &mut Command,
) -> Result<(ExitStatus, Vec<u8>, Vec<u8>)> {
    run_bounded_with(directory, name, command, Stdio::null())
}

/// [`run_bounded`] with something to read.
pub(crate) fn run_bounded_with(
    directory: &Path,
    name: &str,
    command: &mut Command,
    input: Stdio,
) -> Result<(ExitStatus, Vec<u8>, Vec<u8>)> {
    let stdout_path = directory.join(format!("{name}.stdout"));
    let stderr_path = directory.join(format!("{name}.stderr"));
    let description = format!("{:?} {:?}", command.get_program(), command.get_args());
    let mut child = command
        .current_dir(directory)
        .stdin(input)
        .stdout(File::create(&stdout_path)?)
        .stderr(File::create(&stderr_path)?)
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline
            || fs::metadata(&stdout_path)?.len() > 1024 * 1024
            || fs::metadata(&stderr_path)?.len() > 1024 * 1024
        {
            child.kill()?;
            child.wait()?;
            return Err(format!("smoke command exceeded time/output limit: {description}").into());
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let stdout = read_small(&stdout_path, 1024 * 1024)?;
    let stderr = read_small(&stderr_path, 1024 * 1024)?;
    Ok((status, stdout, stderr))
}

fn validate_sevenz_extraction(directory: &Path, created: &[u8]) -> Result<()> {
    let destination = directory.join(SMOKE_SEVENZ_DESTINATION);
    if !fs::symlink_metadata(&destination)?.file_type().is_dir()
        || relative_files(&destination, &destination)?
            != BTreeSet::from([SMOKE_SEVENZ_INPUT.into()])
        || read_small(
            &destination.join(SMOKE_SEVENZ_INPUT),
            SMOKE_CREATE_TEXT.len() as u64,
        )? != SMOKE_CREATE_TEXT.as_bytes()
    {
        return Err("unpacked CLI extracted unexpected 7z contents".into());
    }
    if read_small(&directory.join(SMOKE_CREATED_SEVENZ), created.len() as u64)? != created
        || read_small(
            &directory.join(SMOKE_SEVENZ_INPUT),
            SMOKE_CREATE_TEXT.len() as u64,
        )? != SMOKE_CREATE_TEXT.as_bytes()
    {
        return Err("unpacked CLI changed the 7z archive or its disk input".into());
    }
    Ok(())
}

fn validate_reference_sevenz_extraction(directory: &Path, original: &[u8]) -> Result<()> {
    let destination = directory.join(SMOKE_REFERENCE_SEVENZ_DESTINATION);
    if !fs::symlink_metadata(&destination)?.is_dir() {
        return Err("unpacked CLI did not create the reference 7z destination".into());
    }
    for (name, kind, contents) in SMOKE_REFERENCE_SEVENZ_ENTRIES {
        let path = destination.join(name.trim_end_matches('/'));
        if kind == "directory" {
            if !fs::symlink_metadata(path)?.is_dir() {
                return Err(
                    format!("unpacked CLI did not extract reference 7z directory {name}").into(),
                );
            }
        } else if read_small(&path, contents.len() as u64)? != contents.as_bytes() {
            return Err(
                format!("unpacked CLI extracted unexpected reference 7z bytes for {name}").into(),
            );
        }
    }
    for (path, expected_count) in [("", 4), ("Docs", 1), ("Empty", 0)] {
        let entries = fs::read_dir(destination.join(path))?
            .take(expected_count + 1)
            .collect::<std::io::Result<Vec<_>>>()?;
        if entries.len() != expected_count {
            return Err("unpacked CLI extracted unexpected paths from the reference 7z".into());
        }
    }
    if read_small(
        &directory.join(SMOKE_REFERENCE_SEVENZ),
        original.len() as u64,
    )? != original
    {
        return Err("unpacked CLI changed the independent 7z fixture".into());
    }
    Ok(())
}

fn validate_reference_sevenz_output(index: usize, value: &Value) -> Result<()> {
    let matches_entries = |entries: &Value| {
        entries.as_array().is_some_and(|entries| {
            entries.len() == SMOKE_REFERENCE_SEVENZ_ENTRIES.len()
                && entries
                    .iter()
                    .zip(SMOKE_REFERENCE_SEVENZ_ENTRIES)
                    .enumerate()
                    .all(|(id, (entry, (name, kind, contents)))| match index {
                        SMOKE_REFERENCE_SEVENZ_LIST => {
                            entry["id"] == id
                                && entry["name"]["display"] == name
                                && entry["kind"] == kind
                                && entry["size"] == contents.len()
                        }
                        _ => {
                            entry["entry_id"] == id
                                && entry["name"] == name
                                && entry["bytes"] == contents.len()
                                && entry["result"] == "verified"
                        }
                    })
        })
    };
    let data = &value["data"];
    let report = &data["report"];
    let preview = &data["preview"];
    let bytes: usize = SMOKE_REFERENCE_SEVENZ_ENTRIES
        .iter()
        .map(|(_, _, contents)| contents.len())
        .sum();
    let valid = match index {
        SMOKE_REFERENCE_SEVENZ_LIST => value["kind"] == "list" && matches_entries(&data["entries"]),
        SMOKE_REFERENCE_SEVENZ_PREVIEW => {
            value["kind"] == "preview"
                && preview["entry_id"] == 4
                && preview["crc32_verified"] == true
                && preview["data_hex"]
                    == "61726368697665206d656d6265727320737461792073657061726174650a"
        }
        SMOKE_REFERENCE_SEVENZ_TEST => {
            value["kind"] == "test"
                && report["whole_archive"] == true
                && report["outcome"] == "verified"
                && report["verified"] == SMOKE_REFERENCE_SEVENZ_ENTRIES.len()
                && report["bytes_verified"] == bytes
                && matches_entries(&report["entries"])
        }
        SMOKE_REFERENCE_SEVENZ_EXTRACT => {
            value["kind"] == "extract"
                && report["status"] == "completed"
                && report["destination_created"] == true
                && report["completed_entries"] == json!([0, 1, 2, 3, 4])
                && report["directories_created"] == 2
                && report["files_written"] == 3
                && report["bytes_written"] == bytes
                && report["crc32_verified"] == true
                && report["incomplete"].is_null()
                && report["error"].is_null()
        }
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(format!(
            "unpacked CLI reported unexpected reference 7z results for smoke command {index}"
        )
        .into())
    }
}

fn validate_extracted_fixture(directory: &Path, original: &[u8]) -> Result<()> {
    let destination = directory.join(SMOKE_EXTRACT_DIRECTORY);
    if !fs::symlink_metadata(&destination)?.file_type().is_dir()
        || relative_files(&destination, &destination)?
            != BTreeSet::from(["hello.txt".into(), "folder/Привет.txt".into()])
    {
        return Err("unpacked CLI produced an unexpected extraction inventory".into());
    }
    for (name, expected) in [
        ("hello.txt", b"Hello from ArcForge.\n".as_slice()),
        ("folder/Привет.txt", "Привет из ZIP.\n".as_bytes()),
    ] {
        if read_small(&destination.join(name), expected.len() as u64)? != expected {
            return Err(format!("unpacked CLI extracted incorrect bytes for {name}").into());
        }
    }
    validate_smoke_source(directory, original)
}

fn validate_smoke_source(directory: &Path, original: &[u8]) -> Result<()> {
    if read_small(&directory.join("arcforge-smoke.zip"), original.len() as u64)? == original {
        Ok(())
    } else {
        Err("unpacked CLI changed the source ZIP fixture".into())
    }
}

/// The commands an unpacked `afc` lists on this system, by their words
/// after `afc`. ArcForge's own entry points are not among them.
fn smoke_implemented_commands() -> Vec<&'static str> {
    let mut commands = vec![
        "create",
        "extract",
        "convert",
        "update",
        "list",
        "info",
        "preview",
        "test",
        "hash",
        "delete",
        "rename",
        "move",
        "copy",
        "mkdir",
        "comment",
        "password",
        "names preview",
        "names export-profile",
        "names convert",
        "cleanup",
        "export listing",
        "export entry",
        "export message",
        "inventory",
        "volumes check",
        "volumes rebuild",
        "repair",
        "split",
        "join",
        "preset list",
        "preset show",
        "preset import",
        "preset export",
        "preset rename",
        "preset duplicate",
        "preset remove",
        "preset default",
        "formats",
        "commands",
        "doctor",
        "version",
        "completion",
        "help",
    ];
    if cfg!(any(target_os = "linux", target_os = "macos")) {
        commands.extend([
            "mc menu install",
            "mc menu uninstall",
            "mc view install",
            "mc view uninstall",
            "mc view prepare",
            "mc view open",
            "mc view prune",
        ]);
    }
    if cfg!(target_os = "linux") {
        commands.push("mount");
    }
    if cfg!(target_os = "macos") {
        commands.push("quicklook status");
    }
    commands
}

fn validate_smoke_output(index: usize, stdout: &[u8]) -> Result<()> {
    if index == 14 {
        return validate_smoke_csv(stdout);
    }
    if matches!(index, 0 | 3) {
        if stdout != format!("ArcForge {VERSION} ({SMOKE_STAGE})\n").as_bytes() {
            return Err("unpacked executable reported an unexpected version".into());
        }
    } else {
        let value: Value = serde_json::from_slice(stdout)?;
        // The command-line contract's version (docs/automation.md).
        if value["schema_version"] != 2 {
            return Err("unpacked CLI wrote a JSON document without schema_version 2".into());
        }
        if matches!(
            index,
            SMOKE_REFERENCE_SEVENZ_LIST..=SMOKE_REFERENCE_SEVENZ_EXTRACT
        ) {
            return validate_reference_sevenz_output(index, &value);
        }
        if index == 1 {
            let commands = value["data"]["commands"]
                .as_array()
                .ok_or("commands response has no array")?;
            if value["kind"] != "commands" || value["data"]["program"] != "afc" {
                return Err("unpacked CLI returned the wrong command discovery header".into());
            }
            let mut missing: BTreeSet<_> = smoke_implemented_commands().into_iter().collect();
            for command in commands {
                let name = command["path"].as_str().ok_or("command has no path")?;
                if !missing.remove(name) {
                    return Err(format!(
                        "unpacked CLI listed an unexpected or duplicate command {name:?}"
                    )
                    .into());
                }
            }
            if !missing.is_empty() {
                return Err(format!("unpacked CLI omitted commands {missing:?}").into());
            }
        } else if index == 2
            && (value["kind"] != "doctor"
                || value["data"]["application"]["name"] != "ArcForge"
                || value["data"]["application"]["version"] != VERSION
                || value["data"]["application"]["stage"] != SMOKE_STAGE
                || value["data"]["ready_for_archive_operations"] != true
                || value["data"]["archive_provider_count"] != 26
                || value["data"]["supported_archive_formats"]
                    != json!([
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
                        "ole-cfb", "msi", "pe", "object-files", "ihex", "uefi", "quake-pak", "pdf", "eml", "mht", "mbox", "tnef", "tbb", "binhex", "macbinary", "applesingle", "appledouble", "stuffit", "mbr", "gpt", "apm", "raw-disk", "fat", "exfat", "ntfs", "ext2", "ext3", "ext4", "xfs", "btrfs", "btrfs-subvolumes", "hfs", "hfsplus", "hfsx", "apfs", "apfs-snapshots", "lvm", "dmg", "cramfs", "squashfs", "iso9660", "udf", "el-torito", "disc-sessions", "cue", "nrg", "mds", "isz", "cd-sectors", "vdi", "vhd", "vhdx", "vmdk", "qcow", "qcow2", "lha", "arj", "chm", "installshield-cab", "installshield-z", "installshield-setup", "install4j", "wise", "createinstall", "vpk", "bsp", "freespace-vp", "homeworld-big", "relic-sga", "zanzarah", "egosoft-cat", "egosoft-pck", "godot-pck", "renpy", "rpg-maker", "mpq", "unity", "asar", "pst", "pst-ansi", "ost", "ost-2013", "arc", "ace"
                    ])
                || value["data"]["providers"][0]["operations"]
                    != json!([
                        "list",
                        "info",
                        "preview",
                        "reinterpret_names",
                        "convert_filenames",
                        "create",
                        "extract",
                        "delete",
                        "rename",
                        "copy_entries",
                        "new_folder",
                        "edit_comment",
                        "change_password",
                        "test",
                        "add_files",
                        "hash"
                    ])
                // The ZIP provider reads the methods of #77 and decrypts
                // WinZip AES and ZipCrypto.
                || value["data"]["providers"][0]["extraction_compression"]
                    != json!([
                        "stored",
                        "deflate",
                        "deflate64",
                        "bzip2",
                        "lzma",
                        "zstd",
                        "xz",
                        "ppmd"
                    ])
                || value["data"]["providers"][0]["write"] != true
                || value["data"]["providers"][0]["encrypted_content"] != true
                // The single-file stream provider reads and writes one file
                // and takes no edits.
                || value["data"]["providers"][1]["name"] != "stream-rs"
                || value["data"]["providers"][1]["operations"]
                    != json!(["list", "info", "preview", "create", "extract", "test", "hash"])
                || value["data"]["providers"][1]["write"] != true
                // The RAR provider reads every RAR generation, creates RAR 4
                // and RAR 5, saves deletions, renames and the comment, and
                // opens and creates encrypted archives with a password (#49).
                || value["data"]["providers"][2]["name"] != "rars"
                || value["data"]["providers"][2]["operations"]
                    != json!([
                        "list",
                        "info",
                        "preview",
                        "reinterpret_names",
                        "create",
                        "extract",
                        "delete",
                        "rename",
                        "edit_comment",
                        "test",
                        "hash"
                    ])
                || value["data"]["providers"][2]["write"] != true
                || value["data"]["providers"][2]["encrypted_content"] != true
                || value["data"]["providers"][3]["name"] != "sevenz-rust2"
                || value["data"]["providers"][3]["operations"]
                    != json!([
                        "list", "info", "preview", "create", "extract", "delete", "rename",
                        "new_folder", "change_password", "test", "add_files", "hash"
                    ])
                || value["data"]["providers"][3]["extraction_compression"]
                    != json!([
                        "stored", "lzma", "lzma2", "bzip2", "deflate", "deflate64", "ppmd", "zstd",
                        "brotli"
                    ])
                || value["data"]["providers"][3]["write"] != true
                || value["data"]["providers"][3]["encrypted_content"] != true
                // The TAR provider reads USTAR, PAX and GNU TAR, raw or inside
                // a compressed stream, creates them and saves deletions and
                // renames by copying the members it keeps (#79).
                || value["data"]["providers"][4]["name"] != "tar-rs"
                || value["data"]["providers"][4]["operations"]
                    != json!([
                        "list",
                        "info",
                        "preview",
                        "reinterpret_names",
                        "create",
                        "extract",
                        "delete",
                        "rename",
                        "test",
                        "hash"
                    ])
                || value["data"]["providers"][4]["write"] != true
                || value["data"]["providers"][4]["encrypted_content"] != false
                // AR, CPIO and XAR archives, and the packages made of them,
                // are read only (#85).
                || ["container-rs", "package-rs"].iter().enumerate().any(|(index, name)| {
                    let provider = &value["data"]["providers"][5 + index];
                    provider["name"] != *name
                        || provider["operations"]
                            != json!([
                                "list",
                                "info",
                                "preview",
                                "reinterpret_names",
                                "extract",
                                "test",
                                "hash"
                            ])
                        || provider["write"] != false
                        // Inno Setup installers with a password (#1090).
                        || provider["encrypted_content"] != (*name == "package-rs")
                })
                || value["data"]["providers"][7]["name"] != "cab-rs"
                || value["data"]["providers"][7]["operations"]
                    != json!(["list", "info", "preview", "reinterpret_names", "create", "extract", "test", "hash"])
                || value["data"]["providers"][7]["write"] != true
                || value["data"]["providers"][7]["variants"][0]["write_compression"] != json!(["stored"])
                || value["data"]["providers"][7]["encrypted_content"] != false
                // LZMS and solid data of Windows images are read and not
                // written (#87).
                || value["data"]["providers"][8]["name"] != "wim-rs"
                || value["data"]["providers"][8]["operations"]
                    != json!([
                        "list", "info", "preview", "create", "extract", "delete", "rename",
                        "new_folder", "test", "add_files", "hash"
                    ])
                || value["data"]["providers"][8]["extraction_compression"]
                    != json!(["stored", "xpress", "lzx", "lzms"])
                || value["data"]["providers"][8]["write"] != true
                || value["data"]["providers"][8]["variants"][0]["write_compression"]
                    != json!(["stored", "xpress", "lzx"])
                || value["data"]["providers"][8]["encrypted_content"] != false
                || value["data"]["providers"][9]["name"] != "compound-rs"
                || value["data"]["providers"][9]["operations"]
                    != json!(["list", "info", "preview", "extract", "test", "hash"])
                || value["data"]["providers"][9]["write"] != false
                || value["data"]["providers"][9]["encrypted_content"] != false
                || value["data"]["providers"][10]["name"] != "object-views-rs"
                || value["data"]["providers"][10]["operations"]
                    != json!(["list", "info", "preview", "extract", "test", "hash"])
                || value["data"]["providers"][10]["write"] != false
                // PDF documents with a password (#1072).
                || value["data"]["providers"][10]["encrypted_content"] != true
                // Saved mail and mailboxes are read only (#109).
                || value["data"]["providers"][11]["name"] != "mail-rs"
                || value["data"]["providers"][11]["operations"]
                    != json!(["list", "info", "preview", "extract", "test", "hash"])
                || value["data"]["providers"][11]["write"] != false
                || value["data"]["providers"][11]["encrypted_content"] != false
                || value["data"]["providers"][12]["name"] != "mac-files-rs"
                || value["data"]["providers"][12]["operations"]
                    != json!(["list", "info", "preview", "extract", "test", "hash"])
                || value["data"]["providers"][12]["write"] != false
                || value["data"]["providers"][12]["encrypted_content"] != false
                || value["data"]["providers"][13]["name"] != "stuffit-rs"
                || value["data"]["providers"][13]["operations"]
                    != json!(["list", "info", "preview", "extract", "test", "hash"])
                || value["data"]["providers"][13]["write"] != false
                || value["data"]["providers"][13]["encrypted_content"] != false
                || value["data"]["providers"][14]["name"] != "disk-images-rs"
                || value["data"]["providers"][14]["operations"]
                    != json!(["list", "info", "preview", "reinterpret_names", "extract", "test", "hash"])
                || value["data"]["providers"][14]["write"] != false
                || value["data"]["providers"][14]["encrypted_content"] != false
                || value["data"]["providers"][15]["name"] != "lha-rs"
                || value["data"]["providers"][15]["operations"]
                    != json!(["list", "info", "preview", "extract", "test", "hash"])
                || value["data"]["providers"][15]["write"] != false
                || value["data"]["providers"][15]["encrypted_content"] != false
                || value["data"]["providers"][16]["name"] != "arj-rs"
                || value["data"]["providers"][16]["operations"]
                    != json!(["list", "info", "preview", "reinterpret_names", "extract", "test", "hash"])
                || value["data"]["providers"][16]["write"] != false
                || value["data"]["providers"][16]["encrypted_content"] != true
                || value["data"]["providers"][17]["name"] != "chm-rs"
                || value["data"]["providers"][17]["operations"]
                    != json!(["list", "info", "preview", "extract", "test", "hash"])
                || value["data"]["providers"][17]["write"] != false
                || value["data"]["providers"][17]["encrypted_content"] != false
                || value["data"]["providers"][18]["name"] != "installshield-rs"
                || value["data"]["providers"][18]["operations"]
                    != json!(["list", "info", "preview", "reinterpret_names", "extract", "test", "hash"])
                || value["data"]["providers"][18]["write"] != false
                || value["data"]["providers"][18]["encrypted_content"] != false
                || value["data"]["providers"][19]["name"] != "installers-rs"
                || value["data"]["providers"][19]["operations"]
                    != json!(["list", "info", "preview", "reinterpret_names", "extract", "test", "hash"])
                || value["data"]["providers"][19]["write"] != false
                || value["data"]["providers"][19]["encrypted_content"] != false
                || value["data"]["providers"][20]["name"] != "game-archives-rs"
                || value["data"]["providers"][20]["operations"]
                    != json!(["list", "info", "preview", "reinterpret_names", "extract", "test", "hash"])
                || value["data"]["providers"][20]["write"] != false
                || value["data"]["providers"][20]["encrypted_content"] != false
                || value["data"]["providers"][21]["name"] != "engines-rs"
                || value["data"]["providers"][21]["operations"]
                    != json!(["list", "info", "preview", "reinterpret_names", "extract", "test", "hash"])
                || value["data"]["providers"][21]["write"] != false
                || value["data"]["providers"][21]["encrypted_content"] != false
                || value["data"]["providers"][22]["name"] != "asar-rs"
                || value["data"]["providers"][22]["operations"]
                    != json!([
                        "list", "info", "preview", "extract", "delete", "rename", "new_folder",
                        "test", "add_files", "hash"
                    ])
                || value["data"]["providers"][22]["write"] != true
                || value["data"]["providers"][22]["encrypted_content"] != false
                || value["data"]["providers"][23]["name"] != "outlook-rs"
                || value["data"]["providers"][23]["operations"]
                    != json!(["list", "info", "preview", "reinterpret_names", "extract", "test", "hash"])
                || value["data"]["providers"][23]["write"] != false
                || value["data"]["providers"][23]["encrypted_content"] != false
                || value["data"]["providers"][24]["name"] != "arc-rs"
                || value["data"]["providers"][24]["operations"]
                    != json!(["list", "info", "preview", "reinterpret_names", "extract", "test", "hash"])
                || value["data"]["providers"][24]["write"] != false
                || value["data"]["providers"][24]["encrypted_content"] != true
                || value["data"]["providers"][25]["name"] != "ace-rs"
                || value["data"]["providers"][25]["operations"]
                    != json!(["list", "info", "preview", "reinterpret_names", "extract", "test", "hash"])
                || value["data"]["providers"][25]["write"] != false
                || value["data"]["providers"][25]["encrypted_content"] != true)
        {
            return Err("unpacked CLI violated the archive capability contract".into());
        } else if matches!(index, 4 | 10) {
            let entries = &value["data"]["entries"];
            let revision = value["data"]["metadata_revision"].as_str().unwrap_or("");
            let second_name = if index == 4 {
                "folder/Привет.txt"
            } else {
                "folder/renamed.txt"
            };
            if value["kind"] != "list"
                || entries.as_array().map(Vec::len) != Some(2)
                || entries[0]["id"] != 0
                || entries[1]["id"] != 1
                || entries[0]["name"]["display"] != "hello.txt"
                || entries[1]["name"]["display"] != second_name
                || entries[0]["raw_name_hex"] != "68656c6c6f2e747874"
                || entries[1]["compression_method"] != 8
                || revision.len() != 64
                || !revision.bytes().all(|byte| byte.is_ascii_hexdigit())
            {
                return Err("unpacked CLI could not list the independent ZIP fixture".into());
            }
        } else if matches!(index, 5 | 8 | 11)
            && (value["kind"] != "preview"
                || value["data"]["preview"]["entry_id"] != u8::from(index != 8)
                || value["data"]["preview"]["text"] != "Привет из ZIP.\n"
                || value["data"]["preview"]["crc32_verified"] != true)
        {
            return Err("unpacked CLI could not verify the independent Deflate fixture".into());
        } else if index == 6 {
            let report = &value["data"]["report"];
            if value["kind"] != "extract"
                || report["status"] != "completed"
                || report["destination_created"] != true
                || report["entries_planned"] != 2
                || report["completed_entries"] != json!([0, 1])
                || report["files_written"] != 2
                || report["directories_created"] != 1
                || report["bytes_written"] != SMOKE_EXTRACT_BYTES
                || !report["incomplete"].is_null()
                || !report["error"].is_null()
            {
                return Err(
                    "unpacked CLI did not complete extraction of the independent ZIP fixture"
                        .into(),
                );
            }
        } else if matches!(index, 7 | 9) {
            let report = &value["data"];
            let removed = u8::from(index == 7);
            let kind = if index == 7 { "delete" } else { "rename" };
            if value["kind"] != kind
                || report["entries_removed"] != removed
                || report["entries_renamed"] != 1 - removed
                || report["entries_retained"] != 2 - removed
                || report["retained_crc32_verified"] != true
                || report["bytes_written"]
                    .as_u64()
                    .is_none_or(|count| count < 22)
            {
                return Err("unpacked CLI did not save the edited ZIP fixture".into());
            }
        } else if index == 12 {
            let report = &value["data"]["report"];
            let entries = &report["entries"];
            if value["kind"] != "test"
                || report["whole_archive"] != true
                || report["outcome"] != "verified"
                || report["verified"] != 2
                || report["bytes_verified"] != SMOKE_EXTRACT_BYTES
                || entries.as_array().map(Vec::len) != Some(2)
                || entries[0]["entry_id"] != 0
                || entries[1]["entry_id"] != 1
                || entries[0]["result"] != "verified"
                || entries[1]["result"] != "verified"
            {
                return Err("unpacked CLI did not verify both fixture entries".into());
            }
        } else if index == 13 {
            let data = &value["data"];
            let entries = &data["report"]["entries"];
            if value["kind"] != "hash"
                || data["algorithm"] != "sha256"
                || data["byte_domain"] != "uncompressed_entry"
                || data["matches_expected"] != true
                || entries.as_array().map(Vec::len) != Some(1)
                || entries[0]["entry_id"] != 0
                || entries[0]["sha256"] != SMOKE_SHA256
                || entries[0]["result"] != "verified"
            {
                return Err("unpacked CLI did not hash and verify the Stored entry".into());
            }
        } else if matches!(index, 15 | SMOKE_SEVENZ_CREATE) {
            let report = &value["data"]["report"];
            let (format, minimum_size) = if index == SMOKE_SEVENZ_CREATE {
                ("7z", 32)
            } else {
                ("zip", 22)
            };
            if value["kind"] != "create"
                || report["format"] != format
                || report["files"] != 1
                || report["folders"] != 0
                || report["skipped"] != 0
                || report["bytes_written"]
                    .as_u64()
                    .is_none_or(|bytes| bytes < minimum_size)
            {
                return Err(format!(
                    "unpacked CLI did not create a {format} archive from the disk fixture"
                )
                .into());
            }
        } else if index == 16
            && (value["kind"] != "preview"
                || value["data"]["preview"]["entry_id"] != 0
                || value["data"]["preview"]["text"] != SMOKE_CREATE_TEXT
                || value["data"]["preview"]["crc32_verified"] != true)
        {
            return Err("unpacked CLI could not verify its created ZIP payload".into());
        } else if index == SMOKE_SEVENZ_TEST {
            let report = &value["data"]["report"];
            let entries = &report["entries"];
            if value["kind"] != "test"
                || report["whole_archive"] != true
                || report["outcome"] != "verified"
                || report["verified"] != 1
                || report["bytes_verified"] != SMOKE_CREATE_TEXT.len()
                || entries.as_array().map(Vec::len) != Some(1)
                || entries[0]["entry_id"] != 0
                || entries[0]["name"] != SMOKE_SEVENZ_INPUT
                || entries[0]["result"] != "verified"
            {
                return Err("unpacked CLI did not verify its created 7z entry".into());
            }
        } else if index == SMOKE_SEVENZ_EXTRACT {
            let report = &value["data"]["report"];
            if value["kind"] != "extract"
                || report["status"] != "completed"
                || report["destination_created"] != true
                || report["completed_entries"] != json!([0])
                || report["files_written"] != 1
                || report["bytes_written"] != SMOKE_CREATE_TEXT.len()
                || report["crc32_verified"] != true
                || !report["incomplete"].is_null()
                || !report["error"].is_null()
            {
                return Err(
                    "unpacked CLI did not complete verified extraction of its created 7z entry"
                        .into(),
                );
            }
        }
    }
    Ok(())
}

fn validate_smoke_csv(stdout: &[u8]) -> Result<()> {
    const HEADER: &str =
        "entry_id,metadata_revision,kind,size,compressed_size,name_state,path,raw_name_hex";
    let csv = std::str::from_utf8(stdout)?;
    let rows: Vec<_> = csv.split_terminator("\r\n").collect();
    let [header, first, second] = rows.as_slice() else {
        return Err("unpacked CLI CSV has an unexpected row count".into());
    };
    let revision = first
        .strip_prefix("0,")
        .and_then(|row| row.split_once(','))
        .map_or("", |(revision, _)| revision);
    let second_raw = "folder/Привет.txt"
        .as_bytes()
        .iter()
        .fold(String::new(), |mut hex, byte| {
            use std::fmt::Write as _;
            let _ = write!(hex, "{byte:02x}");
            hex
        });
    if *header != HEADER
        || revision.len() != 64
        || !revision.bytes().all(|byte| byte.is_ascii_hexdigit())
        || **first != format!("0,{revision},file,21,21,resolved,\"hello.txt\",68656c6c6f2e747874")
        || **second
            != format!("1,{revision},file,23,25,resolved,\"folder/Привет.txt\",{second_raw}")
    {
        return Err("unpacked CLI CSV differs from the independent fixture listing".into());
    }
    Ok(())
}

/// The executables ran on the target itself, or as x86_64 macOS under
/// Rosetta 2 on Apple silicon, recorded as such. The universal bundle must
/// run natively.
fn ran_as_target(evidence: &Value, target: &Target) -> bool {
    if target.is_universal() {
        return universal::ran_natively(evidence, target);
    }
    match evidence.get("translation") {
        None => evidence["host_target"] == target.target,
        Some(translation) => {
            translation == crate::package::ROSETTA
                && target.target == "x86_64-apple-darwin"
                && evidence["host_target"] == "aarch64-apple-darwin"
        }
    }
}

fn validate_evidence(evidence: &Value, target: &Target, build: &Value, digest: &str) -> Result<()> {
    if evidence["schema_version"] != EVIDENCE_SCHEMA
        || evidence["evidence_class"] != EVIDENCE_CLASS
        || evidence["archive"] != target.filename()
        || evidence["archive_sha256"] != digest
        || &evidence["build"] != build
        || !ran_as_target(evidence, target)
    {
        return Err(format!("stale/mismatched native evidence for {}", target.target).into());
    }
    let checks = evidence["checks"]
        .as_array()
        .ok_or("missing native smoke checks")?;
    let expected = smoke_commands(target);
    if checks.len() != expected.len() {
        return Err("incomplete native smoke evidence".into());
    }
    for (check, (program, arguments)) in checks.iter().zip(expected) {
        let hash = check["stdout_sha256"].as_str().unwrap_or("");
        if check["program"] != program
            || check["arguments"] != json!(arguments)
            || check["exit_code"] != 0
            || check["empty_path"] != smoke_uses_empty_path(&arguments)
            || hash.len() != 64
            || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err("invalid native smoke command evidence".into());
        }
    }
    backends::validate(&evidence["backends"])
        .and_then(|()| {
            let host = evidence["host_target"].as_str().unwrap_or_default();
            conformance::validate(&evidence["conformance"], target.runs_as(host))
        })
        .map_err(|error| format!("{}: {error}", target.target).into())
}

pub(crate) fn remove_if_present(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}
