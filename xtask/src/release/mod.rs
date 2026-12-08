//! Release inventory and evidence for the actual delivered development bundles.

mod conformance;
pub(crate) mod macos_signing;
mod manifest;
mod unpack;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(crate) use manifest::{Manifest, Target, VERSION};
use unpack::{Directory, read_small, regular_file};

use crate::{Options, Result};

const EVIDENCE_CLASS: &str = "native-command-smoke";
const SMOKE_STAGE: &str = "zip-staged-editing";
const SMOKE_ZIP: &str = "arcforge-smoke.zip";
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
const SMOKE_ZIP64: &str = "arcforge-smoke-zip64.zip";
const SMOKE_ZIP64_DESTINATION: &str = "arcforge-smoke-zip64-output";
const SMOKE_ZIP64_PAYLOAD: &[u8] = b"Hello from ZIP64.\n";
const SMOKE_ZIP64_LIST: usize = 24;
const SMOKE_ZIP64_TEST: usize = 25;
const SMOKE_ZIP64_EXTRACT: usize = 26;
const SMOKE_SHA256: &str = "10bc4978287c4ed20b57480eeaa7353c4fa765b6236da396e2d77280c58f642d";
const SMOKE_EXTRACT_BYTES: u64 =
    (b"Hello from ArcForge.\n".len() + "Привет из ZIP.\n".len()) as u64;

pub fn matrix(root: &Path) -> Result<()> {
    println!("{}", Manifest::load(root)?.matrix());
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
    json!({
        "schema_version": 1,
        "version": VERSION,
        "target": target.target,
        "source_commit": commit,
        "source_dirty": dirty,
        "target_manifest_sha256": manifest.sha256,
    })
}

pub fn verify_package(root: &Path, options: &Options) -> Result<()> {
    let manifest = Manifest::load(root)?;
    let host = crate::package::host_target(root)?;
    let target = manifest.target(options.target.as_deref().unwrap_or(&host))?;
    let dist = options
        .directory
        .clone()
        .unwrap_or_else(|| root.join("dist"));
    let evidence_path = dist.join(target.evidence_filename());
    // A failing attempt must never leave an earlier success eligible for release.
    remove_if_present(&evidence_path)?;
    if target.target != host {
        return Err(format!(
            "native delivery smoke requires {0}; host is {host}",
            target.target
        )
        .into());
    }
    let (commit, dirty) = source_state(root)?;
    let expected_build = build_info(&manifest, target, commit.as_deref(), dirty);
    let (directory, digest) = inspect_package(root, &dist, target, &expected_build)?;
    if target.target.ends_with("-apple-darwin") {
        let signed = macos_signing::validate(&directory.0, &expected_build)?;
        if options.sign_macos && !signed {
            return Err("macOS release requires Developer ID signing and notarization".into());
        }
        if signed {
            macos_signing::native_verify(root, &directory.0)?;
        }
    }
    let zip_fixtures = reference_zip_catalog()?;
    let sevenz_fixture = reference_sevenz_catalog()?;
    let checks = smoke(&directory.0, target, &zip_fixtures, &sevenz_fixture)?;
    check_helpers(&directory.0, target)?;
    let package = conformance::package_identity(target, &expected_build, &digest);
    let mut conformance = serde_json::Map::new();
    let cli = directory.0.join(&target.cli);
    if let Some(output) = &options.zip_write_evidence {
        let output = std::path::absolute(output)?;
        let zip64_checks: &[&str] = if options.large_zip64 {
            &["--large-offset", "--entry-count"]
        } else {
            &[]
        };
        let report = read_python_archive_evidence(
            root,
            &cli,
            &output,
            "scripts/verify_zip_creation.py",
            conformance::ZIP_CLASS,
            zip64_checks,
            &package,
        )?;
        conformance::validate_materialized_zip64(&report["checks"], options.large_zip64)?;
        conformance.insert("zip".to_owned(), write_conformance_report(&output, report)?);
    }
    if let Some(output) = &options.sevenz_write_evidence {
        let report =
            verify_sevenz_write(&directory.0, &cli, &std::path::absolute(output)?, &package)?;
        conformance.insert("7z".to_owned(), report);
    }
    if let Some(output) = &options.tar_write_evidence {
        let output = std::path::absolute(output)?;
        let report = read_python_archive_evidence(
            root,
            &cli,
            &output,
            "scripts/verify_tar_bundle.py",
            conformance::TAR_CLASS,
            &[],
            &package,
        )?;
        conformance::validate_tar(&report["checks"])?;
        conformance.insert("tar".to_owned(), write_conformance_report(&output, report)?);
    }
    let conformance = Value::Object(conformance);
    if options.zip_write_evidence.is_some()
        && options.sevenz_write_evidence.is_some()
        && options.tar_write_evidence.is_some()
    {
        conformance::validate(&conformance, &package, &zip_fixtures)?;
    }
    let evidence = json!({
        "schema_version": 1,
        "evidence_class": EVIDENCE_CLASS,
        "archive": target.filename(),
        "archive_sha256": digest,
        "build": expected_build,
        "host_target": host,
        "zip_fixtures": zip_fixtures,
        "sevenz_fixture": sevenz_fixture,
        "checks": checks,
        "conformance": conformance,
    });
    let temporary = evidence_path.with_extension("json.partial");
    remove_if_present(&temporary)?;
    fs::write(&temporary, serde_json::to_vec_pretty(&evidence)?)?;
    fs::rename(&temporary, &evidence_path)?;
    println!("Verified unpacked bundle: {}", target.filename());
    println!(
        "Evidence: {} ({EVIDENCE_CLASS}; no desktop interaction)",
        evidence_path.display()
    );
    Ok(())
}

fn read_python_archive_evidence(
    root: &Path,
    cli: &Path,
    output: &Path,
    script: &str,
    evidence_class: &str,
    arguments: &[&str],
    package: &Value,
) -> Result<Value> {
    let python = if cfg!(windows) { "python" } else { "python3" };
    let mut command = Command::new(python);
    command
        .current_dir(root)
        .args(["-E", "-B"])
        .arg(root.join(script))
        .arg("--cli")
        .arg(cli)
        .arg("--directory")
        .arg(output)
        .args(arguments);
    crate::run(&mut command)?;
    let report_path = output.join("evidence.json");
    let report: Value = serde_json::from_slice(&read_small(&report_path, 64 * 1024)?)?;
    Ok(json!({
        "schema_version": 1,
        "evidence_class": evidence_class,
        "package": package,
        "checks": report,
    }))
}

fn write_conformance_report(output: &Path, evidence: Value) -> Result<Value> {
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output.join("bundle-evidence.json"))?;
    serde_json::to_writer_pretty(file, &evidence)?;
    Ok(evidence)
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

fn verify_sevenz_write(
    directory: &Path,
    cli: &Path,
    output: &Path,
    package: &Value,
) -> Result<Value> {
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
    let volume_set = verify_sevenz_volume_set(directory, cli, &reader)?;
    let program = reader
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .ok_or("the 7-Zip reader's program name must be UTF-8")?;
    if read_small(&source, archive_bytes.len() as u64)? != archive_bytes {
        return Err("the independent 7-Zip reader changed the archive".into());
    }
    fs::create_dir(output)?;
    fs::write(output.join(SMOKE_CREATED_SEVENZ), &archive_bytes)?;
    write_conformance_report(
        output,
        json!({
            "schema_version": 1,
            "evidence_class": conformance::SEVENZ_CLASS,
            "package": package,
            "reader_command": { "program": program, "arguments": arguments },
            "created_archive": SMOKE_CREATED_SEVENZ,
            "checks": checks,
            "volume_set": volume_set,
        }),
    )
}

fn verify_sevenz_volume_set(directory: &Path, cli: &Path, reader: &Path) -> Result<Value> {
    let source = directory.join(SMOKE_REFERENCE_SEVENZ);
    let original = read_small(&source, SMOKE_SEVENZ_MAX_BYTES)?;
    let digest = format!("{:x}", Sha256::digest(&original));
    let parts = ["001", "002", "003"].map(|suffix| format!("{SMOKE_REFERENCE_SEVENZ}.{suffix}"));
    let [first, middle, last] = parts.each_ref().map(String::as_str);
    let invoke = |label: &str, arguments: &[&str], expected_exit| -> Result<Value> {
        let bytes = run_bounded_native_command(
            directory,
            label,
            Command::new(cli)
                .env("PATH", "")
                .args(arguments)
                .arg("--json"),
            expected_exit,
        )?;
        let mut response: Value = serde_json::from_slice(&bytes)?;
        Ok(response["data"].take())
    };

    let split = invoke(
        "7z-volume-split",
        &["split", SMOKE_REFERENCE_SEVENZ, "--part-size", "100"],
        0,
    )?;
    let lengths = parts
        .iter()
        .map(|part| read_small(&directory.join(part), 100).map(|data| data.len()))
        .collect::<Result<Vec<_>>>()?;
    let report = &split["report"];
    if lengths != [100, 100, 56]
        || report["written"].as_array().map(Vec::len) != Some(parts.len())
        || report["sha256"] != digest
    {
        return Err(
            "unpacked CLI did not split the independent 7z into its expected volumes".into(),
        );
    }
    let independently_read = run_smoke_command(
        directory,
        "7z-volume-reference-extract",
        Command::new(reader).args(["x", "-so", "-y", first, "README.txt"]),
    )?;
    if independently_read != SMOKE_REFERENCE_SEVENZ_ENTRIES[4].2.as_bytes() {
        return Err(
            "the independent 7-Zip reader returned unexpected bytes from the split set".into(),
        );
    }

    let listing = invoke(
        "7z-volume-original-list",
        &["list", SMOKE_REFERENCE_SEVENZ],
        0,
    )?;
    for (index, part) in parts.iter().enumerate() {
        let opened = invoke(&format!("7z-volume-list-{index}"), &["list", part], 0)?;
        if opened["capabilities"]["id"] != "7z" || opened["entries"] != listing["entries"] {
            return Err(format!("unpacked CLI listed unexpected 7z entries from {part}").into());
        }
    }

    let moved = "7z moved volume.bin";
    fs::rename(directory.join(middle), directory.join(moved))?;
    let missing = invoke("7z-volume-missing", &["list", last], 17)?;
    let wrong = format!("{middle}={first}");
    let refused = invoke(
        "7z-volume-refused",
        &["list", first, "--sidecar", &wrong],
        18,
    )?;
    if missing["open_failure"]["kind"] != "missing_sidecar"
        || missing["open_failure"]["reference"] != middle
        || refused["open_failure"]["kind"] != "sidecar_denied"
        || refused["open_failure"]["reference"] != middle
    {
        return Err("unpacked CLI did not name the missing and refused 7z part".into());
    }
    let provided = format!("{middle}={moved}");
    let joined = "7z-volume-joined.7z";
    let resolved = invoke(
        "7z-volume-join",
        &["join", last, "--sidecar", &provided, "--output", joined],
        0,
    )?;
    fs::rename(directory.join(moved), directory.join(middle))?;
    let tested = invoke("7z-volume-test", &["test", last], 0)?;
    if tested["report"]["outcome"] != "verified"
        || tested["report"]["whole_archive"] != true
        || resolved["report"]["sha256"] != digest
        || read_small(&directory.join(joined), SMOKE_SEVENZ_MAX_BYTES)? != original
        || read_small(&source, SMOKE_SEVENZ_MAX_BYTES)? != original
    {
        return Err("unpacked CLI did not verify and reassemble the original 7z bytes".into());
    }
    for (part, expected) in parts.iter().zip(original.chunks(100)) {
        if read_small(&directory.join(part), 100)? != expected {
            return Err(format!("unpacked CLI changed the bytes of 7z volume {part}").into());
        }
    }
    Ok(json!({
        "reference": SMOKE_REFERENCE_SEVENZ,
        "part_lengths": lengths,
        "three_volume_listing": "same entries from every part",
        "independent_reader_payload_sha256": format!("{:x}", Sha256::digest(&independently_read)),
        "missing_middle": "missing_sidecar",
        "refused_sidecar": "sidecar_denied",
        "reassembled_sha256": digest,
        "unpacked_cli_empty_path": true,
        "source_and_parts_unchanged": true,
    }))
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
    let commit = options
        .commit
        .as_deref()
        .ok_or("verify-release requires --commit FULL_SHA")?;
    let manifest = Manifest::load(root)?;
    let dist = options
        .directory
        .clone()
        .unwrap_or_else(|| root.join("dist"));
    verify_inventory(&manifest, &dist)?;
    let summary_path = options
        .conformance_summary
        .as_deref()
        .map(|path| conformance::summary_path(path, &dist))
        .transpose()?;
    let mut verified_packages = Vec::new();
    for target in &manifest.targets {
        let expected_build = build_info(&manifest, target, Some(commit), false);
        let (directory, digest) = inspect_package(root, &dist, target, &expected_build)?;
        if options.sign_macos
            && target.target.ends_with("-apple-darwin")
            && !macos_signing::validate(&directory.0, &expected_build)?
        {
            return Err("macOS release requires Developer ID signing and notarization".into());
        }
        let evidence: Value = serde_json::from_slice(&read_small(
            &dist.join(target.evidence_filename()),
            256 * 1024,
        )?)?;
        validate_evidence(&evidence, target, &expected_build, &digest)?;
        conformance::validate_materialized_zip64(
            &evidence["conformance"]["zip"]["checks"],
            options.large_zip64,
        )
        .map_err(|error| format!("{}: {error}", target.target))?;
        verified_packages.push((target, digest));
    }
    if let Some(path) = summary_path.as_deref() {
        conformance::write_summary(path, commit, &verified_packages, options.large_zip64)?;
    }
    println!(
        "Verified complete release: {} native bundles, {} exact assets, source {commit}",
        manifest.targets.len(),
        manifest.targets.len() * 3
    );
    Ok(())
}

fn verify_inventory(manifest: &Manifest, dist: &Path) -> Result<()> {
    let expected: BTreeSet<_> = manifest
        .targets
        .iter()
        .flat_map(Target::asset_names)
        .collect();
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
    Ok(())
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
            "source/version/target metadata mismatch for {}",
            target.filename()
        )
        .into());
    }
    verify_bundle_inventory(root, &directory.0, target)?;
    for relative in [&target.cli, &target.gui] {
        crate::package::verify_packaged_binary(&directory.0.join(relative), &target.target)?;
    }
    for helper in target.helpers() {
        crate::package::verify_packaged_binary(&directory.0.join(helper), &target.target)?;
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
    for (source, destination) in crate::package::application_icon_files(&target.target) {
        same_file(&root.join(source), &directory.0.join(destination))?;
    }
    if target.target.contains("apple") {
        macos_signing::validate(&directory.0, expected_build)?;
        let resources = directory.0.join("ArcForge.app/Contents/Resources");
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
        same_file(
            &directory.0.join(&target.cli),
            &directory.0.join("ArcForge.app/Contents/MacOS/arcforge-cli"),
        )?;
        let plist = directory.0.join("ArcForge.app/Contents/Info.plist");
        regular_file(&plist)?;
        if fs::read_to_string(plist)? != crate::package::macos_bundle_info_plist() {
            return Err("macOS application Info.plist differs from the package contract".into());
        }
    }
    Ok((directory, digest))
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
        &target.cli,
        &target.gui,
    ]
    .into_iter()
    .chain(target.helpers().iter().copied())
    .chain(target.libraries().iter().map(|library| library.file))
    .map(str::to_owned)
    .collect();
    for relative in ["docs", "licenses"] {
        expected.extend(relative_files(root, &root.join(relative))?);
    }
    if target.target.contains("apple") {
        if delivered.join(macos_signing::REPORT).try_exists()? {
            expected.extend(macos_signing::EXTRA_FILES.into_iter().map(str::to_owned));
        }
        expected.insert("ArcForge.app/Contents/Info.plist".to_owned());
        expected.insert("ArcForge.app/Contents/MacOS/arcforge-cli".to_owned());
        for relative in [
            "LICENSE",
            "NOTICE",
            "THIRD_PARTY_NOTICES.md",
            "DEPENDENCIES.json",
            "BUILD-INFO.json",
        ] {
            expected.insert(format!("ArcForge.app/Contents/Resources/{relative}"));
        }
        for relative in relative_files(root, &root.join("licenses"))? {
            expected.insert(format!("ArcForge.app/Contents/Resources/{relative}"));
        }
    }
    expected.extend(
        crate::package::application_icon_files(&target.target)
            .iter()
            .map(|&(_, destination)| destination.to_owned()),
    );
    let actual = relative_files(delivered, delivered)?;
    if actual != expected {
        return Err(format!(
            "bundle layout mismatch; missing: {:?}; unexpected: {:?}",
            expected.difference(&actual).collect::<Vec<_>>(),
            actual.difference(&expected).collect::<Vec<_>>()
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
    vec![
        (&target.cli, vec!["--version"]),
        (&target.cli, vec!["commands", "--json"]),
        (&target.cli, vec!["doctor", "--json"]),
        (&target.gui, vec!["--version"]),
        (&target.cli, vec!["list", SMOKE_ZIP, "--json"]),
        (
            &target.cli,
            vec!["preview", SMOKE_ZIP, "--entry", "1", "--json"],
        ),
        (
            &target.cli,
            vec![
                "extract",
                SMOKE_ZIP,
                "--output",
                SMOKE_EXTRACT_DIRECTORY,
                "--json",
            ],
        ),
        (
            &target.cli,
            vec![
                "delete",
                SMOKE_ZIP,
                "--entry",
                "0",
                "--output",
                SMOKE_EDITED_ZIP,
                "--json",
            ],
        ),
        (
            &target.cli,
            vec!["preview", SMOKE_EDITED_ZIP, "--entry", "0", "--json"],
        ),
        (
            &target.cli,
            vec![
                "rename",
                SMOKE_ZIP,
                "--entry",
                "1",
                "--name",
                "renamed.txt",
                "--output",
                SMOKE_RENAMED_ZIP,
                "--json",
            ],
        ),
        (&target.cli, vec!["list", SMOKE_RENAMED_ZIP, "--json"]),
        (
            &target.cli,
            vec!["preview", SMOKE_RENAMED_ZIP, "--entry", "1", "--json"],
        ),
        (&target.cli, vec!["test", SMOKE_ZIP, "--json"]),
        (
            &target.cli,
            vec![
                "hash",
                SMOKE_ZIP,
                "--entry",
                "0",
                "--expect",
                SMOKE_SHA256,
                "--json",
            ],
        ),
        (&target.cli, vec!["list", SMOKE_ZIP, "--csv"]),
        (
            &target.cli,
            vec![
                "create",
                "--compression",
                "stored",
                "--output",
                SMOKE_CREATED_ZIP,
                "--json",
                "--",
                SMOKE_CREATE_INPUT,
            ],
        ),
        (
            &target.cli,
            vec!["preview", SMOKE_CREATED_ZIP, "--entry", "0", "--json"],
        ),
        (
            &target.cli,
            vec![
                "create",
                "--format",
                "7z",
                "--level",
                "5",
                "--output",
                SMOKE_CREATED_SEVENZ,
                "--json",
                "--",
                SMOKE_SEVENZ_INPUT,
            ],
        ),
        (&target.cli, vec!["test", SMOKE_CREATED_SEVENZ, "--json"]),
        (
            &target.cli,
            vec![
                "extract",
                SMOKE_CREATED_SEVENZ,
                "--output",
                SMOKE_SEVENZ_DESTINATION,
                "--json",
            ],
        ),
        (&target.cli, vec!["list", SMOKE_REFERENCE_SEVENZ, "--json"]),
        (
            &target.cli,
            vec!["preview", SMOKE_REFERENCE_SEVENZ, "--entry", "4", "--json"],
        ),
        (&target.cli, vec!["test", SMOKE_REFERENCE_SEVENZ, "--json"]),
        (
            &target.cli,
            vec![
                "extract",
                SMOKE_REFERENCE_SEVENZ,
                "--output",
                SMOKE_REFERENCE_SEVENZ_DESTINATION,
                "--json",
            ],
        ),
        (&target.cli, vec!["list", SMOKE_ZIP64, "--json"]),
        (&target.cli, vec!["test", SMOKE_ZIP64, "--json"]),
        (
            &target.cli,
            vec![
                "extract",
                SMOKE_ZIP64,
                "--output",
                SMOKE_ZIP64_DESTINATION,
                "--json",
            ],
        ),
    ]
}

fn smoke_uses_empty_path(arguments: &[&str]) -> bool {
    [SMOKE_CREATED_SEVENZ, SMOKE_REFERENCE_SEVENZ, SMOKE_ZIP64]
        .iter()
        .any(|fixture| arguments.contains(fixture))
}

/// Run each bundled helper without a request: it must load its libraries
/// and refuse the request with its usage (exit 2), not fail to start.
fn check_helpers(directory: &Path, target: &Target) -> Result<()> {
    for helper in target.helpers() {
        let output = Command::new(directory.join(helper))
            .current_dir(directory)
            .stdin(Stdio::null())
            .output()?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        if output.status.code() != Some(2) || !stderr.starts_with(&format!("{helper}: ")) {
            return Err(format!(
                "the bundled {helper} did not start: {}; {stderr}",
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

fn smoke(
    directory: &Path,
    target: &Target,
    zip_fixtures: &Value,
    sevenz_fixture: &Value,
) -> Result<Vec<Value>> {
    let commands = smoke_commands(target);
    validate_reference_zip_operations(zip_fixtures, &commands)?;
    validate_reference_sevenz_catalog(sevenz_fixture, &commands)?;
    // Materialize the independently authored fixtures after inventory validation.
    let fixture = reference_zip_fixture(
        zip_fixtures,
        "zip",
        include_str!("../../../tests/fixtures/python-zipfile.hex"),
    )?;
    let reference_sevenz = reference_sevenz_bytes(sevenz_fixture)?;
    let reference_zip64 = reference_zip_fixture(
        zip_fixtures,
        "zip64",
        include_str!("../../../tests/fixtures/python-zip64.hex"),
    )?;
    fs::write(directory.join(SMOKE_ZIP), &fixture)?;
    fs::write(directory.join(SMOKE_REFERENCE_SEVENZ), &reference_sevenz)?;
    fs::write(directory.join(SMOKE_ZIP64), &reference_zip64)?;
    fs::write(directory.join(SMOKE_CREATE_INPUT), SMOKE_CREATE_TEXT)?;
    fs::write(directory.join(SMOKE_SEVENZ_INPUT), SMOKE_CREATE_TEXT)?;
    let mut checks = Vec::new();
    let mut created_sevenz = None;
    for (index, (program, arguments)) in commands.iter().enumerate() {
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
        let source_variant = reference_zip_variant(arguments);
        if let (Some(variant), Some("list")) = (source_variant, arguments.first().copied())
            && arguments.contains(&"--json")
        {
            validate_reference_zip_listing(
                zip_fixtures,
                variant,
                &serde_json::from_slice(&stdout)?,
            )?;
        }
        match index {
            6 => validate_extracted_fixture(directory, &fixture, zip_fixtures)?,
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
            SMOKE_ZIP64_EXTRACT => {
                validate_zip64_extraction(directory, &reference_zip64, zip_fixtures)?
            }
            _ => {}
        }
        checks.push(json!({
            "program": program,
            "arguments": arguments,
            "exit_code": 0,
            "empty_path": empty_path,
            "reference_zip_variant": source_variant,
            "reference_zip_verification": reference_zip_verification(arguments),
            "reference_sevenz_verification": reference_sevenz_verification(arguments),
            "stdout_sha256": format!("{:x}", Sha256::digest(&stdout)),
        }));
    }
    Ok(checks)
}

fn run_smoke_command(directory: &Path, name: &str, command: &mut Command) -> Result<Vec<u8>> {
    run_bounded_native_command(directory, name, command, 0)
}

fn run_bounded_native_command(
    directory: &Path,
    name: &str,
    command: &mut Command,
    expected_exit: i32,
) -> Result<Vec<u8>> {
    let stdout_path = directory.join(format!("{name}.stdout"));
    let stderr_path = directory.join(format!("{name}.stderr"));
    let description = format!("{:?} {:?}", command.get_program(), command.get_args());
    let mut child = command
        .current_dir(directory)
        .stdin(Stdio::null())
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
        std::thread::sleep(Duration::from_millis(50));
    };
    let stdout = read_small(&stdout_path, 1024 * 1024)?;
    let stderr = read_small(&stderr_path, 1024 * 1024)?;
    let (response, unexpected) = if expected_exit == 0 {
        (stdout, &stderr)
    } else {
        (stderr, &stdout)
    };
    if status.code() != Some(expected_exit) || !unexpected.is_empty() {
        return Err(format!(
            "unpacked smoke failed: {description}: {status}, expected exit {expected_exit}; {}",
            String::from_utf8_lossy(if unexpected.is_empty() {
                &response
            } else {
                unexpected
            })
        )
        .into());
    }
    Ok(response)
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

fn validate_extracted_fixture(directory: &Path, original: &[u8], catalog: &Value) -> Result<()> {
    let destination = directory.join(SMOKE_EXTRACT_DIRECTORY);
    if !fs::symlink_metadata(&destination)?.file_type().is_dir()
        || relative_files(&destination, &destination)?
            != BTreeSet::from(["hello.txt".into(), "folder/Привет.txt".into()])
    {
        return Err("unpacked CLI produced an unexpected extraction inventory".into());
    }
    for (id, (name, expected)) in [
        ("hello.txt", b"Hello from ArcForge.\n".as_slice()),
        ("folder/Привет.txt", "Привет из ZIP.\n".as_bytes()),
    ]
    .into_iter()
    .enumerate()
    {
        let bytes = read_small(&destination.join(name), expected.len() as u64)?;
        if bytes != expected
            || catalog["variants"]["zip"]["entries"][id]["sha256"]
                != format!("{:x}", Sha256::digest(&bytes))
        {
            return Err(format!("unpacked CLI extracted incorrect bytes for {name}").into());
        }
    }
    validate_smoke_source(directory, original)
}

fn validate_smoke_source(directory: &Path, original: &[u8]) -> Result<()> {
    if read_small(&directory.join(SMOKE_ZIP), original.len() as u64)? == original {
        Ok(())
    } else {
        Err("unpacked CLI changed the source ZIP fixture".into())
    }
}

fn reference_sevenz_catalog() -> Result<Value> {
    let catalog = serde_json::from_str(include_str!("../../../release/sevenz-fixtures.json"))?;
    validate_reference_sevenz_provenance(&catalog)?;
    Ok(catalog)
}

fn validate_reference_sevenz_provenance(catalog: &Value) -> Result<()> {
    let producer = &catalog["producer"];
    let command = producer["arguments"].as_array();
    if catalog["schema_version"] != 1
        || catalog["provider"] != "sevenz-rust2"
        || catalog["variant"] != "solid-lzma2"
        || producer["implementation"] != "7-Zip"
        || producer["version"] != "26.06"
        || producer["platform"] != "macOS ARM64"
        || command.is_none_or(|arguments| {
            arguments.first() != Some(&json!("a"))
                || arguments
                    .iter()
                    .any(|arg| arg.as_str().is_none_or(str::is_empty))
                || !["-m0=LZMA2", "-ms=on", "../solid.7z"]
                    .into_iter()
                    .all(|flag| arguments.iter().any(|arg| arg == flag))
        })
    {
        return Err("invalid independent producer provenance for the solid 7z fixture".into());
    }
    Ok(())
}

fn reference_sevenz_verification(arguments: &[&str]) -> Option<&'static str> {
    if !arguments.contains(&SMOKE_REFERENCE_SEVENZ) {
        return None;
    }
    match arguments.first().copied()? {
        "list" => Some("structure"),
        "extract" | "preview" | "test" => Some("verified-payload"),
        _ => None,
    }
}

fn validate_reference_sevenz_catalog(
    catalog: &Value,
    commands: &[(&str, Vec<&str>)],
) -> Result<()> {
    let operations = commands
        .iter()
        .filter(|(_, arguments)| arguments.contains(&SMOKE_REFERENCE_SEVENZ))
        .map(|(_, arguments)| {
            let level = reference_sevenz_verification(arguments)
                .ok_or("a reference 7z command has no verification level")?;
            Ok((arguments[0], level))
        })
        .collect::<Result<BTreeMap<_, _>>>()?;
    let entries = SMOKE_REFERENCE_SEVENZ_ENTRIES
        .iter()
        .enumerate()
        .map(|(id, (path, kind, contents))| {
            let digest =
                (*kind == "file").then(|| format!("{:x}", Sha256::digest(contents.as_bytes())));
            json!({"id": id, "path": path, "kind": kind, "size": contents.len(), "sha256": digest})
        })
        .collect::<Vec<_>>();
    if catalog["archive"] != SMOKE_REFERENCE_SEVENZ
        || catalog["fixture"] != "tests/fixtures/7zip-26.06-solid.hex"
        || catalog["operations"] != json!(operations)
        || catalog["preview_entry"] != 4
        || catalog["entries"] != json!(entries)
    {
        return Err("the solid 7z fixture inventory differs from the native smoke checks".into());
    }
    Ok(())
}

fn reference_sevenz_bytes(catalog: &Value) -> Result<Vec<u8>> {
    let bytes = decode_smoke_fixture(include_str!("../../../tests/fixtures/7zip-26.06-solid.hex"))?;
    if catalog["archive_size"] != bytes.len()
        || catalog["archive_sha256"] != format!("{:x}", Sha256::digest(&bytes))
    {
        return Err(
            "the independent 7z fixture does not match its registered size and SHA-256".into(),
        );
    }
    Ok(bytes)
}

fn reference_zip_catalog() -> Result<Value> {
    Ok(serde_json::from_str(include_str!(
        "../../../release/zip-fixtures.json"
    ))?)
}

fn reference_zip_variant(arguments: &[&str]) -> Option<&'static str> {
    [(SMOKE_ZIP, "zip"), (SMOKE_ZIP64, "zip64")]
        .into_iter()
        .find_map(|(archive, variant)| arguments.contains(&archive).then_some(variant))
}

fn reference_zip_verification(arguments: &[&str]) -> Option<&'static str> {
    reference_zip_variant(arguments)?;
    match arguments.first().copied()? {
        "list" => Some("structure"),
        "extract" | "preview" | "test" => Some("verified-payload"),
        "hash" => Some("verified-payload-and-sha256"),
        "delete" | "rename" => Some("verified-rewrite"),
        _ => None,
    }
}

fn validate_reference_zip_operations(
    catalog: &Value,
    commands: &[(&str, Vec<&str>)],
) -> Result<()> {
    for (archive, variant, embedded_source) in [
        (SMOKE_ZIP, "zip", "tests/fixtures/python-zipfile.hex"),
        (SMOKE_ZIP64, "zip64", "tests/fixtures/python-zip64.hex"),
    ] {
        let record = &catalog["variants"][variant];
        let actual = commands
            .iter()
            .filter(|(_, arguments)| reference_zip_variant(arguments) == Some(variant))
            .map(|(_, arguments)| {
                let level = reference_zip_verification(arguments)
                    .ok_or("a reference ZIP command has no verification level")?;
                Ok((arguments[0], level))
            })
            .collect::<Result<BTreeMap<_, _>>>()?;
        if record["archive"] != archive
            || record["fixture"] != embedded_source
            || record["operations"] != json!(actual)
        {
            return Err(format!(
                "the {variant} fixture operations differ from the native smoke commands"
            )
            .into());
        }
    }
    Ok(())
}

fn reference_zip_fixture(catalog: &Value, variant: &str, hex: &str) -> Result<Vec<u8>> {
    let fixture = decode_smoke_fixture(hex)?;
    if catalog["variants"][variant]["archive_sha256"] != format!("{:x}", Sha256::digest(&fixture)) {
        return Err(format!(
            "the independent {variant} fixture does not match its registered SHA-256"
        )
        .into());
    }
    Ok(fixture)
}

fn validate_reference_zip_listing(catalog: &Value, variant: &str, value: &Value) -> Result<()> {
    let data = &value["data"];
    let rows = data["entries"]
        .as_array()
        .ok_or("the native ZIP listing has no entries")?;
    let expected = catalog["variants"][variant]["entries"]
        .as_array()
        .ok_or("the reference ZIP fixture has no registered entries")?;
    if data["capabilities"]["id"] != variant
        || data["capabilities"]["provider"] != catalog["provider"]
        || rows.len() != expected.len()
        || !rows.iter().zip(expected).all(|(entry, expected)| {
            entry["id"] == expected["id"]
                && entry["name"]["display"] == expected["path"]
                && entry["size"] == expected["size"]
                && entry["compressed_size"] == expected["packed_size"]
                && entry["compression_method"] == expected["compression_method"]
                && entry["crc32"] == expected["crc32"]
        })
    {
        return Err(
            format!("the native {variant} listing differs from the reference fixture").into(),
        );
    }
    Ok(())
}

fn validate_zip64_extraction(directory: &Path, original: &[u8], catalog: &Value) -> Result<()> {
    let destination = directory.join(SMOKE_ZIP64_DESTINATION);
    if !fs::symlink_metadata(&destination)?.is_dir()
        || fs::read_dir(&destination)?
            .take(2)
            .collect::<std::io::Result<Vec<_>>>()?
            .len()
            != 1
    {
        return Err("unpacked CLI extracted unexpected ZIP64 paths".into());
    }
    let bytes = read_small(
        &destination.join("hello.txt"),
        SMOKE_ZIP64_PAYLOAD.len() as u64,
    )?;
    if bytes != SMOKE_ZIP64_PAYLOAD
        || catalog["variants"]["zip64"]["entries"][0]["sha256"]
            != format!("{:x}", Sha256::digest(&bytes))
    {
        return Err("unpacked CLI extracted unexpected ZIP64 bytes".into());
    }
    if read_small(&directory.join(SMOKE_ZIP64), original.len() as u64)? != original {
        return Err("unpacked CLI changed the independent ZIP64 fixture".into());
    }
    Ok(())
}

fn validate_zip64_smoke_output(index: usize, value: &Value) -> Result<()> {
    let data = &value["data"];
    let report = &data["report"];
    let size = SMOKE_ZIP64_PAYLOAD.len();
    let valid = match index {
        SMOKE_ZIP64_LIST => {
            let entry = &data["entries"][0];
            value["kind"] == "list"
                && data["capabilities"]["id"] == "zip64"
                && data["capabilities"]["provider"] == "zip-rs"
                && data["entries"]
                    .as_array()
                    .is_some_and(|entries| entries.len() == 1)
                && entry["id"] == 0
                && entry["name"]["display"] == "hello.txt"
                && entry["size"] == size
                && entry["compression_method"] == 0
                && entry["crc32"] == 0x2295_39d6u32
        }
        SMOKE_ZIP64_TEST => {
            value["kind"] == "test"
                && report["whole_archive"] == true
                && report["outcome"] == "verified"
                && report["bytes_verified"] == size
                && report["entries"]
                    == json!([{
                        "entry_id": 0, "name": "hello.txt", "bytes": size, "result": "verified"
                    }])
        }
        SMOKE_ZIP64_EXTRACT => {
            value["kind"] == "extract"
                && report["status"] == "completed"
                && report["destination_created"] == true
                && report["completed_entries"] == json!([0])
                && report["files_written"] == 1
                && report["directories_created"] == 0
                && report["bytes_written"] == size
                && report["crc32_verified"] == true
                && report["error"].is_null()
        }
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(
            format!("unpacked CLI reported unexpected ZIP64 results for smoke command {index}")
                .into(),
        )
    }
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
        if matches!(index, SMOKE_ZIP64_LIST..=SMOKE_ZIP64_EXTRACT) {
            return validate_zip64_smoke_output(index, &value);
        }
        if matches!(
            index,
            SMOKE_REFERENCE_SEVENZ_LIST..=SMOKE_REFERENCE_SEVENZ_EXTRACT
        ) {
            return validate_reference_sevenz_output(index, &value);
        }
        if index == 1 {
            let commands = value["data"]
                .as_array()
                .ok_or("commands response has no array")?;
            let implemented = [
                "version",
                "commands",
                "doctor",
                "formats",
                "list",
                "inventory",
                "info",
                "preview",
                "extract",
                "export-entry",
                "delete",
                "rename",
                "move",
                "copy",
                "update",
                "new-folder",
                "comment",
                "test",
                "hash",
                "export-listing",
                "filename-preview",
                "filename-profile",
                "convert-filenames",
                "create",
                "portable-cleanup",
            ];
            let planned = ["convert"];
            let mut names = BTreeSet::new();
            if value["kind"] != "commands"
                || commands.len() != implemented.len() + planned.len()
                || commands.iter().any(|command| {
                    let Some(name) = command["name"].as_str() else {
                        return true;
                    };
                    !names.insert(name)
                        || !matches!(
                            command["availability"].as_str(),
                            Some("implemented" | "planned")
                        )
                })
                || implemented.iter().any(|name| {
                    !commands
                        .iter()
                        .any(|row| row["name"] == *name && row["availability"] == "implemented")
                })
                || planned.iter().any(|name| {
                    !commands
                        .iter()
                        .any(|row| row["name"] == *name && row["availability"] == "planned")
                })
            {
                return Err("unpacked CLI violated command discovery contract".into());
            }
        } else if index == 2
            && (value["kind"] != "doctor"
                || value["data"]["application"]["name"] != "ArcForge"
                || value["data"]["application"]["version"] != VERSION
                || value["data"]["application"]["stage"] != SMOKE_STAGE
                || value["data"]["ready_for_archive_operations"] != true
                || value["data"]["archive_provider_count"] != 5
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
                        "compress",
                        "rar",
                        "7z",
                        "tar-ustar",
                        "tar-pax",
                        "tar-gnu"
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
                        "test",
                        "add_files",
                        "hash"
                    ])
                || value["data"]["providers"][0]["extraction_compression"]
                    != json!(["stored", "deflate"])
                || value["data"]["providers"][0]["write"] != true
                || value["data"]["providers"][0]["encrypted_content"] != false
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
                    != json!(["list", "info", "preview", "create", "extract", "test", "hash"])
                || value["data"]["providers"][3]["extraction_compression"]
                    != json!(["stored", "lzma", "lzma2"])
                || value["data"]["providers"][3]["write"] != true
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
                || value["data"]["providers"][4]["encrypted_content"] != false)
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

fn validate_evidence(evidence: &Value, target: &Target, build: &Value, digest: &str) -> Result<()> {
    if evidence["schema_version"] != 1
        || evidence["evidence_class"] != EVIDENCE_CLASS
        || evidence["archive"] != target.filename()
        || evidence["archive_sha256"] != digest
        || &evidence["build"] != build
        || evidence["host_target"] != target.target
        || evidence["zip_fixtures"] != reference_zip_catalog()?
        || evidence["sevenz_fixture"] != reference_sevenz_catalog()?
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
            || check.get("reference_zip_variant") != Some(&json!(reference_zip_variant(&arguments)))
            || check.get("reference_zip_verification")
                != Some(&json!(reference_zip_verification(&arguments)))
            || check.get("reference_sevenz_verification")
                != Some(&json!(reference_sevenz_verification(&arguments)))
            || hash.len() != 64
            || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err("invalid native smoke command evidence".into());
        }
    }
    let package = conformance::package_identity(target, build, digest);
    conformance::validate(
        &evidence["conformance"],
        &package,
        &evidence["zip_fixtures"],
    )
    .map_err(|error| format!("{}: {error}", target.target).into())
}

pub(crate) fn remove_if_present(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}
