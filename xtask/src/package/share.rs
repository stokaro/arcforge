//! The Share extension inside the direct-download macOS bundles (#645).
//!
//! `ArcForge.app/Contents/PlugIns/ArcForgeShare.appex` holds the
//! `arcforge-share` executable of `arcforge-share-macos`. Share → ArcForge,
//! in Finder and other apps, hands the shared files to ArcForge's New
//! Archive service. See docs/decisions/share-extension.md.
//!
//! The sandboxed variants have none: the App Store edition's extension
//! needs that edition's signing to be checked, which waits for #640.

use std::fs;
use std::path::Path;

use super::quicklook::Sdk;
use crate::Result;
use crate::variant::Variant;

pub(crate) const PACKAGE: &str = "arcforge-share-macos";
pub(crate) const EXECUTABLE: &str = "arcforge-share";
pub(crate) const APPEX: &str = "ArcForge.app/Contents/PlugIns/ArcForgeShare.appex";
pub(crate) const BUNDLE_ID: &str = "com.stokaro.arcforge.share";
pub(crate) const PRINCIPAL_CLASS: &str = "ArcForgeShareViewController";
/// The committed entitlements, which the signed extension carries exactly.
pub(crate) const ENTITLEMENTS: &str =
    include_str!("../../../crates/share-macos/ArcForgeShare.entitlements");

/// The extension is offered for shared files and folders: items with a
/// file URL. A web link or text alone does not offer it.
pub(crate) const ACTIVATION_RULE: &str = "SUBQUERY(extensionItems, $extensionItem, SUBQUERY($extensionItem.attachments, $attachment, ANY $attachment.registeredTypeIdentifiers UTI-CONFORMS-TO \"public.file-url\").@count >= 1).@count >= 1";

/// The files the extension adds to a bundle.
pub(crate) fn bundle_files(variant: Variant) -> Vec<String> {
    if !variant.has_share_extension() {
        return Vec::new();
    }
    vec![
        format!("{APPEX}/Contents/Info.plist"),
        format!("{APPEX}/Contents/MacOS/{EXECUTABLE}"),
        format!("{APPEX}/Contents/_CodeSignature/CodeResources"),
    ]
}

/// The extension's Info.plist. The Share menu shows its display name with
/// the app's icon.
pub(crate) fn info_plist(sdk: &Sdk, minimum: &str) -> String {
    let version = crate::release::VERSION;
    let numeric_version = version
        .split_once('-')
        .map_or(version, |(number, _)| number);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>CFBundleDevelopmentRegion</key><string>en</string>\n<key>CFBundleDisplayName</key><string>ArcForge</string>\n<key>CFBundleExecutable</key><string>{EXECUTABLE}</string>\n<key>CFBundleIdentifier</key><string>{BUNDLE_ID}</string>\n<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>\n<key>CFBundleName</key><string>ArcForgeShare</string>\n<key>CFBundlePackageType</key><string>XPC!</string>\n<key>CFBundleShortVersionString</key><string>{numeric_version}</string>\n<key>CFBundleSupportedPlatforms</key><array><string>MacOSX</string></array>\n<key>CFBundleVersion</key><string>{numeric_version}</string>\n<key>DTSDKBuild</key><string>{sdk_build}</string>\n<key>DTSDKName</key><string>macosx{sdk_version}</string>\n<key>LSMinimumSystemVersion</key><string>{minimum}</string>\n<key>NSExtension</key><dict>\n<key>NSExtensionAttributes</key><dict>\n<key>NSExtensionActivationRule</key><string>{ACTIVATION_RULE}</string>\n</dict>\n<key>NSExtensionPointIdentifier</key><string>com.apple.share-services</string>\n<key>NSExtensionPrincipalClass</key><string>{PRINCIPAL_CLASS}</string>\n</dict>\n</dict></plist>\n",
        sdk_build = sdk.build,
        sdk_version = sdk.version,
    )
}

/// Place the extension executable and its Info.plist in the staged app.
pub(crate) fn stage(
    binary_dir: &Path,
    staging: &Path,
    target: &crate::release::Target,
) -> Result<()> {
    let source = binary_dir.join(EXECUTABLE);
    crate::package::verify_packaged_binary(&source, target)?;
    let contents = staging.join(APPEX).join("Contents");
    fs::create_dir_all(contents.join("MacOS"))?;
    fs::copy(&source, contents.join("MacOS").join(EXECUTABLE))?;
    fs::write(
        contents.join("Info.plist"),
        info_plist(&Sdk::current()?, target.minimum_macos()?),
    )?;
    Ok(())
}

/// Check the delivered extension: its Info.plist and architecture. This
/// runs on any host; the signature check needs macOS.
pub(crate) fn inspect(directory: &Path, target: &crate::release::Target) -> Result<()> {
    let contents = directory.join(APPEX).join("Contents");
    let plist = contents.join("Info.plist");
    let text =
        fs::read_to_string(&plist).map_err(|error| format!("{}: {error}", plist.display()))?;
    let Some(sdk) = Sdk::from_plist(&text) else {
        return Err("Share extension Info.plist does not record its macOS SDK".into());
    };
    if text != info_plist(&sdk, target.minimum_macos()?) {
        return Err("Share extension Info.plist differs from the package contract".into());
    }
    crate::package::verify_packaged_binary(&contents.join("MacOS").join(EXECUTABLE), target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_direct_download_variants_carry_the_extension() {
        for variant in [Variant::Full, Variant::Free] {
            assert_eq!(bundle_files(variant).len(), 3, "{}", variant.name());
        }
        for variant in [Variant::AppStore, Variant::UnpackerFree] {
            assert!(bundle_files(variant).is_empty(), "{}", variant.name());
        }
    }

    #[test]
    fn the_info_plist_offers_the_extension_for_files_only() {
        let sdk = Sdk {
            version: "26.2".into(),
            build: "25C57".into(),
        };
        let plist = info_plist(&sdk, "11.0");
        assert!(plist.contains(
            "<key>NSExtensionPointIdentifier</key><string>com.apple.share-services</string>"
        ));
        assert!(plist.contains(&format!(
            "<key>NSExtensionPrincipalClass</key><string>{PRINCIPAL_CLASS}</string>"
        )));
        assert!(plist.contains("UTI-CONFORMS-TO \"public.file-url\""));
        assert_eq!(Sdk::from_plist(&plist), Some(sdk));
        // The principal class is the one the extension defines.
        let source = include_str!("../../../crates/share-macos/src/macos.rs");
        assert!(source.contains(&format!("#[name = \"{PRINCIPAL_CLASS}\"]")));
        // The extension calls the service the app declares.
        let library = include_str!("../../../crates/share-macos/src/lib.rs");
        assert!(library.contains("pub const SERVICE: &str = \"Compress with ArcForge\";"));
        assert!(
            crate::package::macos_bundle_info_plist(Variant::Full, "11.0")
                .contains("<string>Compress with ArcForge</string>")
        );
    }

    /// launchd starts the extension only if its executable may be run; the
    /// ZIP and the DMG take each file's mode from `mode`.
    #[test]
    fn the_executable_is_packaged_executable() {
        let executable = Path::new(APPEX).join("Contents/MacOS").join(EXECUTABLE);
        assert_eq!(crate::package::mode(&executable), 0o755);
        assert_eq!(
            crate::package::mode(&Path::new(APPEX).join("Contents/Info.plist")),
            0o644
        );
    }

    #[test]
    fn the_extension_is_sandboxed() {
        let compact: String = ENTITLEMENTS.split_whitespace().collect();
        assert!(compact.contains("<key>com.apple.security.app-sandbox</key><true/>"));
    }
}
