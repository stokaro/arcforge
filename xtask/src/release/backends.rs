//! Fail early on a bundle whose backends are missing, damaged or drifted
//! (#43). The packaged CLI reports the providers it registered (`doctor`)
//! and the crates each provider record names (`formats`); both must agree
//! with each other, with `Cargo.lock` at this revision and with the
//! bundle's `DEPENDENCIES.json`. The components ArcForge loads beside its
//! executables must be present and built for the target. Injected faults
//! in a copy of the real bundle prove that each check fails with a message
//! that says what to do.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use super::Target;
use super::unpack::Directory;
use crate::Result;

/// The providers' versions and crates, as the packaged CLI reports them.
/// `target` is the one whose code ran, `rebuild` what to do about a fault.
pub(crate) fn check(
    doctor: &Value,
    formats: &Value,
    lock: &str,
    dependencies: &Value,
    target: &str,
    rebuild: &str,
) -> Result<Value> {
    // Each codec library checks itself at startup (arcforge-core
    // archive::backends); a library that is absent or decodes wrongly
    // makes the CLI not ready.
    let codecs = doctor["data"]["backends"]
        .as_array()
        .filter(|rows| !rows.is_empty())
        .ok_or_else(|| {
            format!("the packaged CLI's doctor report lists no codec library checks; {rebuild}")
        })?;
    for codec in codecs {
        if codec["state"] != "ok" {
            return Err(format!(
                "the packaged CLI's {} codec library failed its self-check: {}; {rebuild}",
                codec["id"].as_str().unwrap_or("unnamed"),
                codec["reason"].as_str().unwrap_or("no reason given")
            )
            .into());
        }
    }
    if doctor["data"]["ready_for_archive_operations"] != true {
        return Err(format!(
            "the packaged CLI's doctor report is not ready for archive operations; {rebuild}"
        )
        .into());
    }
    let registered: BTreeMap<&str, &str> = doctor["data"]["providers"]
        .as_array()
        .ok_or("the packaged CLI's doctor report lists no providers")?
        .iter()
        .filter_map(|provider| Some((provider["name"].as_str()?, provider["version"].as_str()?)))
        .collect();
    let records = formats["data"]["providers"]
        .as_array()
        .filter(|_| formats["data"]["schema"] == "arcforge.format-support")
        .ok_or("the packaged CLI's formats report has no provider records")?;
    let locked = lockfile(lock);
    let bundled = bundle_inventory(dependencies)?;
    let mut report = Vec::new();
    let mut system_programs = Vec::new();
    for record in records {
        let id = record["id"]
            .as_str()
            .ok_or("a provider record without an id")?;
        let version = record["version"].as_str().unwrap_or("");
        let for_target = record["targets"]
            .as_array()
            .is_some_and(|targets| targets.iter().any(|row| row == target));
        if for_target && record["distribution"] == "optional" {
            // A program the system supplies, such as bsdtar: nothing of it
            // is in the bundle, and whether this computer has it is the
            // record's availability, not the bundle's health.
            if let Some(running) = registered.get(id)
                && *running != version
            {
                return Err(format!(
                    "the packaged CLI registers {id} {running}, but its record says {version}; {rebuild}"
                )
                .into());
            }
            system_programs.push(id);
            continue;
        }
        if !for_target || record["distribution"] != "bundled" {
            continue;
        }
        if record["availability"]["state"] != "available" {
            return Err(format!(
                "the packaged CLI reports its bundled {id} backend as {}: {}; {rebuild}",
                record["availability"]["state"],
                record["availability"]["reason"]
                    .as_str()
                    .unwrap_or("no reason given")
            )
            .into());
        }
        // A provider opened by a signature is registered at startup; the
        // others (Scan for Entries) only when asked.
        let automatic = record["entry_point"]
            .as_str()
            .is_some_and(|entry| entry.starts_with("registered"));
        match registered.get(id) {
            Some(running) if *running != version => {
                return Err(format!(
                    "the packaged CLI registers {id} {running}, but its record says {version}; {rebuild}"
                )
                .into());
            }
            None if automatic => {
                return Err(format!(
                    "the packaged CLI was built without the {id} backend: doctor registers only {:?}; {rebuild}",
                    registered.keys().collect::<Vec<_>>()
                )
                .into());
            }
            _ => {}
        }
        let mut crates = Vec::new();
        for dependency in record["dependencies"].as_array().into_iter().flatten() {
            let name = dependency["name"].as_str().unwrap_or("");
            let version = dependency["version"].as_str().unwrap_or("");
            let pinned = locked.get(name).map(Vec::as_slice).unwrap_or_default();
            if !pinned.contains(&version) {
                return Err(format!(
                    "version drift: the packaged {id} backend uses {name} {version}, but Cargo.lock at this revision pins {}; {rebuild}",
                    if pinned.is_empty() { "none".to_owned() } else { pinned.join(", ") }
                )
                .into());
            }
            if !bundled
                .get(name)
                .is_some_and(|versions| versions.contains(&version))
            {
                return Err(format!(
                    "the bundle's DEPENDENCIES.json does not list {name} {version}, which its {id} backend uses; {rebuild}"
                )
                .into());
            }
            crates.push(format!("{name} {version}"));
        }
        report.push(json!({"provider": id, "version": version, "dependencies": crates}));
    }
    for name in registered.keys() {
        if !report.iter().any(|row| row["provider"] == *name) && !system_programs.contains(name) {
            return Err(format!(
                "the packaged CLI registers {name}, which has no bundled provider record for {target}; {rebuild}"
            )
            .into());
        }
    }
    Ok(Value::Array(report))
}

/// Versions by package name, from the `[[package]]` tables of Cargo.lock.
fn lockfile(lock: &str) -> BTreeMap<&str, Vec<&str>> {
    let mut packages: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut name = None;
    for line in lock.lines() {
        if line == "[[package]]" {
            name = None;
        } else if let Some(value) = line.strip_prefix("name = ") {
            name = Some(value.trim_matches('"'));
        } else if let (Some(package), Some(value)) = (name, line.strip_prefix("version = ")) {
            packages
                .entry(package)
                .or_default()
                .push(value.trim_matches('"'));
        }
    }
    packages
}

fn bundle_inventory(dependencies: &Value) -> Result<BTreeMap<&str, Vec<&str>>> {
    let mut packages: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for package in dependencies["packages"]
        .as_array()
        .ok_or("the bundle's DEPENDENCIES.json lists no packages")?
    {
        if let (Some(name), Some(version)) = (package["name"].as_str(), package["version"].as_str())
        {
            packages.entry(name).or_default().push(version);
        }
    }
    Ok(packages)
}

/// Run the unpacked CLI's `doctor` and `formats` on `host`, require that
/// the code for the expected CPU ran, and check its backends.
pub(crate) fn probe(
    root: &Path,
    bundle: &Path,
    target: &Target,
    host: &str,
) -> Result<(Value, Reports)> {
    let lock = fs::read_to_string(root.join("Cargo.lock"))?;
    let dependencies: Value = serde_json::from_slice(&super::read_small(
        &bundle.join("DEPENDENCIES.json"),
        16 * 1024 * 1024,
    )?)?;
    // The output goes beside, not into, the bundle: the packager probes
    // its staging folder before archiving it.
    let scratch = Directory::new()?;
    let program = std::path::absolute(bundle.join(target.cli()?))?;
    let report = |command: &str| -> Result<Value> {
        let mut cli = Command::new(&program);
        cli.env("PATH", "").args([command, "--json"]);
        let (status, stdout, stderr) =
            super::run_bounded(&scratch.0, &format!("backends-{command}"), &mut cli)?;
        if !status.success() {
            return Err(format!(
                "the packaged CLI could not report its backends ({command} {status}): {}; it may be damaged or built for another system",
                String::from_utf8_lossy(&stderr)
            )
            .into());
        }
        Ok(serde_json::from_slice(&stdout)?)
    };
    let reports = Reports {
        doctor: report("doctor")?,
        formats: report("formats")?,
        lock,
        dependencies,
        target: target.runs_as(host).to_owned(),
        rebuild: target.rebuild(),
    };
    let expected = reports.target.split('-').next().unwrap_or_default();
    if reports.doctor["data"]["architecture"] != expected {
        return Err(format!(
            "the packaged CLI ran its {} code, not {expected}; {}",
            reports.doctor["data"]["architecture"], reports.rebuild
        )
        .into());
    }
    let providers = reports.check(&reports.doctor, &reports.formats)?;
    Ok((providers, reports))
}

/// What a component beside the executables is for, so a missing one is
/// named with its purpose.
fn purpose(relative: &str) -> &'static str {
    if relative.ends_with("arcforge-alert-gtk") {
        "the GTK alert helper ArcForge starts beside its executable on Linux"
    } else if relative.ends_with("arcforge-sfx.exe") || relative.ends_with("arcforge-sfx-x64.exe") {
        "the program that starts the self-extracting archives ArcForge creates"
    } else if relative.ends_with("arcforge_preview.dll") {
        "the Explorer preview handler"
    } else if relative.ends_with(crate::package::quicklook::EXECUTABLE) {
        "the Quick Look extension's executable"
    } else if relative.ends_with(crate::package::spotlight::EXECUTABLE) {
        "the Spotlight importer's library"
    } else if relative.ends_with(crate::package::share::EXECUTABLE) {
        "the Share extension's executable"
    } else if relative.ends_with(crate::package::shortcuts::EXECUTABLE) {
        "the executable of the Shortcuts actions"
    } else if relative.contains("cli") {
        "the command-line interface"
    } else {
        "the application"
    }
}

/// The executables and libraries a bundle loads, relative to its root.
pub(crate) fn components(target: &Target) -> Vec<String> {
    let mut components: Vec<String> = target.cli.iter().cloned().collect();
    components.push(target.gui.clone());
    components.extend(target.helpers().iter().map(|helper| helper.file.to_owned()));
    components.extend(
        target
            .libraries()
            .iter()
            .map(|library| library.file.to_owned()),
    );
    if target.target.contains("apple") && target.variant.has_quick_look_extension() {
        components.push(format!(
            "{}/Contents/MacOS/{}",
            crate::package::quicklook::APPEX,
            crate::package::quicklook::EXECUTABLE
        ));
    }
    if target.target.contains("apple") && target.variant.has_spotlight_importer() {
        components.push(format!(
            "{}/Contents/MacOS/{}",
            crate::package::spotlight::BUNDLE,
            crate::package::spotlight::EXECUTABLE
        ));
    }
    if target.target.contains("apple") && target.variant.has_share_extension() {
        components.push(format!(
            "{}/Contents/MacOS/{}",
            crate::package::share::APPEX,
            crate::package::share::EXECUTABLE
        ));
    }
    if target.target.contains("apple") && target.variant.has_shortcuts_extension() {
        components.push(format!(
            "{}/Contents/MacOS/{}",
            crate::package::shortcuts::APPEX,
            crate::package::shortcuts::EXECUTABLE
        ));
    }
    components
}

/// Every component present, a regular file, complete, and built for the
/// target.
pub(crate) fn check_components(bundle: &Path, target: &Target) -> Result<()> {
    components(target)
        .iter()
        .try_for_each(|relative| check_component(bundle, target, relative))
}

fn check_component(bundle: &Path, target: &Target, relative: &str) -> Result<()> {
    let rebuild = target.rebuild();
    let path = bundle.join(relative);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => {
            return Err(format!(
                "the bundle's {relative} ({}) is not a regular file; {rebuild}",
                purpose(relative)
            )
            .into());
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!(
                "the bundle lacks {relative}, {}; {rebuild}",
                purpose(relative)
            )
            .into());
        }
        Err(error) => return Err(error.into()),
    }
    let checked = match target
        .libraries()
        .iter()
        .find(|library| library.file == relative)
    {
        Some(library) => crate::package::verify_library(&path, &target.target, library.exports),
        None => crate::package::verify_packaged_binary(&path, target),
    };
    checked.map_err(|error| {
        format!(
            "the bundle's {relative} ({}) is unusable: {error}; {rebuild}",
            purpose(relative)
        )
        .into()
    })
}

/// Make an executable claim the target's other CPU: the change a build for
/// the wrong architecture makes to the header the checks read. A universal
/// executable loses a slice instead, as when one was never merged.
fn swap_architecture(bytes: &mut Vec<u8>, target: &str) -> Result<()> {
    let arm = target.starts_with("aarch64");
    if target == super::UNIVERSAL {
        let slice = crate::package::macho::parse_slices(bytes, bytes.len() as u64)?
            .first()
            .copied()
            .ok_or("no slices")?;
        let start = usize::try_from(slice.offset)?;
        bytes.truncate(start + usize::try_from(slice.size)?);
        bytes.drain(..start);
    } else if target.contains("linux") {
        let machine: u16 = if arm { 62 } else { 183 };
        bytes
            .get_mut(18..20)
            .ok_or("ELF header too short")?
            .copy_from_slice(&machine.to_le_bytes());
    } else if target.contains("apple") {
        let cpu = if arm {
            crate::package::macho::CPU_X86_64
        } else {
            crate::package::macho::CPU_ARM64
        };
        bytes
            .get_mut(4..8)
            .ok_or("Mach-O header too short")?
            .copy_from_slice(&cpu.to_le_bytes());
    } else {
        let pe = u32::from_le_bytes(
            bytes
                .get(60..64)
                .ok_or("DOS header too short")?
                .try_into()?,
        ) as usize;
        let machine: u16 = if arm { 0x8664 } else { 0xaa64 };
        bytes
            .get_mut(pe + 4..pe + 6)
            .ok_or("PE header too short")?
            .copy_from_slice(&machine.to_le_bytes());
    }
    Ok(())
}

/// Name the temporary copy `<copy>` in a check's message.
fn in_copy(directory: &Directory, result: Result<()>) -> Result<()> {
    result.map_err(|error| {
        error
            .to_string()
            .replace(&*directory.0.to_string_lossy(), "<copy>")
            .into()
    })
}

/// A library name in the CLI to replace, and its replacement of the same
/// length: a library a clean system lacks, or the C runtime from a DLL.
/// Also the message the replacement must cause.
type Replacement = (&'static [&'static [u8]], &'static [u8]);

fn dependency_gap(target: &str) -> (Replacement, &'static str) {
    if target.contains("linux") {
        (
            (&[b"libgcc_s.so.1\0"], b"libzstd.so.1\0\0"),
            "loads libzstd.so.1",
        )
    } else if target.contains("apple") {
        (
            (
                &[b"/usr/lib/libSystem.B.dylib\0"],
                b"/opt/lib/libSystem.B.dylib\0",
            ),
            "loads /opt/lib/libSystem.B.dylib",
        )
    } else {
        (
            (&[b"KERNEL32.dll\0", b"kernel32.dll\0"], b"MSVCR120.dll\0"),
            "imports the C runtime",
        )
    }
}

/// The reports `doctor` and `formats` gave for the verified bundle.
pub(crate) struct Reports {
    pub doctor: Value,
    pub formats: Value,
    pub lock: String,
    pub dependencies: Value,
    /// The target whose code gave the reports.
    target: String,
    rebuild: String,
}

impl Reports {
    /// [`check`] the given reports, these or damaged ones, against the
    /// bundle's other inputs.
    fn check(&self, doctor: &Value, formats: &Value) -> Result<Value> {
        check(
            doctor,
            formats,
            &self.lock,
            &self.dependencies,
            &self.target,
            &self.rebuild,
        )
    }
}

/// The faults [`inject_faults`] puts into copies of a verified bundle.
pub(crate) const FAULTS: [&str; 9] = [
    "missing-component",
    "truncated-component",
    "wrong-architecture",
    "runtime-dependency-gap",
    "unexpected-license-input",
    "tar-backend-not-compiled-in",
    "rar-backend-not-compiled-in",
    "provider-version-drift",
    "codec-library-failed",
];

/// Damage copies of the verified bundle's parts in one way each and
/// require the checks to reject every copy with a message that names the
/// damage and says to rebuild. Return one record per fault.
pub(crate) fn inject_faults(
    root: &Path,
    bundle: &Path,
    target: &Target,
    reports: &Reports,
) -> Result<Vec<Value>> {
    let components = components(target);
    // The component that ships beside the executables: the Linux alert
    // helper, the Windows preview DLL or the Quick Look extension.
    let extra = components
        .iter()
        .find(|relative| target.cli.as_ref() != Some(*relative) && **relative != target.gui)
        .ok_or("this target ships no component beside its executables")?;
    let copy =
        |relative: &str, damage: &dyn Fn(&mut Vec<u8>) -> Result<()>| -> Result<Result<()>> {
            let directory = Directory::new()?;
            let destination = directory.0.join(relative);
            fs::create_dir_all(destination.parent().ok_or("a component without a folder")?)?;
            let mut bytes = fs::read(bundle.join(relative))?;
            damage(&mut bytes)?;
            fs::write(&destination, bytes)?;
            Ok(in_copy(
                &directory,
                check_component(&directory.0, target, relative),
            ))
        };
    let missing = {
        let directory = Directory::new()?;
        in_copy(&directory, check_component(&directory.0, target, extra))
    };
    let truncated = copy(extra, &|bytes| {
        bytes.truncate(bytes.len() / 2);
        Ok(())
    })?;
    let foreign = copy(target.cli()?, &|bytes| {
        swap_architecture(bytes, &target.target)
    })?;
    let (library, expected_gap) = dependency_gap(&target.target);
    let gap = copy(target.cli()?, &|bytes| {
        let (from, to) = library;
        let mut found = false;
        for from in from {
            let mut start = 0;
            while let Some(at) = bytes[start..]
                .windows(from.len())
                .position(|window| window == *from)
            {
                bytes[start + at..start + at + to.len()].copy_from_slice(to);
                start += at + to.len();
                found = true;
            }
        }
        if found {
            Ok(())
        } else {
            Err(format!("fault injection found no {from:?} in the CLI").into())
        }
    })?;
    // A license file the source does not have, in the unpacked bundle
    // itself for the inventory check, removed again at once.
    let unexpected = bundle.join("licenses").join("UNEXPECTED-LICENSE.txt");
    fs::write(&unexpected, "Not part of ArcForge's license inputs.\n")?;
    let license = super::verify_bundle_inventory(root, bundle, target);
    fs::remove_file(&unexpected)?;
    let strip = |provider: &str| {
        let mut doctor = reports.doctor.clone();
        if let Some(providers) = doctor["data"]["providers"].as_array_mut() {
            providers.retain(|row| row["name"] != provider);
        }
        reports.check(&doctor, &reports.formats).map(|_| ())
    };
    let mut drifted = reports.formats.clone();
    let dependency = drifted["data"]["providers"]
        .as_array_mut()
        .and_then(|providers| providers.iter_mut().find(|row| row["id"] == "stream-rs"))
        .and_then(|row| row["dependencies"].as_array_mut())
        .and_then(|crates| crates.first_mut())
        .ok_or("the formats report has no stream-rs dependency")?;
    let drifted_crate = dependency["name"].as_str().unwrap_or("").to_owned();
    dependency["version"] = json!("0.0.0-drifted");
    let drift = reports.check(&reports.doctor, &drifted).map(|_| ());
    let mut broken = reports.doctor.clone();
    let codec = broken["data"]["backends"]
        .as_array_mut()
        .and_then(|codecs| codecs.first_mut())
        .ok_or("the doctor report has no codec library checks")?;
    let codec_name = codec["id"].as_str().unwrap_or("").to_owned();
    codec["state"] = json!("failed");
    codec["reason"] = json!("injected: decodes wrongly");
    let codec_failed = reports.check(&broken, &reports.formats).map(|_| ());
    let faults = [
        (missing, format!("the bundle lacks {extra}")),
        (truncated, "is truncated".to_owned()),
        (foreign, format!("is not a {} executable", target.target)),
        (gap, expected_gap.to_owned()),
        (license, "licenses/UNEXPECTED-LICENSE.txt".to_owned()),
        (
            strip("tar-rs"),
            "built without the tar-rs backend".to_owned(),
        ),
        (strip("rars"), "built without the rars backend".to_owned()),
        (
            drift,
            format!(
                "version drift: the packaged stream-rs backend uses {drifted_crate} 0.0.0-drifted"
            ),
        ),
        (
            codec_failed,
            format!("{codec_name} codec library failed its self-check"),
        ),
    ];
    FAULTS
        .iter()
        .zip(faults)
        .map(|(name, (result, expected))| {
            let message = match result {
                Ok(()) => {
                    return Err(format!("fault injection: a bundle with the {name} fault passed the checks").into());
                }
                Err(error) => error.to_string(),
            };
            if !message.contains(&expected) || !message.contains("rebuild the bundle") {
                return Err(format!(
                    "fault injection: the {name} fault was caught with an unhelpful message: {message}"
                )
                .into());
            }
            Ok(json!({"fault": name, "detected": true, "message": message}))
        })
        .collect()
}

/// Check the backends section of native evidence: providers reported
/// and every injected fault detected.
pub(crate) fn validate(section: &Value) -> Result<()> {
    let providers = section["providers"]
        .as_array()
        .filter(|rows| !rows.is_empty());
    let faults = section["faults"].as_array();
    let complete = providers.is_some()
        && faults.is_some_and(|faults| {
            faults.len() == FAULTS.len()
                && faults.iter().zip(FAULTS).all(|(row, name)| {
                    row["fault"] == name
                        && row["detected"] == true
                        && row["message"].as_str().is_some_and(|text| !text.is_empty())
                })
        });
    if complete {
        Ok(())
    } else {
        Err("the native evidence lacks the backend check or a detected injected fault; rerun cargo xtask verify-package".into())
    }
}

/// A backends section that passes [`validate`], for release tests.
#[cfg(test)]
pub(crate) fn passing_section() -> Value {
    json!({
        "providers": [{"provider": "zip-rs", "version": "9.8.2", "dependencies": []}],
        "faults": FAULTS.iter().map(|name| json!({
            "fault": name, "detected": true, "message": "rebuild the bundle"
        })).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: &str = "x86_64-unknown-linux-gnu";
    const REBUILD: &str = "rebuild the bundle with `cargo xtask package`";
    const LOCK: &str = "[[package]]\nname = \"tar\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"zip\"\nversion = \"9.8.2\"\n";

    fn record(id: &str, version: &str, entry: &str, crates: &[(&str, &str)]) -> Value {
        json!({
            "id": id,
            "version": version,
            "distribution": "bundled",
            "targets": [TARGET],
            "entry_point": entry,
            "availability": {"state": "available"},
            "dependencies": crates.iter().map(|(name, version)| json!({"name": name, "version": version})).collect::<Vec<_>>(),
        })
    }

    struct Reports {
        doctor: Value,
        formats: Value,
        dependencies: Value,
    }

    fn healthy() -> Reports {
        Reports {
            doctor: json!({"data": {
                "ready_for_archive_operations": true,
                "backends": [{"id": "flate2", "codecs": ["deflate"], "state": "ok"}],
                "providers": [
                    {"name": "zip-rs", "version": "9.8.2"},
                    {"name": "tar-rs", "version": "0.1.0"},
                ],
            }}),
            formats: json!({"data": {"schema": "arcforge.format-support", "providers": [
                record("zip-rs", "9.8.2", "registered: a ZIP signature", &[("zip", "9.8.2")]),
                record("zip-scan", "0.1.0", "explicit: Scan for Entries", &[]),
                record("tar-rs", "0.1.0", "registered: a TAR header", &[("tar", "1.0.0")]),
            ]}}),
            dependencies: json!({"packages": [
                {"name": "zip", "version": "9.8.2"},
                {"name": "tar", "version": "1.0.0"},
            ]}),
        }
    }

    fn checked(reports: &Reports) -> Result<Value> {
        check(
            &reports.doctor,
            &reports.formats,
            LOCK,
            &reports.dependencies,
            TARGET,
            REBUILD,
        )
    }

    fn rejected(reports: &Reports, expected: &str) {
        let error = checked(reports)
            .expect_err("a broken backend passed")
            .to_string();
        assert!(error.contains(expected), "{error}");
        assert!(error.contains(REBUILD), "{error}");
    }

    #[test]
    fn healthy_backends_report_each_provider_and_crate() -> Result<()> {
        let report = checked(&healthy())?;
        assert_eq!(
            report,
            json!([
                {"provider": "zip-rs", "version": "9.8.2", "dependencies": ["zip 9.8.2"]},
                {"provider": "zip-scan", "version": "0.1.0", "dependencies": []},
                {"provider": "tar-rs", "version": "0.1.0", "dependencies": ["tar 1.0.0"]},
            ])
        );
        Ok(())
    }

    #[test]
    fn a_backend_left_out_of_the_build_fails_early() {
        let mut reports = healthy();
        reports.doctor["data"]["providers"]
            .as_array_mut()
            .unwrap()
            .pop();
        rejected(&reports, "built without the tar-rs backend");
    }

    #[test]
    fn a_codec_library_that_fails_its_self_check_fails_early() {
        let mut reports = healthy();
        reports.doctor["data"]["backends"][0] = json!({"id": "flate2", "codecs": ["deflate"], "state": "failed", "reason": "absent from this build"});
        rejected(
            &reports,
            "flate2 codec library failed its self-check: absent from this build",
        );
        let mut reports = healthy();
        reports.doctor["data"]["ready_for_archive_operations"] = json!(false);
        rejected(&reports, "not ready for archive operations");
        let mut reports = healthy();
        reports.doctor["data"]["backends"] = json!([]);
        rejected(&reports, "lists no codec library checks");
    }

    #[test]
    fn an_explicit_provider_need_not_be_registered_at_startup() -> Result<()> {
        // zip-scan runs only for Scan for Entries; doctor does not list it.
        checked(&healthy()).map(|_| ())
    }

    #[test]
    fn an_unavailable_backend_fails_with_its_reason() {
        let mut reports = healthy();
        reports.formats["data"]["providers"][2]["availability"] =
            json!({"state": "unavailable", "reason": "the codec failed to load"});
        rejected(&reports, "the codec failed to load");
    }

    #[test]
    fn a_registered_version_that_differs_from_the_record_fails() {
        let mut reports = healthy();
        reports.doctor["data"]["providers"][0]["version"] = json!("9.7.0");
        rejected(
            &reports,
            "registers zip-rs 9.7.0, but its record says 9.8.2",
        );
    }

    #[test]
    fn a_crate_version_that_drifted_from_the_lockfile_fails() {
        let mut reports = healthy();
        reports.formats["data"]["providers"][2]["dependencies"][0]["version"] = json!("1.1.0");
        rejected(
            &reports,
            "version drift: the packaged tar-rs backend uses tar 1.1.0, but Cargo.lock at this revision pins 1.0.0",
        );
    }

    #[test]
    fn a_crate_missing_from_the_bundle_inventory_fails() {
        let mut reports = healthy();
        reports.dependencies["packages"]
            .as_array_mut()
            .unwrap()
            .pop();
        rejected(&reports, "DEPENDENCIES.json does not list tar 1.0.0");
    }

    #[test]
    fn a_registered_provider_without_a_record_fails() {
        let mut reports = healthy();
        reports.doctor["data"]["providers"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name": "rars", "version": "1.0.0"}));
        rejected(
            &reports,
            "registers rars, which has no bundled provider record",
        );
    }

    /// A provider that runs a program the system supplies bundles nothing,
    /// and the computer that packages may lack the program.
    #[test]
    fn a_provider_of_a_system_program_needs_no_bundled_record() -> Result<()> {
        let mut reports = healthy();
        reports.doctor["data"]["providers"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name": "libarchive-helper", "version": "0.1.0"}));
        reports.formats["data"]["providers"]
            .as_array_mut()
            .unwrap()
            .push(
                json!({"id": "libarchive-helper", "version": "0.1.0", "distribution": "optional",
                "targets": [TARGET], "entry_point": "registered: helper",
                "availability": {"state": "unavailable"}}),
            );
        let report = checked(&reports)?;
        assert!(
            !report
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["provider"] == "libarchive-helper")
        );
        reports.doctor["data"]["providers"][2]["version"] = json!("0.2.0");
        rejected(
            &reports,
            "registers libarchive-helper 0.2.0, but its record says 0.1.0",
        );
        Ok(())
    }

    #[test]
    fn providers_built_for_other_targets_are_not_required() -> Result<()> {
        let mut reports = healthy();
        reports.formats["data"]["providers"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "macos-only", "distribution": "bundled", "targets": ["aarch64-apple-darwin"],
                "entry_point": "registered: elsewhere", "availability": {"state": "unavailable"}}));
        checked(&reports).map(|_| ())
    }

    #[test]
    fn evidence_must_record_every_injected_fault_as_detected() {
        assert!(validate(&passing_section()).is_ok());
        let mut missing = passing_section();
        missing["faults"].as_array_mut().unwrap().pop();
        assert!(validate(&missing).is_err());
        let mut undetected = passing_section();
        undetected["faults"][1]["detected"] = json!(false);
        assert!(validate(&undetected).is_err());
        let mut no_providers = passing_section();
        no_providers["providers"] = json!([]);
        assert!(validate(&no_providers).is_err());
    }

    #[test]
    fn a_swapped_architecture_is_the_other_cpu_for_every_target() -> Result<()> {
        let manifest = super::super::Manifest::load(&crate::workspace_root()?)?;
        let directory = Directory::new()?;
        for target in &manifest.targets {
            let path = directory.0.join("binary");
            let mut bytes = vec![0_u8; 128];
            if target.target.contains("linux") {
                bytes[..6].copy_from_slice(b"\x7fELF\x02\x01");
                bytes[18..20].copy_from_slice(
                    &(if target.target.starts_with("aarch64") {
                        183_u16
                    } else {
                        62
                    })
                    .to_le_bytes(),
                );
            } else if target.target.contains("apple") {
                bytes[..4].copy_from_slice(&[0xcf, 0xfa, 0xed, 0xfe]);
                let cpu = if target.target.starts_with("aarch64") {
                    crate::package::macho::CPU_ARM64
                } else {
                    crate::package::macho::CPU_X86_64
                };
                bytes[4..8].copy_from_slice(&cpu.to_le_bytes());
            } else {
                bytes[..2].copy_from_slice(b"MZ");
                bytes[60..64].copy_from_slice(&64_u32.to_le_bytes());
                bytes[64..68].copy_from_slice(b"PE\0\0");
                let machine: u16 = if target.target.starts_with("aarch64") {
                    0xaa64
                } else {
                    0x8664
                };
                bytes[68..70].copy_from_slice(&machine.to_le_bytes());
            }
            swap_architecture(&mut bytes, &target.target)?;
            fs::write(&path, &bytes)?;
            let error = crate::package::verify_binary(&path, &target.target)
                .expect_err("a foreign executable passed");
            assert!(error.to_string().contains("is not a"), "{error}");
        }
        // The universal executable comes out with one architecture.
        let path = directory.0.join("universal");
        let mut bytes = crate::package::macho::fixtures::universal(&[
            crate::package::macho::fixtures::signed(0x0100_0007, b"intel", b"signature"),
            crate::package::macho::fixtures::signed(0x0100_000c, b"arm", b"signature"),
        ]);
        fs::write(&path, &bytes)?;
        crate::package::verify_binary(&path, super::super::UNIVERSAL)?;
        swap_architecture(&mut bytes, super::super::UNIVERSAL)?;
        fs::write(&path, &bytes)?;
        let error = crate::package::verify_binary(&path, super::super::UNIVERSAL)
            .expect_err("one architecture passed as both")
            .to_string();
        assert!(
            error.contains("is not a universal-apple-darwin executable"),
            "{error}"
        );
        Ok(())
    }

    #[test]
    fn a_missing_component_names_its_purpose_and_the_rebuild() -> Result<()> {
        let manifest = super::super::Manifest::load(&crate::workspace_root()?)?;
        let directory = Directory::new()?;
        for target in manifest.targets.iter().chain([&manifest.universal]) {
            for relative in components(target) {
                let error = check_component(&directory.0, target, &relative)
                    .expect_err("a missing component passed")
                    .to_string();
                assert!(
                    error.contains(&format!(
                        "the bundle lacks {relative}, {}",
                        purpose(&relative)
                    )),
                    "{error}"
                );
                assert!(error.contains("rebuild the bundle"), "{error}");
            }
            assert!(
                components(target).len() >= 3,
                "{} ships nothing beside its executables",
                target.target
            );
        }
        Ok(())
    }
}
