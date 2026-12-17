//! The Spotlight importer inside the direct-download macOS bundles (#104).
//!
//! `ArcForge.app/Contents/PlugIns/ArcForgeSpotlight.mdimporter` holds the
//! `arcforge-spotlight-macos` library as a CFPlugIn. Spotlight loads
//! importers only from `Contents/Library/Spotlight` of an application and
//! from the `Library/Spotlight` folders, so the bundled copy is inactive:
//! ArcForge copies it to `~/Library/Spotlight` when the user installs it
//! from the ArcForge menu, which keeps the integration opt-in. See
//! docs/decisions/spotlight-importer.md.
//!
//! The sandboxed variants have none: a sandboxed app cannot write to
//! `~/Library/Spotlight`.

use std::fs;
use std::path::Path;

use super::quicklook::{CONTENT_TYPES, imported_types_plist};
use crate::Result;
use crate::variant::Variant;

pub(crate) const PACKAGE: &str = "arcforge-spotlight-macos";
/// The library Cargo builds.
pub(crate) const LIBRARY: &str = "libarcforge_spotlight_macos.dylib";
pub(crate) const EXECUTABLE: &str = "ArcForgeSpotlight";
pub(crate) const BUNDLE: &str = "ArcForge.app/Contents/PlugIns/ArcForgeSpotlight.mdimporter";
pub(crate) const BUNDLE_ID: &str = "com.stokaro.arcforge.spotlight";
/// The factory the library exports, and the UUID the CFPlugIn registry
/// knows it by, as in `crates/spotlight-macos/src/macos.rs`.
pub(crate) const FACTORY_FUNCTION: &str = "MetadataImporterPluginFactory";
const FACTORY: &str = "5E2C8A71-3F4B-4D9E-9B61-0C7A1D52E483";
/// `kMDImporterTypeID`.
const IMPORTER_TYPE: &str = "8B08C4BF-415B-11D8-B3F9-0003936726FC";

/// The types macOS's own importer, `/System/Library/Spotlight/
/// Archives.mdimporter`, indexes the entry names of (macOS 27.2). Spotlight
/// prefers it, so ArcForge's importer does not claim them.
pub(crate) const SYSTEM_TYPES: [&str; 6] = [
    "public.zip-archive",
    "com.pkware.zip-archive",
    "public.tar-archive",
    "org.gnu.gnu-zip-tar-archive",
    "public.cpio-archive",
    "com.apple.bom-compressed-cpio",
];

/// The types the importer claims: every type ArcForge opens but those.
pub(crate) fn content_types() -> Vec<&'static str> {
    CONTENT_TYPES
        .into_iter()
        .filter(|content_type| !SYSTEM_TYPES.contains(content_type))
        .collect()
}

/// The files the importer adds to a bundle.
pub(crate) fn bundle_files(variant: Variant) -> Vec<String> {
    if !variant.has_spotlight_importer() {
        return Vec::new();
    }
    vec![
        format!("{BUNDLE}/Contents/Info.plist"),
        format!("{BUNDLE}/Contents/MacOS/{EXECUTABLE}"),
        format!("{BUNDLE}/Contents/_CodeSignature/CodeResources"),
    ]
}

/// The importer's Info.plist. It declares the types ArcForge imports too,
/// so that an installed importer keeps them if the app moves.
pub(crate) fn info_plist(minimum: &str) -> String {
    let version = crate::release::VERSION;
    let numeric_version = version
        .split_once('-')
        .map_or(version, |(number, _)| number);
    let types: String = content_types()
        .iter()
        .map(|content_type| format!("<string>{content_type}</string>"))
        .collect();
    let imported = imported_types_plist(Variant::Full);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>CFBundleDevelopmentRegion</key><string>en</string>\n<key>CFBundleDocumentTypes</key><array><dict><key>CFBundleTypeRole</key><string>MDImporter</string><key>LSItemContentTypes</key><array>{types}</array></dict></array>\n<key>CFBundleExecutable</key><string>{EXECUTABLE}</string>\n<key>CFBundleIdentifier</key><string>{BUNDLE_ID}</string>\n<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>\n<key>CFBundleName</key><string>ArcForge Spotlight Importer</string>\n<key>CFBundlePackageType</key><string>BNDL</string>\n<key>CFBundleShortVersionString</key><string>{numeric_version}</string>\n<key>CFBundleVersion</key><string>{numeric_version}</string>\n<key>CFPlugInDynamicRegistration</key><string>NO</string>\n<key>CFPlugInFactories</key><dict><key>{FACTORY}</key><string>{FACTORY_FUNCTION}</string></dict>\n<key>CFPlugInTypes</key><dict><key>{IMPORTER_TYPE}</key><array><string>{FACTORY}</string></array></dict>\n<key>LSMinimumSystemVersion</key><string>{minimum}</string>\n{imported}</dict></plist>\n"
    )
}

/// Place the importer library and its Info.plist in the staged app.
pub(crate) fn stage(
    binary_dir: &Path,
    staging: &Path,
    target: &crate::release::Target,
) -> Result<()> {
    let source = binary_dir.join(LIBRARY);
    crate::package::verify_packaged_binary(&source, target)?;
    let contents = staging.join(BUNDLE).join("Contents");
    fs::create_dir_all(contents.join("MacOS"))?;
    fs::copy(&source, contents.join("MacOS").join(EXECUTABLE))?;
    fs::write(
        contents.join("Info.plist"),
        info_plist(target.minimum_macos()?),
    )?;
    Ok(())
}

/// Check the delivered importer's Info.plist and that its library exports
/// the factory. This runs on any host.
pub(crate) fn inspect(directory: &Path, target: &crate::release::Target) -> Result<()> {
    let contents = directory.join(BUNDLE).join("Contents");
    let plist = fs::read_to_string(contents.join("Info.plist"))
        .map_err(|error| format!("{BUNDLE}/Contents/Info.plist: {error}"))?;
    let expected = info_plist(target.minimum_macos()?);
    if plist != expected {
        return Err(format!(
            "{BUNDLE}/Contents/Info.plist differs from the one this revision writes; rebuild the package"
        )
        .into());
    }
    // The symbol table names every exported function; a library built
    // without the factory, or another library, lacks the name.
    let library = fs::read(contents.join("MacOS").join(EXECUTABLE))?;
    let symbol = format!("_{FACTORY_FUNCTION}");
    if !library
        .windows(symbol.len())
        .any(|window| window == symbol.as_bytes())
    {
        return Err(format!(
            "{BUNDLE}/Contents/MacOS/{EXECUTABLE} does not export {FACTORY_FUNCTION}"
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_importer_claims_every_archive_type_but_those_macos_indexes() {
        let types = content_types();
        assert_eq!(types.len(), CONTENT_TYPES.len() - SYSTEM_TYPES.len());
        for system in SYSTEM_TYPES {
            assert!(CONTENT_TYPES.contains(&system), "{system}");
            assert!(!types.contains(&system), "{system}");
        }
        for content_type in ["org.7-zip.7-zip-archive", "com.rarlab.rar-archive"] {
            assert!(types.contains(&content_type), "{content_type}");
        }
    }

    #[test]
    fn the_info_plist_names_the_factory_for_the_importer_type() {
        let plist = info_plist("11.0");
        assert!(plist.contains(&format!(
            "<key>CFPlugInFactories</key><dict><key>{FACTORY}</key><string>{FACTORY_FUNCTION}</string></dict>"
        )));
        assert!(plist.contains(&format!(
            "<key>CFPlugInTypes</key><dict><key>{IMPORTER_TYPE}</key><array><string>{FACTORY}</string></array></dict>"
        )));
        assert!(plist.contains("<string>MDImporter</string>"));
        assert!(plist.contains("<key>UTImportedTypeDeclarations</key>"));
        assert!(!plist.contains("<string>public.zip-archive</string>"));
        // The same UUID as the library's factory constant.
        let source = include_str!("../../../crates/spotlight-macos/src/macos.rs");
        let bytes: Vec<String> = FACTORY
            .replace('-', "")
            .as_bytes()
            .chunks(2)
            .map(|pair| format!("0x{}", std::str::from_utf8(pair).unwrap()))
            .collect();
        assert!(
            source.contains(&bytes.join(", ")),
            "the library's FACTORY bytes differ from {FACTORY}"
        );
    }
}
