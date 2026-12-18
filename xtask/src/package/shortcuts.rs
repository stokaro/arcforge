//! The Shortcuts actions inside the direct-download macOS bundles (#73).
//!
//! `ArcForge.app/Contents/Extensions/ArcForgeShortcuts.appex` is an App
//! Intents extension: the Swift files of `crates/shortcuts-macos/swift`,
//! compiled with the Xcode toolchain and linked with the crate's static
//! library, and the `Metadata.appintents` that Apple's
//! `appintentsmetadataprocessor` writes from them. Shortcuts reads the
//! actions from that metadata. See docs/decisions/shortcuts.md.
//!
//! The sandboxed variants have none: the App Store edition's extension
//! needs that edition's signing to be checked, which waits for #640, and
//! ArcForge Unpacker Free creates nothing.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::quicklook::Sdk;
use crate::Result;
use crate::variant::Variant;

pub(crate) const PACKAGE: &str = "arcforge-shortcuts-macos";
/// The static library Cargo builds.
pub(crate) const LIBRARY: &str = "libarcforge_shortcuts.a";
pub(crate) const EXECUTABLE: &str = "arcforge-shortcuts";
pub(crate) const APPEX: &str = "ArcForge.app/Contents/Extensions/ArcForgeShortcuts.appex";
pub(crate) const BUNDLE_ID: &str = "com.stokaro.arcforge.shortcuts";
const MODULE: &str = "ArcForgeShortcuts";
/// The oldest macOS the actions run on. App Intents extensions and the
/// file parameters the actions use need macOS 15; the app itself keeps its
/// own, lower minimum, and on older systems it has no actions.
pub(crate) const MINIMUM_MACOS: &str = "15.0";
/// The committed entitlements, which the signed extension carries exactly.
pub(crate) const ENTITLEMENTS: &str =
    include_str!("../../../crates/shortcuts-macos/ArcForgeShortcuts.entitlements");
const SOURCE_DIRECTORY: &str = "crates/shortcuts-macos/swift";
const SOURCES: [&str; 3] = ["Extension.swift", "Intents.swift", "Runner.swift"];
const HEADER: &str = "crates/shortcuts-macos/include/arcforge_shortcuts.h";
/// What the static library needs beside it, as
/// `rustc --print native-static-libs` lists it; the Swift driver adds
/// libSystem.
const NATIVE_LIBRARIES: [&str; 8] = [
    "-framework",
    "Security",
    "-framework",
    "CoreFoundation",
    "-framework",
    "Foundation",
    "-lobjc",
    "-liconv",
];
/// The protocols whose conformances the compiler records as constant
/// values, for the metadata processor: the list Xcode passes.
const PROTOCOLS: [&str; 18] = [
    "AnyResolverProviding",
    "AppEntity",
    "AppEnum",
    "AppExtension",
    "AppIntent",
    "AppIntentsPackage",
    "AppShortcutProviding",
    "AppShortcutsProvider",
    "AppUnionValue",
    "DynamicOptionsProvider",
    "EntityQuery",
    "ExtensionPointDefining",
    "IntentValueQuery",
    "Resolver",
    "TransientEntity",
    "_AssistantIntentsProvider",
    "_GenerativeFunctionExtractable",
    "_IntentValueRepresentable",
];
const METADATA: &str = "Metadata.appintents";
pub(crate) const METADATA_FILES: [&str; 2] = ["extract.actionsdata", "version.json"];

/// The files the extension adds to a bundle.
pub(crate) fn bundle_files(variant: Variant) -> Vec<String> {
    if !variant.has_shortcuts_extension() {
        return Vec::new();
    }
    let mut files = vec![
        format!("{APPEX}/Contents/Info.plist"),
        format!("{APPEX}/Contents/MacOS/{EXECUTABLE}"),
        format!("{APPEX}/Contents/_CodeSignature/CodeResources"),
    ];
    files.extend(
        METADATA_FILES
            .iter()
            .map(|file| format!("{APPEX}/Contents/Resources/{METADATA}/{file}")),
    );
    files
}

/// The extension's Info.plist. The extension point is the one of App
/// Intents; Shortcuts lists the actions under the app's name.
pub(crate) fn info_plist(sdk: &Sdk) -> String {
    let version = crate::release::VERSION;
    let numeric_version = version
        .split_once('-')
        .map_or(version, |(number, _)| number);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>CFBundleDevelopmentRegion</key><string>en</string>\n<key>CFBundleDisplayName</key><string>ArcForge</string>\n<key>CFBundleExecutable</key><string>{EXECUTABLE}</string>\n<key>CFBundleIdentifier</key><string>{BUNDLE_ID}</string>\n<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>\n<key>CFBundleName</key><string>{MODULE}</string>\n<key>CFBundlePackageType</key><string>XPC!</string>\n<key>CFBundleShortVersionString</key><string>{numeric_version}</string>\n<key>CFBundleSupportedPlatforms</key><array><string>MacOSX</string></array>\n<key>CFBundleVersion</key><string>{numeric_version}</string>\n<key>DTSDKBuild</key><string>{sdk_build}</string>\n<key>DTSDKName</key><string>macosx{sdk_version}</string>\n<key>EXAppExtensionAttributes</key><dict>\n<key>EXExtensionPointIdentifier</key><string>com.apple.appintents-extension</string>\n</dict>\n<key>LSMinimumSystemVersion</key><string>{MINIMUM_MACOS}</string>\n</dict></plist>\n",
        sdk_build = sdk.build,
        sdk_version = sdk.version,
    )
}

/// The Swift target triple of a Rust target, such as
/// `arm64-apple-macosx15.0`.
fn swift_triple(target: &str) -> Result<String> {
    let cpu = match target.split('-').next() {
        Some("aarch64") => "arm64",
        Some("x86_64") => "x86_64",
        _ => {
            return Err(format!("the Shortcuts extension is built for macOS, not {target}").into());
        }
    };
    Ok(format!("{cpu}-apple-macosx{MINIMUM_MACOS}"))
}

/// The work folder of the Swift build beside Cargo's output.
fn work_directory(binary_dir: &Path) -> PathBuf {
    binary_dir.join("arcforge-shortcuts-swift")
}

/// Compile the Swift files, link them with the static library into the
/// extension's executable, and write the metadata, all in the work folder.
/// Swift and the metadata processor come from the selected Xcode
/// (`DEVELOPER_DIR` or `xcode-select`). Swift's hashing is made
/// deterministic, so the metadata is the same on every build and for both
/// architectures, as the universal bundle requires.
pub(crate) fn build(root: &Path, binary_dir: &Path, target: &str) -> Result<()> {
    let triple = swift_triple(target)?;
    let work = work_directory(binary_dir);
    if work.exists() {
        fs::remove_dir_all(&work)?;
    }
    fs::create_dir_all(&work)?;
    let sdk = xcrun(&["--sdk", "macosx", "--show-sdk-path"])?;
    let swiftc = xcrun(&["--find", "swiftc"])?;
    let toolchain = Path::new(&swiftc)
        .ancestors()
        .nth(3)
        .ok_or("swiftc is not inside a toolchain")?
        .to_owned();
    let sources: Vec<PathBuf> = SOURCES
        .iter()
        .map(|source| root.join(SOURCE_DIRECTORY).join(source))
        .collect();
    let protocols = work.join("protocols.json");
    fs::write(&protocols, serde_json::to_vec(&PROTOCOLS)?)?;
    let mut map = serde_json::Map::new();
    let mut objects = Vec::new();
    let mut constants = Vec::new();
    for source in &sources {
        let stem = source
            .file_stem()
            .and_then(|stem| stem.to_str())
            .ok_or("invalid Swift file name")?;
        let object = work.join(format!("{stem}.o"));
        let constant = work.join(format!("{stem}.swiftconstvalues"));
        map.insert(
            source.to_string_lossy().into_owned(),
            serde_json::json!({
                "object": object.to_string_lossy(),
                "const-values": constant.to_string_lossy(),
            }),
        );
        objects.push(object);
        constants.push(constant);
    }
    let output_map = work.join("output-file-map.json");
    fs::write(&output_map, serde_json::to_vec(&map)?)?;
    let mut compile = swift_command(&swiftc);
    compile
        .args(["-sdk", &sdk, "-target", &triple])
        .args(["-O", "-parse-as-library", "-module-name", MODULE])
        .args(["-application-extension", "-swift-version", "5"])
        .arg("-import-objc-header")
        .arg(root.join(HEADER))
        .arg("-file-prefix-map")
        .arg(format!("{}=.", root.display()))
        .args([
            "-emit-const-values",
            "-Xfrontend",
            "-const-gather-protocols-file",
        ])
        .arg("-Xfrontend")
        .arg(&protocols)
        .arg("-output-file-map")
        .arg(&output_map)
        .arg("-c")
        .args(&sources);
    crate::run(&mut compile)?;

    let mut link = swift_command(&swiftc);
    link.args(["-sdk", &sdk, "-target", &triple, "-application-extension"])
        .arg("-o")
        .arg(binary_dir.join(EXECUTABLE))
        .args(&objects)
        .arg(binary_dir.join(LIBRARY))
        .args(NATIVE_LIBRARIES)
        // An extension starts in NSExtensionMain, which runs the
        // AppIntentsExtension that Extension.swift declares.
        .args(["-Xlinker", "-application_extension", "-Xlinker", "-e"])
        .args(["-Xlinker", "_NSExtensionMain", "-Xlinker", "-dead_strip"]);
    crate::run(&mut link)?;

    let list = |name: &str, paths: &[PathBuf]| -> Result<PathBuf> {
        let file = work.join(name);
        let text: String = paths
            .iter()
            .map(|path| format!("{}\n", path.display()))
            .collect();
        fs::write(&file, text)?;
        Ok(file)
    };
    let source_list = list("sources.txt", &sources)?;
    let constant_list = list("constants.txt", &constants)?;
    let xcode = xcode_build()?;
    let mut metadata = Command::new("xcrun");
    metadata
        .env("SWIFT_DETERMINISTIC_HASHING", "1")
        .arg("appintentsmetadataprocessor")
        .arg("--output")
        .arg(&work)
        .arg("--toolchain-dir")
        .arg(&toolchain)
        .args(["--module-name", MODULE, "--sdk-root", &sdk])
        .args(["--xcode-version", &xcode, "--platform-family", "macOS"])
        .args([
            "--deployment-target",
            MINIMUM_MACOS,
            "--target-triple",
            &triple,
        ])
        .arg("--source-file-list")
        .arg(&source_list)
        .arg("--swift-const-vals-list")
        .arg(&constant_list)
        .arg("--force");
    crate::run(&mut metadata)?;
    for file in METADATA_FILES {
        let path = work.join(METADATA).join(file);
        if !path.is_file() {
            return Err(format!(
                "appintentsmetadataprocessor did not write {}",
                path.display()
            )
            .into());
        }
    }
    Ok(())
}

fn swift_command(swiftc: &str) -> Command {
    let mut command = Command::new(swiftc);
    command.env("SWIFT_DETERMINISTIC_HASHING", "1");
    command
}

fn xcrun(arguments: &[&str]) -> Result<String> {
    let output = Command::new("xcrun")
        .args(arguments)
        .output()
        .map_err(|error| format!("xcrun {}: {error}", arguments.join(" ")))?;
    if !output.status.success() {
        return Err(format!(
            "xcrun {} failed: {}",
            arguments.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// The build of the selected Xcode, such as `27B52`, which the metadata
/// records.
fn xcode_build() -> Result<String> {
    let output = Command::new("xcodebuild").arg("-version").output()?;
    if !output.status.success() {
        return Err(
            "xcodebuild -version failed; select Xcode with xcode-select or DEVELOPER_DIR".into(),
        );
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("Build version "))
        .map(|build| build.trim().to_owned())
        .filter(|build| !build.is_empty() && build.bytes().all(|byte| byte.is_ascii_alphanumeric()))
        .ok_or_else(|| "xcodebuild -version names no build".into())
}

/// Place the extension's executable, metadata and Info.plist in the staged
/// app.
pub(crate) fn stage(
    binary_dir: &Path,
    staging: &Path,
    target: &crate::release::Target,
) -> Result<()> {
    let source = binary_dir.join(EXECUTABLE);
    verify_executable(&source, target)?;
    let contents = staging.join(APPEX).join("Contents");
    fs::create_dir_all(contents.join("MacOS"))?;
    fs::copy(&source, contents.join("MacOS").join(EXECUTABLE))?;
    let metadata = contents.join("Resources").join(METADATA);
    fs::create_dir_all(&metadata)?;
    for file in METADATA_FILES {
        fs::copy(
            work_directory(binary_dir).join(METADATA).join(file),
            metadata.join(file),
        )?;
    }
    fs::write(contents.join("Info.plist"), info_plist(&Sdk::current()?))?;
    Ok(())
}

/// The checks of a packaged executable, held to the extension's own
/// minimum macOS instead of the app's.
fn verify_executable(path: &Path, target: &crate::release::Target) -> Result<()> {
    crate::package::verify_binary(path, &target.target)?;
    crate::package::verify_complete(path, &target.target)?;
    crate::package::verify_macos_executable(path, MINIMUM_MACOS, false)
}

/// Check the delivered extension: its Info.plist, executable and metadata.
/// This runs on any host; the signature check needs macOS.
pub(crate) fn inspect(directory: &Path, target: &crate::release::Target) -> Result<()> {
    let contents = directory.join(APPEX).join("Contents");
    let plist = contents.join("Info.plist");
    let text =
        fs::read_to_string(&plist).map_err(|error| format!("{}: {error}", plist.display()))?;
    let Some(sdk) = Sdk::from_plist(&text) else {
        return Err("Shortcuts extension Info.plist does not record its macOS SDK".into());
    };
    if text != info_plist(&sdk) {
        return Err("Shortcuts extension Info.plist differs from the package contract".into());
    }
    verify_executable(&contents.join("MacOS").join(EXECUTABLE), target)?;
    let actions = fs::read_to_string(
        contents
            .join("Resources")
            .join(METADATA)
            .join("extract.actionsdata"),
    )
    .map_err(|error| format!("{APPEX}: no App Intents metadata: {error}"))?;
    let actions: serde_json::Value = serde_json::from_str(&actions)
        .map_err(|error| format!("{APPEX}: the App Intents metadata is not JSON: {error}"))?;
    for action in ACTIONS {
        if actions["actions"].get(action).is_none() {
            return Err(format!("{APPEX}: the App Intents metadata has no {action}").into());
        }
    }
    Ok(())
}

/// The actions the metadata declares, by their Swift type names.
pub(crate) const ACTIONS: [&str; 3] = [
    "CreateArchiveIntent",
    "ExtractArchiveIntent",
    "TestArchiveIntent",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_direct_download_variants_carry_the_extension() {
        for variant in [Variant::Full, Variant::Free] {
            assert_eq!(bundle_files(variant).len(), 5, "{}", variant.name());
        }
        for variant in [Variant::AppStore, Variant::UnpackerFree] {
            assert!(bundle_files(variant).is_empty(), "{}", variant.name());
        }
    }

    #[test]
    fn the_info_plist_declares_an_app_intents_extension_for_macos_15() {
        let sdk = Sdk {
            version: "26.2".into(),
            build: "25C57".into(),
        };
        let plist = info_plist(&sdk);
        assert!(plist.contains(
            "<key>EXExtensionPointIdentifier</key><string>com.apple.appintents-extension</string>"
        ));
        assert!(plist.contains("<key>LSMinimumSystemVersion</key><string>15.0</string>"));
        assert!(plist.contains("<key>CFBundlePackageType</key><string>XPC!</string>"));
        assert_eq!(Sdk::from_plist(&plist), Some(sdk));
        // The bundle identifier is below the app's, as macOS requires.
        let app = Variant::Full.application().identifier;
        assert!(BUNDLE_ID.starts_with(&format!("{app}.")));
    }

    #[test]
    fn the_swift_files_declare_the_actions_and_call_the_header() {
        let intents = include_str!("../../../crates/shortcuts-macos/swift/Intents.swift");
        for action in ACTIONS {
            assert!(
                intents.contains(&format!("struct {action}: AppIntent")),
                "{action}"
            );
        }
        let header = include_str!("../../../crates/shortcuts-macos/include/arcforge_shortcuts.h");
        let runner = include_str!("../../../crates/shortcuts-macos/swift/Runner.swift");
        for function in [
            "arcforge_shortcuts_job_run",
            "arcforge_shortcuts_job_priority",
        ] {
            assert!(
                header.contains(function) && runner.contains(function),
                "{function}"
            );
        }
        for source in SOURCES {
            assert!(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("..")
                    .join(SOURCE_DIRECTORY)
                    .join(source)
                    .is_file(),
                "{source}"
            );
        }
    }

    #[test]
    fn the_triples_follow_the_rust_targets() -> Result<()> {
        assert_eq!(
            swift_triple("aarch64-apple-darwin")?,
            "arm64-apple-macosx15.0"
        );
        assert_eq!(
            swift_triple("x86_64-apple-darwin")?,
            "x86_64-apple-macosx15.0"
        );
        assert!(swift_triple("riscv64gc-unknown-linux-gnu").is_err());
        Ok(())
    }

    #[test]
    fn the_extension_is_sandboxed_and_reads_only_the_settings() {
        let compact: String = ENTITLEMENTS.split_whitespace().collect();
        assert!(compact.contains("<key>com.apple.security.app-sandbox</key><true/>"));
        assert!(
            compact.contains("<key>com.apple.security.files.user-selected.read-write</key><true/>")
        );
        // The settings folder, read-only; the space of its name is gone
        // from the compact form.
        assert!(compact.contains(
            "<key>com.apple.security.temporary-exception.files.home-relative-path.read-only</key><array><string>/Library/ApplicationSupport/ArcForge/</string></array>"
        ));
        assert!(ENTITLEMENTS.contains("<string>/Library/Application Support/ArcForge/</string>"));
        assert_eq!(compact.matches("<key>").count(), 3);
    }

    #[test]
    fn the_executable_is_packaged_executable() {
        let executable = Path::new(APPEX).join("Contents/MacOS").join(EXECUTABLE);
        assert_eq!(crate::package::mode(&executable), 0o755);
        assert_eq!(
            crate::package::mode(&Path::new(APPEX).join("Contents/Info.plist")),
            0o644
        );
    }
}
