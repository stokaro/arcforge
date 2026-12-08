//! The Quick Look preview extension inside the macOS application bundle.
//!
//! `ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex` holds the
//! `arcforge-quicklook-macos` executable. App extensions must be sandboxed,
//! and the sandbox entitlement lives in the code signature, so even the
//! development bundle is signed: ad hoc, inside out (the bundled CLI, then
//! the extension with its entitlements, then the application).

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::Result;

pub(crate) const PACKAGE: &str = "arcforge-quicklook-macos";
pub(crate) const EXECUTABLE: &str = "arcforge-quicklook";
pub(crate) const APPEX: &str = "ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex";
pub(crate) const BUNDLE_ID: &str = "com.stokaro.arcforge.quicklook";
pub(crate) const PRINCIPAL_CLASS: &str = "ArcForgeQuickLookPreviewController";
/// The app's minimum until #58 publishes one: the oldest macOS on Apple
/// silicon. See docs/decisions/native-preview-hosts.md.
pub(crate) const MINIMUM_SYSTEM: &str = "11.0";
pub(crate) const ENTITLEMENTS: &str = "crates/quicklook-macos/ArcForgeQuickLook.entitlements";
/// Every type of a format the core opens by path. The first eleven are
/// declared by macOS itself (checked with `mdls -name kMDItemContentType`
/// on macOS 27.2); the app imports the rest, see [`IMPORTED_TYPES`].
pub(crate) const CONTENT_TYPES: [&str; 18] = [
    "public.zip-archive",
    "com.pkware.zip-archive",
    "org.7-zip.7-zip-archive",
    "public.tar-archive",
    "org.gnu.gnu-zip-archive",
    "org.gnu.gnu-zip-tar-archive",
    "public.bzip2-archive",
    "public.tar-bzip2-archive",
    "org.tukaani.xz-archive",
    "org.tukaani.tar-xz-archive",
    "public.z-archive",
    "com.rarlab.rar-archive",
    "com.facebook.zst-archive",
    "com.facebook.tar-zst-archive",
    "com.google.br-archive",
    "org.nongnu.lzip-archive",
    "org.tukaani.lzma-archive",
    "net.zlib.zlib-archive",
];

/// Types macOS 27.2 does not declare: their extensions get a dynamic type,
/// which no Quick Look extension can name. The app imports them, so they
/// stay owned by their formats. RAR, Zstandard and Brotli use the
/// identifiers other archive apps import. Neither `.taz` nor `.tlz` is
/// declared: `.tar.Z` and `.tar.lz` take the type of their last suffix.
/// (identifier, description, extensions, MIME type)
pub(crate) const IMPORTED_TYPES: [(&str, &str, &[&str], Option<&str>); 7] = [
    (
        "com.rarlab.rar-archive",
        "RAR Archive",
        &["rar"],
        Some("application/vnd.rar"),
    ),
    (
        "com.facebook.zst-archive",
        "Zstandard Archive",
        &["zst"],
        Some("application/zstd"),
    ),
    (
        "com.facebook.tar-zst-archive",
        "Zstandard Compressed TAR Archive",
        &["tzst"],
        None,
    ),
    ("com.google.br-archive", "Brotli Archive", &["br"], None),
    (
        "org.nongnu.lzip-archive",
        "Lzip Archive",
        &["lz"],
        Some("application/x-lzip"),
    ),
    (
        "org.tukaani.lzma-archive",
        "LZMA Archive",
        &["lzma"],
        Some("application/x-lzma"),
    ),
    ("net.zlib.zlib-archive", "Zlib Archive", &["zz"], None),
];

/// The app's `UTImportedTypeDeclarations` entry.
pub(crate) fn imported_types_plist() -> String {
    let declarations: String = IMPORTED_TYPES
        .iter()
        .map(|(identifier, description, extensions, mime)| {
            let extensions: String = extensions
                .iter()
                .map(|extension| format!("<string>{extension}</string>"))
                .collect();
            let mime = mime.map_or(String::new(), |mime| {
                format!("<key>public.mime-type</key><string>{mime}</string>")
            });
            format!(
                "<dict><key>UTTypeConformsTo</key><array><string>public.data</string><string>public.archive</string></array><key>UTTypeDescription</key><string>{description}</string><key>UTTypeIdentifier</key><string>{identifier}</string><key>UTTypeTagSpecification</key><dict><key>public.filename-extension</key><array>{extensions}</array>{mime}</dict></dict>"
            )
        })
        .collect();
    format!("<key>UTImportedTypeDeclarations</key><array>{declarations}</array>\n")
}
const APP: &str = "ArcForge.app";
const BUNDLED_CLI: &str = "ArcForge.app/Contents/MacOS/arcforge-cli";

/// Files the extension and the ad hoc signature add to a macOS bundle.
pub(crate) fn bundle_files() -> [String; 4] {
    [
        format!("{APPEX}/Contents/Info.plist"),
        format!("{APPEX}/Contents/MacOS/{EXECUTABLE}"),
        format!("{APPEX}/Contents/_CodeSignature/CodeResources"),
        format!("{APP}/Contents/_CodeSignature/CodeResources"),
    ]
}

pub(crate) fn info_plist() -> String {
    let version = crate::release::VERSION;
    let numeric_version = version
        .split_once('-')
        .map_or(version, |(number, _)| number);
    let types: String = CONTENT_TYPES
        .iter()
        .map(|content_type| format!("<string>{content_type}</string>"))
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>CFBundleDevelopmentRegion</key><string>en</string>\n<key>CFBundleDisplayName</key><string>ArcForge Quick Look</string>\n<key>CFBundleExecutable</key><string>{EXECUTABLE}</string>\n<key>CFBundleIdentifier</key><string>{BUNDLE_ID}</string>\n<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>\n<key>CFBundleName</key><string>ArcForgeQuickLook</string>\n<key>CFBundlePackageType</key><string>XPC!</string>\n<key>CFBundleShortVersionString</key><string>{numeric_version}</string>\n<key>CFBundleSupportedPlatforms</key><array><string>MacOSX</string></array>\n<key>CFBundleVersion</key><string>{numeric_version}</string>\n<key>LSMinimumSystemVersion</key><string>{MINIMUM_SYSTEM}</string>\n<key>NSExtension</key><dict>\n<key>NSExtensionAttributes</key><dict>\n<key>QLIsDataBasedPreview</key><false/>\n<key>QLSupportedContentTypes</key><array>{types}</array>\n<key>QLSupportsSearchableItems</key><false/>\n</dict>\n<key>NSExtensionPointIdentifier</key><string>com.apple.quicklook.preview</string>\n<key>NSExtensionPrincipalClass</key><string>{PRINCIPAL_CLASS}</string>\n</dict>\n</dict></plist>\n"
    )
}

/// Place the extension executable and its Info.plist in the staged app.
pub(crate) fn stage(binary_dir: &Path, staging: &Path, target: &str) -> Result<()> {
    let source = binary_dir.join(EXECUTABLE);
    crate::package::verify_packaged_binary(&source, target)?;
    let contents = staging.join(APPEX).join("Contents");
    fs::create_dir_all(contents.join("MacOS"))?;
    fs::copy(&source, contents.join("MacOS").join(EXECUTABLE))?;
    fs::write(contents.join("Info.plist"), info_plist())?;
    Ok(())
}

/// Sign the development bundle ad hoc, inside out. No credentials are
/// involved; `--sign-macos` later replaces these signatures.
pub(crate) fn sign_ad_hoc(root: &Path, staging: &Path) -> Result<()> {
    if !cfg!(target_os = "macos") {
        return Err("a macOS bundle is signed ad hoc with codesign on a macOS host".into());
    }
    codesign(&[
        "--force".as_ref(),
        "--sign".as_ref(),
        "-".as_ref(),
        staging.join(BUNDLED_CLI).as_os_str(),
    ])?;
    // The standalone CLI stays byte-identical to the bundled one.
    fs::copy(staging.join(BUNDLED_CLI), staging.join("arcforge-cli"))?;
    codesign(&[
        "--force".as_ref(),
        "--sign".as_ref(),
        "-".as_ref(),
        "--entitlements".as_ref(),
        root.join(ENTITLEMENTS).as_os_str(),
        staging.join(APPEX).as_os_str(),
    ])?;
    codesign(&[
        "--force".as_ref(),
        "--sign".as_ref(),
        "-".as_ref(),
        staging.join(APP).as_os_str(),
    ])?;
    verify_signatures(staging)
}

/// Check the delivered extension: its Info.plist and architecture. This
/// runs on any host; the signature check needs macOS.
pub(crate) fn inspect(directory: &Path, target: &str) -> Result<()> {
    let contents = directory.join(APPEX).join("Contents");
    let plist = contents.join("Info.plist");
    if fs::read_to_string(&plist).map_err(|error| format!("{}: {error}", plist.display()))?
        != info_plist()
    {
        return Err("Quick Look extension Info.plist differs from the package contract".into());
    }
    crate::package::verify_binary(&contents.join("MacOS").join(EXECUTABLE), target)
}

/// Verify the signatures of the app and the nested extension, and that the
/// extension carries the App Sandbox entitlement.
pub(crate) fn verify_signatures(directory: &Path) -> Result<()> {
    codesign(&[
        "--verify".as_ref(),
        "--deep".as_ref(),
        "--strict".as_ref(),
        "--verbose=2".as_ref(),
        directory.join(APP).as_os_str(),
    ])?;
    codesign(&[
        "--verify".as_ref(),
        "--strict".as_ref(),
        "--verbose=2".as_ref(),
        directory.join(APPEX).as_os_str(),
    ])?;
    let output = Command::new("codesign")
        .args(["--display", "--entitlements", "-", "--xml"])
        .arg(directory.join(APPEX))
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "codesign could not read the extension's entitlements: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    if !sandboxed(&String::from_utf8_lossy(&output.stdout)) {
        return Err(
            "the Quick Look extension is not signed with the App Sandbox entitlement".into(),
        );
    }
    Ok(())
}

fn sandboxed(entitlements: &str) -> bool {
    let compact: String = entitlements.split_whitespace().collect();
    compact.contains("<key>com.apple.security.app-sandbox</key><true/>")
}

fn codesign(arguments: &[&std::ffi::OsStr]) -> Result<()> {
    let output = Command::new("codesign").args(arguments).output()?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "codesign {} failed: {}",
            arguments
                .iter()
                .map(|argument| argument.to_string_lossy())
                .collect::<Vec<_>>()
                .join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_plist_declares_the_quick_look_contract() {
        let plist = info_plist();
        for required in [
            "<key>NSExtensionPointIdentifier</key><string>com.apple.quicklook.preview</string>",
            "<key>NSExtensionPrincipalClass</key><string>ArcForgeQuickLookPreviewController</string>",
            "<key>QLSupportedContentTypes</key><array><string>public.zip-archive</string><string>com.pkware.zip-archive</string><string>org.7-zip.7-zip-archive</string>",
            "<string>com.rarlab.rar-archive</string>",
            "<string>org.gnu.gnu-zip-tar-archive</string>",
            "<key>QLSupportsSearchableItems</key><false/>",
            "<key>QLIsDataBasedPreview</key><false/>",
            "<key>CFBundleIdentifier</key><string>com.stokaro.arcforge.quicklook</string>",
            "<key>CFBundlePackageType</key><string>XPC!</string>",
            "<key>CFBundleExecutable</key><string>arcforge-quicklook</string>",
            "<key>LSMinimumSystemVersion</key><string>11.0</string>",
        ] {
            assert!(plist.contains(required), "missing {required}");
        }
        assert!(
            crate::package::macos_bundle_info_plist()
                .contains("<key>CFBundleIdentifier</key><string>com.stokaro.arcforge</string>"),
            "the extension ID extends the app's"
        );
    }

    #[test]
    fn the_app_imports_every_declared_type_macos_lacks() {
        let app = crate::package::macos_bundle_info_plist();
        assert_eq!(
            app.matches("<key>UTTypeIdentifier</key>").count(),
            IMPORTED_TYPES.len()
        );
        for (identifier, _, extensions, _) in IMPORTED_TYPES {
            assert!(
                CONTENT_TYPES.contains(&identifier),
                "{identifier} is previewed"
            );
            assert!(app.contains(&format!("<string>{identifier}</string>")));
            for extension in extensions {
                assert!(app.contains(&format!("<string>{extension}</string>")));
            }
        }
        // The app imports types; it does not claim to open them.
        assert!(!app.contains("CFBundleDocumentTypes"));
        assert!(!app.contains("UTExportedTypeDeclarations"));
    }

    #[test]
    fn the_committed_entitlements_sandbox_the_extension_and_grant_nothing_else() -> Result<()> {
        let entitlements = fs::read_to_string(crate::workspace_root()?.join(ENTITLEMENTS))?;
        assert!(sandboxed(&entitlements));
        let compact: String = entitlements.split_whitespace().collect();
        // Read-only access to files the user picks, as Xcode's Quick Look
        // template has; no network, no writes, no other files.
        assert!(
            compact.contains("<key>com.apple.security.files.user-selected.read-only</key><true/>")
        );
        assert_eq!(entitlements.matches("<key>").count(), 2);
        assert!(!sandboxed(
            "<key>com.apple.security.app-sandbox</key><false/>"
        ));
        Ok(())
    }
}
