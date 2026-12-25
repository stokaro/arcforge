//! The native preview extensions a bundle carries, each identified as a
//! component of its own (#98).
//!
//! `verify-package` writes one record per extension into the native
//! evidence, and `verify-dmg` checks the image's copy the same way; the
//! release gate computes the records again from the delivered archive on
//! any host and requires the evidence to name exactly those. A record
//! says what the extension is (identifier, version, architecture, minimum
//! system, executable digest, declared types), where its notices are, how
//! it is signed, and which evidence classes the package checks cover. A
//! package check never activates an extension: activation is the native
//! lifecycle check's evidence (`scripts/check_macos_quicklook_lifecycle.py`),
//! which covers the ad hoc signed bundle only.
//!
//! The record does not depend on the edition. The free GitHub build is
//! signed ad hoc; the paid direct download carries the Developer ID
//! signature and notarization (#61); the Mac App Store edition (#635) keeps
//! the same extension identifier rule (the app's identifier plus
//! `.quicklook`) and adds the store's signature. Activation of the two
//! signed editions is recorded as not verified until their own checks run.
//!
//! macOS has the Quick Look extension and Windows the Explorer preview
//! handler. A Windows ZIP carries the handler unregistered; its installer
//! registers it, which the MSI lifecycle check
//! (`scripts/check_windows_msi.ps1`) covers.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use super::Target;
use super::macos_signing;
use super::unpack::{read_small, regular_file};
use crate::Result;
use crate::package::macho::{self, MachO};
use crate::package::{explorer_preview, quicklook};

/// The component name of the macOS Quick Look preview extension.
pub(crate) const QUICK_LOOK: &str = "quicklook-preview-extension";
/// The component name of the Windows Explorer preview handler.
pub(crate) const EXPLORER: &str = "explorer-preview-handler";
/// The app's notices, which also cover the extension inside it.
const NOTICES: [&str; 5] = [
    "LICENSE",
    "NOTICE",
    "THIRD_PARTY_NOTICES.md",
    "licenses",
    crate::licensing::POLYFORM_STRICT_TEXT,
];
/// The license of both extensions' own code; they contain MIT code of ArcForge
/// too.
pub(crate) const LICENSE: &str = crate::licensing::POLYFORM_STRICT;
/// The release the installer's launch condition asks for.
const MINIMUM_WINDOWS: &str = "10.0.17763";
const APP_PLIST: &str = "ArcForge.app/Contents/Info.plist";
const RESOURCES: &str = "ArcForge.app/Contents/Resources";

/// The records of the preview extensions in an unpacked bundle (or an
/// attached image), after checking each against the bundle: none for a
/// target without one, or for ArcForge Unpacker Free.
pub(crate) fn records(directory: &Path, target: &Target) -> Result<Vec<Value>> {
    if target.minimum_macos.is_some() && target.variant.has_quick_look_extension() {
        return Ok(vec![quick_look(directory, target)?]);
    }
    if target.target.contains("windows") {
        return Ok(vec![explorer(directory, target)?]);
    }
    Ok(Vec::new())
}

/// The release gate's check: the native evidence names exactly the records
/// computed again from the delivered bundle. Evidence of a target without
/// an extension carries none.
pub(crate) fn validate(evidence: &Value, directory: &Path, target: &Target) -> Result<()> {
    let expected = records(directory, target)?;
    let recorded = evidence.get("preview_extensions");
    let matches = match recorded {
        None => expected.is_empty(),
        Some(recorded) => !expected.is_empty() && *recorded == json!(expected),
    };
    if matches {
        Ok(())
    } else {
        Err(format!(
            "stale/mismatched preview extension evidence for {}",
            target.target
        )
        .into())
    }
}

/// The Quick Look extension: its Info.plist agrees with the app's on the
/// version and the minimum macOS, its executable holds code for exactly the
/// target's architectures, each built for that minimum, and the app carries
/// the notices.
fn quick_look(directory: &Path, target: &Target) -> Result<Value> {
    let minimum = target.minimum_macos()?;
    let app = read_plist(&directory.join(APP_PLIST))?;
    let appex = directory.join(quicklook::APPEX);
    let plist = read_plist(&appex.join("Contents/Info.plist"))?;
    let identifier = plist_string(&plist, "CFBundleIdentifier")?;
    let app_identifier = plist_string(&app, "CFBundleIdentifier")?;
    // Every edition: the app's identifier plus `.quicklook`, which pkd and
    // the user's election are keyed by.
    if identifier != format!("{app_identifier}.quicklook") || identifier != quicklook::BUNDLE_ID {
        return Err(format!(
            "the Quick Look extension is {identifier}, not {} inside {app_identifier}",
            quicklook::BUNDLE_ID
        )
        .into());
    }
    if plist_string(&plist, "NSExtensionPointIdentifier")? != "com.apple.quicklook.preview"
        || plist_string(&plist, "CFBundlePackageType")? != "XPC!"
    {
        return Err("the Quick Look extension is not a Quick Look preview extension".into());
    }
    let version = plist_string(&plist, "CFBundleShortVersionString")?;
    let build = plist_string(&plist, "CFBundleVersion")?;
    let app_version = plist_string(&app, "CFBundleShortVersionString")?;
    let app_build = plist_string(&app, "CFBundleVersion")?;
    if (&version, &build) != (&app_version, &app_build) {
        return Err(format!(
            "the Quick Look extension is version {version} ({build}), the app {app_version} ({app_build})"
        )
        .into());
    }
    let declared_minimum = plist_string(&plist, "LSMinimumSystemVersion")?;
    let app_minimum = plist_string(&app, "LSMinimumSystemVersion")?;
    if declared_minimum != minimum || app_minimum != minimum {
        return Err(format!(
            "the Quick Look extension requires macOS {declared_minimum} and the app {app_minimum}; the package publishes {minimum}"
        )
        .into());
    }

    let relative = format!(
        "{}/Contents/MacOS/{}",
        quicklook::APPEX,
        quicklook::EXECUTABLE
    );
    let executable = directory.join(&relative);
    regular_file(&executable)?;
    let images = MachO::read_all(&executable)?;
    let architectures = images
        .iter()
        .map(|(slice, _)| macho::architecture(slice.cpu).map(|(architecture, _)| architecture))
        .collect::<Result<Vec<_>>>()
        .map_err(|error| format!("the Quick Look extension: {error}"))?;
    let expected = target
        .evidence_hosts()
        .into_iter()
        .map(architecture_of)
        .collect::<Result<Vec<_>>>()?;
    let sorted = |names: &[&str]| {
        let mut names: Vec<_> = names.iter().map(|&name| name.to_owned()).collect();
        names.sort_unstable();
        names.join(" and ")
    };
    if sorted(&architectures) != sorted(&expected) {
        return Err(format!(
            "the Quick Look extension is built for {}, the package for {}",
            sorted(&architectures),
            sorted(&expected)
        )
        .into());
    }
    for (_, image) in &images {
        let built_for = image
            .minimum
            .map(|version| version.to_string())
            .ok_or("the Quick Look extension records no deployment target")?;
        if built_for != minimum {
            return Err(format!(
                "the Quick Look extension runs on macOS {built_for} and later; the package publishes {minimum}"
            )
            .into());
        }
    }

    let notices = notices(directory, &format!("{RESOURCES}/"))?;
    let signature = if directory.join(macos_signing::REPORT).try_exists()? {
        "developer-id"
    } else {
        "ad-hoc"
    };
    Ok(json!({
        "component": QUICK_LOOK,
        "platform": "macos",
        "extension_point": "com.apple.quicklook.preview",
        "path": quicklook::APPEX,
        "executable": relative,
        "identifier": identifier,
        "version": version,
        "build": build,
        "architecture": architecture_of(&target.target)?,
        "minimum_os": minimum,
        "executable_sha256": crate::package::hash_file(&executable)?,
        "declared_types": quicklook::preview_types(),
        "license": LICENSE,
        "notices": notices,
        "signature": signature,
        "evidence_classes": {
            "declaration": "verified",
            "build": "verified",
            "activation": {
                "ad-hoc": "native lifecycle check",
                "developer-id": "unverified",
                "app-store": "unverified",
            },
        },
    }))
}

/// The Explorer preview handler: a complete DLL of the target's
/// architecture with the COM entry points Explorer's preview host calls.
/// The DLL carries no version resource: its version is the bundle's, whose
/// build record names the source commit. The extensions it previews are
/// those of the formats the bundle's CLI lists, so the record names none.
fn explorer(directory: &Path, target: &Target) -> Result<Value> {
    let library = target
        .libraries()
        .iter()
        .find(|library| library.file == explorer_preview::LIBRARY)
        .ok_or("the Windows bundle has no preview handler")?;
    let executable = directory.join(library.file);
    regular_file(&executable)?;
    crate::package::verify_library(&executable, &target.target, library.exports)?;
    Ok(json!({
        "component": EXPLORER,
        "platform": "windows",
        "extension_point": explorer_preview::EXTENSION_POINT,
        "path": library.file,
        "executable": library.file,
        "identifier": explorer_preview::CLASS_ID,
        "version": super::VERSION,
        "architecture": architecture_of(&target.target)?,
        "minimum_os": MINIMUM_WINDOWS,
        "executable_sha256": crate::package::hash_file(&executable)?,
        "license": LICENSE,
        "notices": notices(directory, "")?,
        "signature": "none",
        "evidence_classes": {
            "declaration": "verified",
            "build": "verified",
            "activation": {
                "unsigned-installer": "native lifecycle check",
                "authenticode": "unverified",
            },
        },
    }))
}

fn architecture_of(target: &str) -> Result<&str> {
    Ok(target
        .split_once('-')
        .map(|(architecture, _)| architecture)
        .ok_or("invalid target")?)
}

/// The notices below `prefix`, after checking that each is there.
fn notices(directory: &Path, prefix: &str) -> Result<Vec<String>> {
    NOTICES
        .into_iter()
        .map(|name| {
            let relative = format!("{prefix}{name}");
            let path = directory.join(&relative);
            let present = if name == "licenses" {
                fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_dir())
            } else {
                regular_file(&path).is_ok()
            };
            if present {
                Ok(relative)
            } else {
                Err(format!("the package does not carry {relative}").into())
            }
        })
        .collect()
}

fn read_plist(path: &Path) -> Result<String> {
    Ok(String::from_utf8(read_small(path, 256 * 1024)?)
        .map_err(|_| format!("{} is not UTF-8", path.display()))?)
}

/// The string value of a key that occurs once in a packager-written XML
/// property list.
fn plist_string(plist: &str, key: &str) -> Result<String> {
    let marker = format!("<key>{key}</key>");
    if plist.matches(&marker).count() != 1 {
        return Err(format!("the Info.plist must name {key} once").into());
    }
    let after = plist
        .split_once(&marker)
        .map(|(_, after)| after.trim_start())
        .unwrap_or_default();
    after
        .strip_prefix("<string>")
        .and_then(|rest| rest.split_once("</string>"))
        .map(|(value, _)| value.to_owned())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{key} in the Info.plist is not a string").into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::release::unpack::Directory;

    fn sdk() -> quicklook::Sdk {
        quicklook::Sdk {
            version: "26.2".into(),
            build: "25C57".into(),
        }
    }

    /// A thin 64-bit Mach-O header with one LC_BUILD_VERSION command.
    fn executable(cpu: u32, minimum: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        for word in [0xfeed_facf_u32, cpu, 0, 2, 1, 24, 0, 0] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        for word in [0x32_u32, 24, 1, minimum, 0x001a_0200, 0] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes
    }

    fn bundle(target: &Target) -> Result<Directory> {
        let directory = Directory::new()?;
        let root = &directory.0;
        let resources = root.join(RESOURCES);
        fs::create_dir_all(resources.join("licenses"))?;
        for name in [
            "LICENSE",
            "NOTICE",
            "THIRD_PARTY_NOTICES.md",
            crate::licensing::POLYFORM_STRICT_TEXT,
        ] {
            fs::write(resources.join(name), "notice")?;
        }
        let minimum = target.minimum_macos()?;
        fs::write(
            root.join(APP_PLIST),
            crate::package::macos_bundle_info_plist(target.variant, minimum),
        )?;
        let contents = root.join(quicklook::APPEX).join("Contents");
        fs::create_dir_all(contents.join("MacOS"))?;
        fs::write(
            contents.join("Info.plist"),
            quicklook::info_plist(&sdk(), minimum),
        )?;
        let image = |cpu| executable(cpu, 0x000b_0000);
        let bytes = if target.is_universal() {
            macho::fixtures::universal(&[image(macho::CPU_X86_64), image(macho::CPU_ARM64)])
        } else if target.target.starts_with("aarch64") {
            image(macho::CPU_ARM64)
        } else {
            image(macho::CPU_X86_64)
        };
        fs::write(contents.join("MacOS").join(quicklook::EXECUTABLE), bytes)?;
        Ok(directory)
    }

    fn manifest() -> Result<super::super::Manifest> {
        super::super::Manifest::load(&crate::workspace_root()?)
    }

    #[test]
    fn each_mac_target_records_its_extension_as_a_component() -> Result<()> {
        let manifest = manifest()?;
        for (name, architecture) in [
            ("aarch64-apple-darwin", "aarch64"),
            ("x86_64-apple-darwin", "x86_64"),
            ("universal-apple-darwin", "universal"),
        ] {
            let target = manifest.target(name)?;
            let directory = bundle(target)?;
            let records = records(&directory.0, target)?;
            assert_eq!(records.len(), 1);
            let record = &records[0];
            assert_eq!(record["component"], QUICK_LOOK);
            assert_eq!(record["identifier"], "com.stokaro.arcforge.quicklook");
            assert_eq!(record["architecture"], architecture);
            assert_eq!(record["minimum_os"], "11.0");
            let numeric = super::super::VERSION
                .split_once('-')
                .map_or(super::super::VERSION, |(number, _)| number);
            assert_eq!(record["version"], numeric);
            assert_eq!(record["build"], numeric);
            assert_eq!(record["signature"], "ad-hoc");
            assert_eq!(record["notices"].as_array().map(Vec::len), Some(5));
            assert_eq!(record["license"], "LicenseRef-PolyForm-Strict-1.0.0");
            for edition in ["developer-id", "app-store"] {
                assert_eq!(
                    record["evidence_classes"]["activation"][edition],
                    "unverified"
                );
            }
            assert_eq!(record["executable_sha256"].as_str().map(str::len), Some(64));
            // The evidence must name exactly that record.
            validate(
                &json!({"preview_extensions": records}),
                &directory.0,
                target,
            )?;
            assert!(validate(&json!({}), &directory.0, target).is_err());
            let mut stale = record.clone();
            stale["executable_sha256"] = json!("0".repeat(64));
            assert!(
                validate(
                    &json!({"preview_extensions": [stale]}),
                    &directory.0,
                    target
                )
                .is_err()
            );
        }
        // Linux has none, and its evidence names none.
        let linux = manifest.target("x86_64-unknown-linux-gnu")?;
        assert!(records(Path::new("/nonexistent"), linux)?.is_empty());
        validate(&json!({}), Path::new("/nonexistent"), linux)?;
        assert!(
            validate(
                &json!({"preview_extensions": []}),
                Path::new("/nonexistent"),
                linux
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn each_windows_target_records_its_preview_handler() -> Result<()> {
        let manifest = manifest()?;
        for (name, arm) in [
            ("aarch64-pc-windows-msvc", true),
            ("x86_64-pc-windows-msvc", false),
        ] {
            let target = manifest.target(name)?;
            let directory = Directory::new()?;
            fs::create_dir_all(directory.0.join("licenses"))?;
            for notice in [
                "LICENSE",
                "NOTICE",
                "THIRD_PARTY_NOTICES.md",
                crate::licensing::POLYFORM_STRICT_TEXT,
            ] {
                fs::write(directory.0.join(notice), "notice")?;
            }
            let library = &target.libraries()[0];
            let path = directory.0.join(library.file);
            let dll = |arm| crate::package::library_fixture(arm, library.exports, true);
            fs::write(&path, dll(arm))?;
            let records = records(&directory.0, target)?;
            assert_eq!(records.len(), 1);
            let record = &records[0];
            assert_eq!(record["component"], EXPLORER);
            assert_eq!(record["path"], "arcforge_preview.dll");
            assert_eq!(
                record["identifier"],
                "{204aa67f-c8c6-40db-b501-418ea1aa8498}"
            );
            let architecture = if arm { "aarch64" } else { "x86_64" };
            assert_eq!(record["architecture"], architecture);
            assert_eq!(record["signature"], "none");
            assert_eq!(
                record["evidence_classes"]["activation"]["authenticode"],
                "unverified"
            );
            validate(
                &json!({"preview_extensions": records}),
                &directory.0,
                target,
            )?;
            assert!(validate(&json!({}), &directory.0, target).is_err());

            // The other architecture, a missing notice, no DLL.
            fs::write(&path, dll(!arm))?;
            assert!(super::records(&directory.0, target).is_err());
            fs::write(&path, dll(arm))?;
            fs::remove_file(directory.0.join("NOTICE"))?;
            let error = super::records(&directory.0, target)
                .unwrap_err()
                .to_string();
            assert!(error.contains("NOTICE"), "{error}");
            fs::write(directory.0.join("NOTICE"), "notice")?;
            fs::remove_file(&path)?;
            assert!(super::records(&directory.0, target).is_err());
        }
        // The installer asks for the release the record names.
        let package =
            fs::read_to_string(crate::workspace_root()?.join(crate::package::msi::SOURCE))?;
        let build = MINIMUM_WINDOWS.rsplit('.').next().unwrap_or_default();
        assert!(package.contains(&format!("WINDOWSBUILDNUMBER &gt;= {build}")));
        Ok(())
    }

    #[test]
    fn the_extension_must_match_the_app_and_the_architecture() -> Result<()> {
        let manifest = manifest()?;
        let target = manifest.target("aarch64-apple-darwin")?;
        let contents = |directory: &Directory| directory.0.join(quicklook::APPEX).join("Contents");

        // Another version than the app's.
        let directory = bundle(target)?;
        let plist = contents(&directory).join("Info.plist");
        let text = fs::read_to_string(&plist)?;
        let numeric = super::super::VERSION
            .split_once('-')
            .map_or(super::super::VERSION, |(number, _)| number);
        fs::write(
            &plist,
            text.replace(
                &format!("<key>CFBundleVersion</key><string>{numeric}</string>"),
                "<key>CFBundleVersion</key><string>0.0.1</string>",
            ),
        )?;
        let error = records(&directory.0, target).unwrap_err().to_string();
        assert!(error.contains("the app"), "{error}");

        // The other architecture, and a universal file.
        let directory = bundle(target)?;
        let binary = contents(&directory)
            .join("MacOS")
            .join(quicklook::EXECUTABLE);
        fs::write(&binary, executable(macho::CPU_X86_64, 0x000b_0000))?;
        let error = records(&directory.0, target).unwrap_err().to_string();
        assert!(error.contains("built for x86_64"), "{error}");
        fs::write(&binary, [0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 2])?;
        assert!(records(&directory.0, target).is_err());

        // A deployment target that is not the published minimum.
        fs::write(&binary, executable(macho::CPU_ARM64, 0x000c_0000))?;
        let error = records(&directory.0, target).unwrap_err().to_string();
        assert!(error.contains("macOS 12.0 and later"), "{error}");

        // In the universal bundle, each architecture counts.
        let universal = manifest.target("universal-apple-darwin")?;
        let intel = executable(macho::CPU_X86_64, 0x000b_0000);
        let newer = executable(macho::CPU_ARM64, 0x000c_0000);
        fs::write(&binary, &intel)?;
        let error = records(&directory.0, universal).unwrap_err().to_string();
        assert!(error.contains("for aarch64 and x86_64"), "{error}");
        fs::write(&binary, macho::fixtures::universal(&[intel, newer]))?;
        let error = records(&directory.0, universal).unwrap_err().to_string();
        assert!(error.contains("macOS 12.0 and later"), "{error}");

        // An extension of another app, and missing notices.
        let directory = bundle(target)?;
        let plist = contents(&directory).join("Info.plist");
        let text = fs::read_to_string(&plist)?;
        fs::write(
            &plist,
            text.replace("com.stokaro.arcforge.quicklook", "com.example.quicklook"),
        )?;
        assert!(records(&directory.0, target).is_err());
        let directory = bundle(target)?;
        fs::remove_file(directory.0.join(RESOURCES).join("NOTICE"))?;
        let error = records(&directory.0, target).unwrap_err().to_string();
        assert!(error.contains("NOTICE"), "{error}");
        Ok(())
    }

    #[test]
    fn a_signed_bundle_says_so_and_the_license_is_the_crate_s() -> Result<()> {
        let manifest = manifest()?;
        let target = manifest.target("x86_64-apple-darwin")?;
        let directory = bundle(target)?;
        fs::write(directory.0.join(macos_signing::REPORT), "{}")?;
        assert_eq!(
            records(&directory.0, target)?[0]["signature"],
            "developer-id"
        );
        let cargo =
            fs::read_to_string(crate::workspace_root()?.join("crates/quicklook-macos/Cargo.toml"))?;
        assert!(cargo.contains(&format!("license = \"{LICENSE}\"")));
        Ok(())
    }

    #[test]
    fn plist_strings_are_read_once_and_exactly() {
        let plist = "<key>A</key><string>one</string>\n<key>B</key>\n  <string>two</string><key>C</key><true/>";
        assert_eq!(plist_string(plist, "A").unwrap(), "one");
        assert_eq!(plist_string(plist, "B").unwrap(), "two");
        assert!(plist_string(plist, "C").is_err());
        assert!(plist_string(plist, "D").is_err());
        assert!(plist_string(&format!("{plist}{plist}"), "A").is_err());
        assert!(plist_string("<key>A</key><string></string>", "A").is_err());
    }
}
