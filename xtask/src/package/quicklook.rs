//! The Quick Look preview extension inside the macOS application bundle.
//!
//! `ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex` holds the
//! `arcforge-quicklook-macos` executable. App extensions must be sandboxed,
//! and the sandbox entitlement lives in the code signature, so even the
//! development bundle is signed: ad hoc, by `scripts/macos_sign.py ad-hoc`,
//! which signs in the order and with the hardened runtime of Developer ID
//! signing (the bundled CLI, then the extension with its entitlements, then
//! the application).

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::Result;
use crate::variant::Variant;

pub(crate) const PACKAGE: &str = "arcforge-quicklook-macos";
pub(crate) const EXECUTABLE: &str = "arcforge-quicklook";
pub(crate) const APPEX: &str = "ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex";
pub(crate) const BUNDLE_ID: &str = "com.stokaro.arcforge.quicklook";
pub(crate) const PRINCIPAL_CLASS: &str = "ArcForgeQuickLookPreviewController";
/// The committed entitlements, which a signed extension must carry exactly.
const COMMITTED_ENTITLEMENTS: &str =
    include_str!("../../../crates/quicklook-macos/ArcForgeQuickLook.entitlements");
const DEVELOPER_APP_ENTITLEMENTS: &str =
    include_str!("../../../release/developer-id/ArcForge.entitlements");
const DEVELOPER_APPEX_ENTITLEMENTS: &str =
    include_str!("../../../release/developer-id/ArcForgeQuickLook.entitlements");
const UNPACKER_ENTITLEMENTS: &str =
    include_str!("../../../release/app-store/ArcForgeUnpackerFree.entitlements");

/// The App Store variant's entitlements, with the reason for each in
/// docs/mac-app-store-capabilities.md.
const APP_STORE_ENTITLEMENTS: [(&str, &str); 2] = [
    (
        APPEX,
        include_str!("../../../release/app-store/ArcForgeQuickLook.entitlements"),
    ),
    (
        APP,
        include_str!("../../../release/app-store/ArcForge.entitlements"),
    ),
];
/// The same for a package that is signed for App Store Connect. The profile in
/// the bundle allows the identifier and the team, which TestFlight needs. The
/// App Group gives the extension the Not Archives list of the application. A
/// group with the team's prefix needs neither a registration nor a profile,
/// but only the team's signature, so the ad hoc packages have none.
const STORE_DISTRIBUTION_ENTITLEMENTS: [(&str, &str); 2] = [
    (
        APPEX,
        include_str!("../../../release/app-store/distribution/ArcForgeQuickLook.entitlements"),
    ),
    (
        APP,
        include_str!("../../../release/app-store/distribution/ArcForge.entitlements"),
    ),
];
const UNPACKER_DISTRIBUTION_ENTITLEMENTS: &str =
    include_str!("../../../release/app-store/distribution/ArcForgeUnpackerFree.entitlements");
/// Every type that the previews and the index claim. The first eighteen are
/// declared by macOS itself (checked with `mdls -name kMDItemContentType`
/// on macOS 27.2; StuffIt, BinHex and CAB on macOS 12, 15 and 27.3 too).
/// The app imports the rest, see [`IMPORTED_TYPES`]. A static library, `.a`,
/// has no type in macOS, and ArcForge does not give it one: it opens by
/// content from the open panel.
pub(crate) const CONTENT_TYPES: [&str; 33] = [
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
    "public.cpio-archive",
    "com.apple.bom-compressed-cpio",
    "com.apple.xar-archive",
    "com.apple.installer-package-archive",
    "com.stuffit.archive.sit",
    "com.apple.binhex-archive",
    "com.microsoft.cab",
    "com.rarlab.rar-archive",
    "com.facebook.zst-archive",
    "com.facebook.tar-zst-archive",
    "public.lz4-archive",
    "public.lz4-tar-archive",
    "com.google.br-archive",
    "org.nongnu.lzip-archive",
    "org.tukaani.lzma-archive",
    "net.zlib.zlib-archive",
    "com.redhat.rpm-archive",
    "org.debian.deb-archive",
    "org.7-zip.lha-archive",
    "org.7-zip.arj-archive",
    "com.microsoft.chm-archive",
    "com.microsoft.wim-archive",
];

/// Types that Open With offers and that the index and the services of Finder
/// do not claim. Of the previews, only Android packages have one, see
/// [`preview_types`].
///
/// - macOS gives the MacBinary type to every `.bin` file, and most of those
///   are something else, such as firmware. AppleSingle is left out
///   altogether: its `.as` is far more often ActionScript.
/// - A disk image can hold a whole system. Quick Look and Spotlight would
///   read it whenever somebody selects or copies one.
/// - An Android package is a ZIP file under another name, and what is in it
///   says little in a search.
pub(crate) const OPEN_ONLY_TYPES: [&str; 10] = [
    "com.apple.macbinary-archive",
    "public.iso-image",
    "com.apple.disk-image-udif",
    "com.vmware.foreign.vhd",
    "com.vmware.vm-disk",
    "com.microsoft.vhdx-image",
    "org.virtualbox.vdi-image",
    "org.qemu.qcow2-image",
    ANDROID_PACKAGE_TYPES[0],
    ANDROID_PACKAGE_TYPES[1],
];

/// Android packages (#1053): APK, and the files with several APK in them
/// (XAPK, APKS, APKM). macOS 27.3 declares neither. Other archive apps import
/// the first under the same identifier. ArcForge's types do not conform to
/// that of ZIP, so that nothing which opens or previews ZIP files takes them.
/// ArcForge's own preview names them.
pub(crate) const ANDROID_PACKAGE_TYPES: [&str; 2] = [
    "com.android.package-archive",
    "com.android.package-set-archive",
];

/// The types of the Quick Look extension: those of the formats, and Android
/// packages, which it reads as the ZIP files they are.
pub(crate) fn preview_types() -> Vec<&'static str> {
    [&CONTENT_TYPES[..], &ANDROID_PACKAGE_TYPES].concat()
}

/// Types macOS 27.2 does not declare: their extensions get a dynamic type,
/// which no Quick Look extension can name. The app imports them, so they
/// stay owned by their formats. RAR, Zstandard, LZ4 and Brotli use the
/// identifiers other archive apps import. Neither `.taz` nor `.tlz` is
/// declared: `.tar.Z` and `.tar.lz` take the type of their last suffix.
/// The RPM, Debian package, LHA, ARJ, CHM, VHD and VMDK types are the
/// identifiers other apps declare. For WIM, VHDX, VDI and QCOW2 every app
/// has its own.
/// (identifier, description, extensions, MIME type)
pub(crate) const IMPORTED_TYPES: [(&str, &str, &[&str], Option<&str>); 22] = [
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
    (
        "public.lz4-archive",
        "LZ4 Archive",
        &["lz4"],
        Some("application/x-lz4"),
    ),
    (
        "public.lz4-tar-archive",
        "LZ4 Compressed TAR Archive",
        &["tlz4"],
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
    (
        "com.redhat.rpm-archive",
        "RPM Package",
        &["rpm"],
        Some("application/x-rpm"),
    ),
    (
        "org.debian.deb-archive",
        "Debian Package",
        &["deb"],
        Some("application/vnd.debian.binary-package"),
    ),
    (
        "org.7-zip.lha-archive",
        "LHA Archive",
        &["lzh", "lha", "lzs", "pma"],
        Some("application/x-lzh-compressed"),
    ),
    (
        "org.7-zip.arj-archive",
        "ARJ Archive",
        &["arj"],
        Some("application/x-arj"),
    ),
    (
        "com.microsoft.chm-archive",
        "CHM Help File",
        &["chm"],
        Some("application/vnd.ms-htmlhelp"),
    ),
    (
        "com.microsoft.wim-archive",
        "Windows Image",
        &["wim", "swm", "esd"],
        Some("application/x-ms-wim"),
    ),
    (
        "com.vmware.foreign.vhd",
        "VHD Disk Image",
        &["vhd"],
        Some("application/x-vhd-disk"),
    ),
    (
        "com.vmware.vm-disk",
        "VMDK Disk Image",
        &["vmdk"],
        Some("application/x-vmdk-disk"),
    ),
    (
        "com.microsoft.vhdx-image",
        "VHDX Disk Image",
        &["vhdx"],
        Some("application/x-vhdx-disk"),
    ),
    (
        "org.virtualbox.vdi-image",
        "VDI Disk Image",
        &["vdi"],
        Some("application/x-vdi-disk"),
    ),
    (
        "org.qemu.qcow2-image",
        "QCOW2 Disk Image",
        &["qcow2"],
        Some("application/x-qemu-disk"),
    ),
    (
        ANDROID_PACKAGE_TYPES[0],
        "Android Package",
        &["apk"],
        Some("application/vnd.android.package-archive"),
    ),
    (
        ANDROID_PACKAGE_TYPES[1],
        "Android Package Set",
        &["xapk", "apks", "apkm"],
        None,
    ),
];

/// What ArcForge Unpacker opens: ZIP, also in an Android package, and
/// TAR in gzip, which macOS types `.tgz` and `.tar.gz` as. A `.gz` file
/// without a TAR archive in it opens with a message that says so (#643).
pub(crate) const UNPACKER_CONTENT_TYPES: [&str; 6] = [
    "public.zip-archive",
    "com.pkware.zip-archive",
    "org.gnu.gnu-zip-tar-archive",
    "org.gnu.gnu-zip-archive",
    ANDROID_PACKAGE_TYPES[0],
    ANDROID_PACKAGE_TYPES[1],
];

/// The app's `CFBundleDocumentTypes` entry: ArcForge opens every type it
/// previews and those of [`OPEN_ONLY_TYPES`], so it is offered in Finder's
/// Open With menu, at the `Alternate` rank. Launch Services never prefers an `Alternate` handler
/// to an app that claims a type at `Default` or `Owner`, such as Archive
/// Utility, so installing ArcForge leaves those defaults as they were. See
/// docs/decisions/macos-dmg.md. ArcForge Unpacker declares only its
/// own formats, as a viewer, because it changes no archive.
pub(crate) fn document_types_plist(variant: Variant) -> String {
    let role = if variant.has_quick_look_extension() {
        "Editor"
    } else {
        "Viewer"
    };
    let entries: String = super::icons::mac_documents(variant)
        .map(|(uti, icon)| {
            let name = icon.trim_start_matches("ArcForge-").trim_end_matches(".icns");
            let kind = match name {
                "ISO" | "DMG" | "VHD" | "VHDX" | "VMDK" | "VDI" | "QCOW2" => "Disk Image",
                "CHM" | "HQX" | "MACBIN" => "File",
                _ => "Archive",
            };
            // An Android package has the icon of the ZIP file it is.
            let name = IMPORTED_TYPES
                .iter()
                .find(|(imported, ..)| {
                    *imported == uti && ANDROID_PACKAGE_TYPES.contains(imported)
                })
                .map_or_else(
                    || format!("{name} {kind}"),
                    |(_, description, ..)| (*description).to_owned(),
                );
            format!(
                "<dict><key>CFBundleTypeName</key><string>{name}</string><key>CFBundleTypeRole</key><string>{role}</string><key>LSHandlerRank</key><string>Alternate</string><key>CFBundleTypeIconFile</key><string>{icon}</string><key>LSItemContentTypes</key><array><string>{uti}</string></array></dict>"
            )
        })
        .collect();
    format!("<key>CFBundleDocumentTypes</key><array>{entries}</array>\n")
}

/// The app's `UTImportedTypeDeclarations` entry, with only the types that
/// the edition opens.
pub(crate) fn imported_types_plist(variant: Variant) -> String {
    let opens = |identifier: &str| {
        variant.has_quick_look_extension() || UNPACKER_CONTENT_TYPES.contains(&identifier)
    };
    let declarations: String = IMPORTED_TYPES
        .iter()
        .filter(|(identifier, ..)| opens(identifier))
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
const CLI: &str = "ArcForge.app/Contents/MacOS/afc";

/// Files the extension and the ad hoc signature add to a macOS bundle.
pub(crate) fn bundle_files(variant: Variant) -> Vec<String> {
    let signature = variant
        .application()
        .contents("_CodeSignature/CodeResources");
    if !variant.has_quick_look_extension() {
        return vec![signature];
    }
    vec![
        format!("{APPEX}/Contents/Info.plist"),
        format!("{APPEX}/Contents/MacOS/{EXECUTABLE}"),
        format!("{APPEX}/Contents/_CodeSignature/CodeResources"),
        signature,
    ]
}

/// The macOS SDK the extension is linked against, recorded as Xcode does
/// in `DTSDKName` and `DTSDKBuild`, so a report can say which SDK built
/// the extension that was tested.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Sdk {
    /// Such as `26.2`.
    pub version: String,
    /// Such as `25C57`.
    pub build: String,
}

impl Sdk {
    /// The SDK `xcrun` selects for macOS, which rustc's linker uses too.
    pub(crate) fn current() -> Result<Self> {
        let query = |flag: &str| -> Result<String> {
            let output = Command::new("xcrun")
                .args(["--sdk", "macosx", flag])
                .output()
                .map_err(|error| format!("xcrun {flag}: {error}"))?;
            if !output.status.success() {
                return Err(format!(
                    "xcrun {flag} failed: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                )
                .into());
            }
            Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
        };
        let sdk = Self {
            version: query("--show-sdk-version")?,
            build: query("--show-sdk-build-version")?,
        };
        if !sdk.valid() {
            return Err(format!("xcrun reported an unexpected macOS SDK: {sdk:?}").into());
        }
        Ok(sdk)
    }

    fn valid(&self) -> bool {
        let version = !self.version.is_empty()
            && self
                .version
                .split('.')
                .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
        let build =
            !self.build.is_empty() && self.build.bytes().all(|byte| byte.is_ascii_alphanumeric());
        version && build
    }

    /// The SDK a delivered Info.plist records, if it records a valid one.
    pub(crate) fn from_plist(plist: &str) -> Option<Self> {
        let value = |key: &str| {
            let start = plist.find(&format!("<key>{key}</key><string>"))? + key.len() + 19;
            let length = plist[start..].find("</string>")?;
            Some(plist[start..start + length].to_owned())
        };
        let sdk = Self {
            version: value("DTSDKName")?.strip_prefix("macosx")?.to_owned(),
            build: value("DTSDKBuild")?,
        };
        sdk.valid().then_some(sdk)
    }
}

/// The extension's Info.plist. `minimum` is the target's minimum macOS,
/// the app's own.
pub(crate) fn info_plist(sdk: &Sdk, minimum: &str) -> String {
    let version = crate::release::VERSION;
    let numeric_version = version
        .split_once('-')
        .map_or(version, |(number, _)| number);
    let types: String = preview_types()
        .iter()
        .map(|content_type| format!("<string>{content_type}</string>"))
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>CFBundleDevelopmentRegion</key><string>en</string>\n<key>CFBundleDisplayName</key><string>ArcForge Quick Look</string>\n<key>CFBundleExecutable</key><string>{EXECUTABLE}</string>\n<key>CFBundleIdentifier</key><string>{BUNDLE_ID}</string>\n<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>\n<key>CFBundleName</key><string>ArcForgeQuickLook</string>\n<key>CFBundlePackageType</key><string>XPC!</string>\n<key>CFBundleShortVersionString</key><string>{numeric_version}</string>\n<key>CFBundleSupportedPlatforms</key><array><string>MacOSX</string></array>\n<key>CFBundleVersion</key><string>{numeric_version}</string>\n<key>DTSDKBuild</key><string>{sdk_build}</string>\n<key>DTSDKName</key><string>macosx{sdk_version}</string>\n<key>LSMinimumSystemVersion</key><string>{minimum}</string>\n<key>NSExtension</key><dict>\n<key>NSExtensionAttributes</key><dict>\n<key>QLIsDataBasedPreview</key><false/>\n<key>QLSupportedContentTypes</key><array>{types}</array>\n<key>QLSupportsSearchableItems</key><false/>\n</dict>\n<key>NSExtensionPointIdentifier</key><string>com.apple.quicklook.preview</string>\n<key>NSExtensionPrincipalClass</key><string>{PRINCIPAL_CLASS}</string>\n</dict>\n</dict></plist>\n",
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

/// Sign the development bundle ad hoc through the one signing path,
/// `scripts/macos_sign.py`: the order, hardened runtime and checks of
/// Developer ID signing, with no credentials. `--sign-macos` later
/// replaces these signatures.
pub(crate) fn sign_ad_hoc(
    root: &Path,
    staging: &Path,
    target: &crate::release::Target,
) -> Result<()> {
    if !cfg!(target_os = "macos") {
        return Err("a macOS bundle is signed ad hoc with codesign on a macOS host".into());
    }
    crate::run(
        Command::new("python3")
            .current_dir(root)
            .arg("-B")
            .arg(root.join("scripts/macos_sign.py"))
            .arg("ad-hoc")
            .args(["--variant", target.variant.name()])
            .arg(staging),
    )?;
    verify_signatures(staging, target, false)
}

/// Sign a store application with the team's distribution identity, through the
/// same script. `profile` is already in the bundle; the script checks that it
/// allows the entitlements.
pub(crate) fn sign_for_store(
    root: &Path,
    staging: &Path,
    target: &crate::release::Target,
    identity: &str,
    keychain: &Path,
) -> Result<()> {
    crate::run(
        Command::new("python3")
            .current_dir(root)
            .arg("-B")
            .arg(root.join("scripts/macos_sign.py"))
            .arg("store")
            .args(["--variant", target.variant.name(), "--identity", identity])
            .arg("--keychain")
            .arg(keychain)
            .arg(staging),
    )?;
    verify_signatures(staging, target, true)
}

/// Check the delivered extension: its Info.plist and architecture. This
/// runs on any host; the signature check needs macOS.
pub(crate) fn inspect(directory: &Path, target: &crate::release::Target) -> Result<()> {
    let contents = directory.join(APPEX).join("Contents");
    let plist = contents.join("Info.plist");
    let text =
        fs::read_to_string(&plist).map_err(|error| format!("{}: {error}", plist.display()))?;
    let Some(sdk) = Sdk::from_plist(&text) else {
        return Err("Quick Look extension Info.plist does not record its macOS SDK".into());
    };
    if text != info_plist(&sdk, target.minimum_macos()?) {
        return Err("Quick Look extension Info.plist differs from the package contract".into());
    }
    crate::package::verify_packaged_binary(&contents.join("MacOS").join(EXECUTABLE), target)
}

/// Verify the signatures and the committed entitlements of every architecture
/// of the app, its CLI, and its Quick Look and Share extensions. `codesign --verify`
/// checks all slices, but `--display` reads only the selected one.
pub(crate) fn verify_signatures(
    directory: &Path,
    target: &crate::release::Target,
    distribution: bool,
) -> Result<()> {
    codesign(&[
        "--verify".as_ref(),
        "--deep".as_ref(),
        "--strict".as_ref(),
        "--verbose=2".as_ref(),
        directory
            .join(target.variant.application().bundle)
            .as_os_str(),
    ])?;
    if target.variant.has_quick_look_extension() {
        codesign(&[
            "--verify".as_ref(),
            "--strict".as_ref(),
            "--verbose=2".as_ref(),
            directory.join(APPEX).as_os_str(),
        ])?;
    }
    if target.variant.has_share_extension() {
        codesign(&[
            "--verify".as_ref(),
            "--strict".as_ref(),
            "--verbose=2".as_ref(),
            directory.join(super::share::APPEX).as_os_str(),
        ])?;
    }
    if target.variant.has_shortcuts_extension() {
        codesign(&[
            "--verify".as_ref(),
            "--strict".as_ref(),
            "--verbose=2".as_ref(),
            directory.join(super::shortcuts::APPEX).as_os_str(),
        ])?;
    }
    for (code, committed) in committed_entitlements(target.variant, distribution) {
        for &cpu in super::macho::cpus(&target.target) {
            let architecture = super::macho::architecture(cpu)?.1;
            let signed = signed_entitlements(&directory.join(code), architecture)?;
            check_entitlements(target.variant, code, &signed, committed)?;
        }
    }
    Ok(())
}

/// The signed code of the app and its committed entitlements, empty for
/// none. `distribution` is the signature of the team: a Developer ID, or for
/// the store editions Apple Distribution. ArcForge Unpacker uses its own profile for files the user
/// selects. The Share and Shortcuts extensions have the same entitlements in
/// every signature.
fn committed_entitlements(
    variant: Variant,
    distribution: bool,
) -> Vec<(&'static str, &'static str)> {
    match variant {
        Variant::AppStore if distribution => STORE_DISTRIBUTION_ENTITLEMENTS.to_vec(),
        Variant::UnpackerFree if distribution => vec![(
            variant.application().bundle,
            UNPACKER_DISTRIBUTION_ENTITLEMENTS,
        )],
        Variant::AppStore => APP_STORE_ENTITLEMENTS.to_vec(),
        Variant::UnpackerFree => vec![(variant.application().bundle, UNPACKER_ENTITLEMENTS)],
        Variant::Full if distribution => vec![
            (APPEX, DEVELOPER_APPEX_ENTITLEMENTS),
            (super::share::APPEX, super::share::ENTITLEMENTS),
            (super::shortcuts::APPEX, super::shortcuts::ENTITLEMENTS),
            (APP, DEVELOPER_APP_ENTITLEMENTS),
            (CLI, ""),
        ],
        Variant::Full | Variant::Free => vec![
            (APPEX, COMMITTED_ENTITLEMENTS),
            (super::share::APPEX, super::share::ENTITLEMENTS),
            (super::shortcuts::APPEX, super::shortcuts::ENTITLEMENTS),
            (APP, ""),
            (CLI, ""),
        ],
    }
}

/// The entitlements in the signature of `code`, empty for none.
fn signed_entitlements(code: &Path, architecture: &str) -> Result<String> {
    let output = Command::new("codesign")
        .args([
            "--display",
            "--architecture",
            architecture,
            "--entitlements",
            "-",
            "--xml",
        ])
        .arg(code)
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "codesign could not read the entitlements of {}: {}",
            code.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn check_entitlements(variant: Variant, code: &str, signed: &str, committed: &str) -> Result<()> {
    if code == APPEX {
        if !sandboxed(signed) {
            return Err(
                "the Quick Look extension is not signed with the App Sandbox entitlement".into(),
            );
        }
        if !variant.sandboxed() {
            check_exceptions(signed)?;
        }
    }
    if code == super::share::APPEX && !sandboxed(signed) {
        return Err("the Share extension is not signed with the App Sandbox entitlement".into());
    }
    if code == super::shortcuts::APPEX && !sandboxed(signed) {
        return Err(
            "the Shortcuts extension is not signed with the App Sandbox entitlement".into(),
        );
    }
    if entitlement_entries(signed) != entitlement_entries(committed) {
        return Err(format!(
            "the signed entitlements of {code} differ from the variant's committed ones: {}",
            entitlement_entries(signed).unwrap_or_else(|| "none".to_owned())
        )
        .into());
    }
    Ok(())
}

/// The keys and values of an entitlements plist without its layout:
/// codesign prints the plist in its own layout, with keys sorted as the
/// committed file has them.
fn entitlement_entries(plist: &str) -> Option<String> {
    let compact: String = plist.split_whitespace().collect();
    let start = compact.find("<dict>")? + "<dict>".len();
    let end = compact.rfind("</dict>")?;
    (start <= end).then(|| compact[start..end].to_owned())
}

/// The one sandbox exception of the direct edition's extension: Launch
/// Services opens (`lsopen`), so Open in ArcForge can open the previewed
/// file with the ArcForge.app around the extension.
/// The owner decided it on 2026-12-09; the App Store edition has none
/// (docs/decisions/native-preview-hosts.md).
pub(crate) const LSOPEN_EXCEPTION: (&str, &str) = (
    "com.apple.security.temporary-exception.sbpl",
    "(allow lsopen)",
);

/// Require exactly [`LSOPEN_EXCEPTION`] among the extension's entitlements,
/// as a single string, and no other temporary exception.
fn check_exceptions(entitlements: &str) -> Result<()> {
    let (key, value) = LSOPEN_EXCEPTION;
    let keys: Vec<&str> = entitlements
        .split("<key>")
        .skip(1)
        .filter_map(|rest| rest.split_once("</key>").map(|(name, _)| name.trim()))
        .collect();
    let others: Vec<&str> = keys
        .iter()
        .copied()
        .filter(|name| name.contains("temporary-exception") && *name != key)
        .collect();
    if !others.is_empty() {
        return Err(format!(
            "the Quick Look extension has a temporary exception other than {key}: {}",
            others.join(", ")
        )
        .into());
    }
    if keys.iter().filter(|name| **name == key).count() != 1 {
        return Err(format!("the Quick Look extension must have {key} exactly once").into());
    }
    let after = entitlements
        .split_once(&format!("<key>{key}</key>"))
        .map(|(_, after)| after.trim_start())
        .unwrap_or_default();
    if !after.starts_with(&format!("<string>{value}</string>")) {
        return Err(format!("{key} of the Quick Look extension must be the string {value}").into());
    }
    Ok(())
}

#[cfg(test)]
fn entitlement_keys(plist: &str) -> Vec<&str> {
    plist
        .split("<key>")
        .skip(1)
        .filter_map(|rest| rest.split_once("</key>").map(|(key, _)| key))
        .collect()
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

    fn sdk() -> Sdk {
        Sdk {
            version: "26.2".into(),
            build: "25C57".into(),
        }
    }

    #[test]
    fn the_extension_plist_records_its_sdk_and_only_a_valid_one() {
        let plist = info_plist(&sdk(), "11.0");
        assert!(plist.contains("<key>DTSDKBuild</key><string>25C57</string>"));
        assert!(plist.contains("<key>DTSDKName</key><string>macosx26.2</string>"));
        assert_eq!(Sdk::from_plist(&plist), Some(sdk()));
        for (version, build) in [
            ("", "25C57"),
            ("26..2", "25C57"),
            ("26.2", ""),
            ("26.2", "25C<57"),
        ] {
            let odd = Sdk {
                version: version.into(),
                build: build.into(),
            };
            assert!(!odd.valid(), "{odd:?}");
            assert_eq!(Sdk::from_plist(&info_plist(&odd, "11.0")), None, "{odd:?}");
        }
    }

    #[test]
    fn signed_entitlements_match_the_committed_file_exactly() {
        let committed = entitlement_entries(COMMITTED_ENTITLEMENTS);
        assert!(committed.is_some());
        // codesign's own layout of the same plist.
        let printed = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"https://www.apple.com/DTDs/PropertyList-1.0.dtd\"><plist version=\"1.0\"><dict><key>com.apple.security.app-sandbox</key><true/><key>com.apple.security.files.user-selected.read-only</key><true/><key>com.apple.security.temporary-exception.sbpl</key><string>(allow lsopen)</string></dict></plist>";
        assert_eq!(entitlement_entries(printed), committed);
        let widened = printed.replace(
            "</dict></plist>",
            "<key>com.apple.security.network.client</key><true/></dict></plist>",
        );
        assert_ne!(entitlement_entries(&widened), committed);
        assert_eq!(entitlement_entries("Executable=/somewhere"), None);
    }

    #[test]
    fn extension_plist_declares_the_quick_look_contract() {
        let plist = info_plist(&sdk(), "12.3");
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
            "<key>LSMinimumSystemVersion</key><string>12.3</string>",
        ] {
            assert!(plist.contains(required), "missing {required}");
        }
        assert!(
            crate::package::macos_bundle_info_plist(Variant::Full, "12.3")
                .contains("<key>CFBundleIdentifier</key><string>com.stokaro.arcforge</string>"),
            "the extension ID extends the app's"
        );
    }

    #[test]
    fn lha_open_with_and_quick_look_share_the_archive_type() {
        let id = "<string>org.7-zip.lha-archive</string>";
        assert!(info_plist(&sdk(), "12.3").contains(id));
        for variant in [Variant::Full, Variant::Free, Variant::AppStore] {
            let app = crate::package::macos_bundle_info_plist(variant, "12.3");
            let declaration = app
                .split("<key>UTTypeIdentifier</key>")
                .find(|s| s.starts_with(id))
                .unwrap();
            let tags = declaration.split("</dict>").next().unwrap();
            for suffix in ["lzh", "lha", "lzs", "pma"] {
                assert!(tags.contains(&format!("<string>{suffix}</string>")));
            }
            assert!(document_types_plist(variant).contains(id));
            assert!(document_types_plist(variant).contains("ArcForge-LHA.icns"));
        }
        assert!(
            !crate::package::macos_bundle_info_plist(Variant::UnpackerFree, "12.3").contains(id)
        );
    }

    #[test]
    fn the_app_imports_every_declared_type_macos_lacks() {
        let app = crate::package::macos_bundle_info_plist(Variant::Full, "11.0");
        assert_eq!(
            app.matches("<key>UTTypeIdentifier</key>").count(),
            IMPORTED_TYPES.len()
        );
        for (identifier, _, extensions, _) in IMPORTED_TYPES {
            assert!(
                CONTENT_TYPES.contains(&identifier) || OPEN_ONLY_TYPES.contains(&identifier),
                "{identifier} is declared"
            );
            assert!(app.contains(&format!("<string>{identifier}</string>")));
            for extension in extensions {
                assert!(app.contains(&format!("<string>{extension}</string>")));
            }
        }
        // The app imports types; it exports none.
        assert!(!app.contains("UTExportedTypeDeclarations"));
    }

    /// Open With offers ArcForge for these at the lowest rank, and Quick Look
    /// shows them. Spotlight and the services do not get them (#1053).
    #[test]
    fn android_packages_are_offered_and_never_taken_over() {
        let preview = info_plist(&sdk(), "12.3");
        for variant in [
            Variant::Full,
            Variant::Free,
            Variant::AppStore,
            Variant::UnpackerFree,
        ] {
            let app = crate::package::macos_bundle_info_plist(variant, "11.0");
            for (uti, name, extensions) in [
                (
                    "com.android.package-archive",
                    "Android Package",
                    "<string>apk</string>",
                ),
                (
                    "com.android.package-set-archive",
                    "Android Package Set",
                    "<string>xapk</string><string>apks</string><string>apkm</string>",
                ),
            ] {
                let documents = app
                    .split("<dict>")
                    .filter(|entry| {
                        entry.contains(&format!(
                            "<key>LSItemContentTypes</key><array><string>{uti}</string></array>"
                        ))
                    })
                    .collect::<Vec<_>>();
                let [document] = documents[..] else {
                    panic!("{uti} is there {} times", documents.len());
                };
                assert!(document.contains(&format!("<string>{name}</string>")));
                assert!(
                    document.contains("<key>LSHandlerRank</key><string>Alternate</string>"),
                    "{document}"
                );
                assert!(app.contains(&format!(
                    "<key>public.filename-extension</key><array>{extensions}</array>"
                )));
                assert!(preview.contains(&format!("<string>{uti}</string>")));
                assert!(!CONTENT_TYPES.contains(&uti), "{uti} is indexed");
            }
        }
    }

    #[test]
    fn document_icons_cover_every_type_without_taking_a_default() {
        for variant in [
            Variant::Full,
            Variant::Free,
            Variant::AppStore,
            Variant::UnpackerFree,
        ] {
            let app = crate::package::macos_bundle_info_plist(variant, "11.0");
            let types = document_types_plist(variant);
            let accepted = if variant == Variant::UnpackerFree {
                UNPACKER_CONTENT_TYPES.to_vec()
            } else {
                [&CONTENT_TYPES[..], &OPEN_ONLY_TYPES].concat()
            };
            assert_eq!(app.matches("<key>CFBundleDocumentTypes</key>").count(), 1);
            assert!(app.contains(&types));
            assert_eq!(
                types.matches("<key>CFBundleTypeIconFile</key>").count(),
                accepted.len()
            );
            assert_eq!(
                types.matches("<key>LSItemContentTypes</key>").count(),
                accepted.len()
            );
            assert_eq!(
                types
                    .matches("<key>LSHandlerRank</key><string>Alternate</string>")
                    .count(),
                accepted.len()
            );
            for rank in ["Owner", "Default"] {
                assert!(!app.contains(&format!("<string>{rank}</string>")), "{rank}");
            }
            assert!(
                !app.contains("CFBundleTypeExtensions") && !app.contains("CFBundleTypeOSTypes")
            );
            for uti in accepted {
                let single =
                    format!("<key>LSItemContentTypes</key><array><string>{uti}</string></array>");
                assert_eq!(types.matches(&single).count(), 1, "{uti}");
            }
            for (name, icon) in [
                ("public.zip-archive", "ZIP"),
                ("org.gnu.gnu-zip-tar-archive", "TGZ"),
            ] {
                let entry = types
                    .split("<dict>")
                    .find(|item| item.contains(name))
                    .unwrap();
                assert!(entry.contains(&format!("<string>ArcForge-{icon}.icns</string>")));
            }
            assert!(app.contains("<key>LSMinimumSystemVersion</key><string>11.0</string>"));
        }
    }

    /// Open in ArcForge opens the previewed file itself, so the app
    /// declares no URL scheme that a web page or another application could
    /// open (docs/decisions/native-preview-hosts.md).
    #[test]
    fn the_app_declares_no_url_scheme() {
        let app = crate::package::macos_bundle_info_plist(Variant::Full, "11.0");
        assert!(!app.contains("CFBundleURLTypes"), "{app}");
        assert!(!app.contains("CFBundleURLSchemes"), "{app}");
    }

    #[test]
    fn the_committed_entitlements_sandbox_the_extension_with_one_exception() -> Result<()> {
        let entitlements = COMMITTED_ENTITLEMENTS;
        assert!(sandboxed(entitlements));
        let compact: String = entitlements.split_whitespace().collect();
        // Read-only access to files the user picks, as Xcode's Quick Look
        // template has; no network, no writes, no other files.
        assert!(
            compact.contains("<key>com.apple.security.files.user-selected.read-only</key><true/>")
        );
        // And the one exception the owner decided, Launch Services opens.
        check_exceptions(entitlements)?;
        assert_eq!(entitlements.matches("<key>").count(), 3);
        assert!(!sandboxed(
            "<key>com.apple.security.app-sandbox</key><false/>"
        ));
        Ok(())
    }

    #[test]
    fn the_app_store_entitlements_are_the_sandbox_and_file_access() -> Result<()> {
        for (code, committed) in committed_entitlements(Variant::AppStore, false) {
            assert!(sandboxed(committed), "{code}");
            assert!(!committed.contains("exception"), "{code}");
            let keys: Vec<_> = committed
                .split("<key>com.apple.security.")
                .skip(1)
                .filter_map(|rest| rest.split_once("</key>").map(|(name, _)| name))
                .collect();
            let expected: &[&str] = match code {
                APP => &[
                    "app-sandbox",
                    "files.user-selected.executable",
                    "files.user-selected.read-write",
                ],
                APPEX => &["app-sandbox", "files.user-selected.read-only"],
                _ => panic!("unexpected App Store executable: {code}"),
            };
            assert_eq!(keys, expected, "{code}");
            assert_eq!(keys.len(), committed.matches("<key>").count());
            check_entitlements(Variant::AppStore, code, committed, committed)?;
        }
        Ok(())
    }

    /// ArcForge Unpacker opens ZIP and TAR in gzip, as a viewer. Of the
    /// types that macOS lacks it imports only those of Android packages.
    #[test]
    fn the_unpacker_declares_only_its_formats() -> Result<()> {
        let unpacker = Variant::UnpackerFree;
        let app = crate::package::macos_bundle_info_plist(unpacker, "13.0");
        for required in [
            "<key>CFBundleIdentifier</key><string>com.stokaro.arcforge.unpacker</string>",
            "<key>CFBundleName</key><string>ArcForge Unpacker</string>",
            "<key>CFBundleDisplayName</key><string>ArcForge Unpacker</string>",
            "<key>CFBundleIconFile</key><string>ArcForgeUnpackerFree.icns</string>",
            "<key>CFBundleIconName</key><string>ArcForgeUnpackerFree</string>",
            "<key>CFBundleTypeRole</key><string>Viewer</string>",
            "<key>CFBundleTypeIconFile</key><string>ArcForge-ZIP.icns</string>",
        ] {
            assert!(app.contains(required), "missing {required}");
        }
        for absent in ["rar", "7-zip", "Editor"] {
            assert!(!app.contains(absent), "{absent}");
        }
        assert_eq!(
            app.matches("<key>UTTypeIdentifier</key>").count(),
            ANDROID_PACKAGE_TYPES.len()
        );
        for content_type in UNPACKER_CONTENT_TYPES {
            assert_ne!(
                CONTENT_TYPES.contains(&content_type),
                ANDROID_PACKAGE_TYPES.contains(&content_type),
                "{content_type}"
            );
        }
        assert_eq!(
            bundle_files(unpacker),
            ["ArcForge Unpacker.app/Contents/_CodeSignature/CodeResources"]
        );
        let committed = committed_entitlements(unpacker, false);
        assert_eq!(
            committed,
            [("ArcForge Unpacker.app", UNPACKER_ENTITLEMENTS)]
        );
        check_entitlements(unpacker, committed[0].0, committed[0].1, committed[0].1)?;
        Ok(())
    }

    #[test]
    fn the_signatures_of_one_variant_do_not_pass_for_the_other() -> Result<()> {
        // The App Store edition has no Share or Shortcuts extension.
        let full = committed_entitlements(Variant::Full, false)
            .into_iter()
            .filter(|(code, _)| {
                *code != crate::package::share::APPEX && *code != crate::package::shortcuts::APPEX
            });
        let store = committed_entitlements(Variant::AppStore, false);
        for ((code, direct), (same, sandboxed)) in full.zip(store) {
            assert_eq!(code, same);
            check_entitlements(Variant::Full, code, direct, direct)?;
            assert!(check_entitlements(Variant::Full, code, sandboxed, direct).is_err());
            assert!(check_entitlements(Variant::AppStore, code, direct, sandboxed).is_err());
        }
        Ok(())
    }

    #[test]
    fn developer_id_entitlements_are_required_in_both_preview_group_members() -> Result<()> {
        // The signed store editions add the identifier and the team, which the
        // profile allows, and the App Group, and take nothing away.
        for variant in [Variant::AppStore, Variant::UnpackerFree] {
            let development = committed_entitlements(variant, false);
            let distribution = committed_entitlements(variant, true);
            assert_eq!(development.len(), distribution.len());
            for ((code, before), (same, after)) in development.iter().zip(&distribution) {
                assert_eq!(code, same);
                assert!(sandboxed(after), "{code}");
                assert!(!after.contains("temporary-exception"), "{code}");
                assert!(!after.contains("com.apple.security.network"), "{code}");
                let added: Vec<_> = entitlement_keys(after)
                    .into_iter()
                    .filter(|key| !entitlement_keys(before).contains(key))
                    .collect();
                let mut expected = Vec::new();
                if *code != APPEX {
                    expected.push("com.apple.application-identifier");
                    expected.push("com.apple.developer.team-identifier");
                }
                if variant == Variant::AppStore {
                    expected.push("com.apple.security.application-groups");
                }
                assert_eq!(added, expected, "{code}");
                assert!(
                    entitlement_keys(before)
                        .iter()
                        .all(|key| entitlement_keys(after).contains(key)),
                    "{code}"
                );
            }
        }
        let ad_hoc = committed_entitlements(Variant::Full, false);
        let signed = committed_entitlements(Variant::Full, true);
        for ((code, ad_hoc), (signed_code, signed)) in ad_hoc.into_iter().zip(signed) {
            assert_eq!(code, signed_code);
            check_entitlements(Variant::Full, code, signed, signed)?;
            if code == CLI {
                assert!(signed.is_empty());
                continue;
            }
            // The Share and Shortcuts extensions read no preview group.
            if code == crate::package::share::APPEX || code == crate::package::shortcuts::APPEX {
                assert_eq!(ad_hoc, signed);
                assert!(!signed.contains("application-groups"));
                continue;
            }
            assert_eq!(
                signed
                    .matches("G663WAP3L2.com.stokaro.arcforge.preview")
                    .count(),
                1
            );
            assert!(check_entitlements(Variant::Full, code, ad_hoc, signed).is_err());
            assert!(check_entitlements(Variant::Full, code, signed, ad_hoc).is_err());
        }
        Ok(())
    }

    #[test]
    fn only_the_lsopen_exception_passes() {
        let plist = |extra: &str| {
            format!(
                "<plist version=\"1.0\"><dict><key>com.apple.security.app-sandbox</key><true/><key>com.apple.security.files.user-selected.read-only</key><true/>{extra}</dict></plist>"
            )
        };
        let lsopen =
            "<key>com.apple.security.temporary-exception.sbpl</key><string>(allow lsopen)</string>";
        assert!(check_exceptions(&plist(lsopen)).is_ok());
        // codesign's own layout.
        assert!(
            check_exceptions(&plist(
                "\n\t<key>com.apple.security.temporary-exception.sbpl</key>\n\t<string>(allow lsopen)</string>\n"
            ))
            .is_ok()
        );
        for refused in [
            String::new(),
            "<key>com.apple.security.temporary-exception.sbpl</key><string>(allow default)</string>".to_owned(),
            "<key>com.apple.security.temporary-exception.sbpl</key><array><string>(allow lsopen)</string></array>".to_owned(),
            format!("{lsopen}{lsopen}"),
            format!(
                "{lsopen}<key>com.apple.security.temporary-exception.mach-lookup.global-name</key><array><string>com.example</string></array>"
            ),
            format!(
                "{lsopen}<key>com.apple.security.temporary-exception.apple-events</key><string>com.stokaro.arcforge</string>"
            ),
            format!(
                "{lsopen}<key>com.apple.security.temporary-exception.files.absolute-path.read-only</key><array><string>/</string></array>"
            ),
        ] {
            assert!(check_exceptions(&plist(&refused)).is_err(), "{refused}");
        }
    }
}
