//! The Windows installer (#59): an MSI built with WiX Toolset 5 from the
//! files of the development bundle. `release/windows/ArcForge.wxs` holds the
//! package; this module generates the file associations from the formats
//! the packaged CLI lists, runs WiX and validates the result. The sibling
//! `explorer_preview` generates the preview handler's registration.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::Result;

/// The WiX release `.config/dotnet-tools.json` pins. WiX 6 and later need
/// the Open Source Maintenance Fee, so the owner chose 5.x (2026-12-09).
pub(crate) const WIX_VERSION: &str = "5.0.2";
/// SHA-256 of `wix.5.0.2.nupkg` from nuget.org.
const WIX_PACKAGE_SHA256: &str = "f30ef0c74e2a986126539c5780be93ac24e8136eaf723b1937b26272703ae173";
pub(crate) const SOURCE: &str = "release/windows/ArcForge.wxs";
/// The UpgradeCode in [`SOURCE`], as the MSI's Property table stores it.
/// Every ArcForge package keeps it, so each version upgrades the last.
pub(crate) const UPGRADE_CODE: &str = "{3A54B8F6-9669-4567-A390-A9CC07B4AE19}";
/// The bundle file the installer leaves out: it describes the ZIP.
pub(crate) const EXCLUDED: &[&str] = &["DEVELOPMENT-BUNDLE.txt"];
/// The Windows Installer architecture of each Windows target.
pub(crate) fn architecture(target: &str) -> Result<&'static str> {
    match target {
        "x86_64-pc-windows-msvc" => Ok("x64"),
        "aarch64-pc-windows-msvc" => Ok("arm64"),
        _ => Err(format!("{target} has no Windows installer").into()),
    }
}

/// One ProgID: a format ArcForge reads and the extensions it claims.
#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Association {
    pub prog_id: String,
    /// The format whose document icon its files have.
    pub icon: String,
    pub type_name: String,
    pub extensions: Vec<String>,
    pub extract: bool,
    /// Only formats backed by an in-process positioned reader. This
    /// command has a smaller scope than the general Extract action.
    pub open_as_folder: bool,
    pub test: bool,
    /// Whether File Explorer's preview pane shows its files with ArcForge. A
    /// package of an app is left to the programs for it.
    pub preview: bool,
}

/// The type names of formats that are packages of software rather than
/// archives.
const PACKAGES: &[(&str, &str)] = &[
    ("deb", "Debian package"),
    ("rpm", "RPM package"),
    ("pkg", "macOS installer package"),
];

/// Statuses of an operation ArcForge ships (docs/format-matrix.md).
const SHIPPED: &[&str] = &["verified", "partial", "experimental"];

/// Windows opens these through the installer, executable loader, mount,
/// help, browser or mail handlers. Reading them inside an archive manager
/// is separate from registering a handler for a double click in Explorer.
const RESERVED_TYPES: &str = include_str!("../../../release/windows/reserved-types.txt");

/// The formats ArcForge can list, from `afc formats --json`.
/// Only shipped formats are associated: a planned format never appears
/// in Open with.
pub(crate) fn associations(formats: &Value) -> Result<Vec<Association>> {
    let rows = formats["data"]["formats"]
        .as_array()
        .ok_or("afc formats --json has no data.formats")?;
    let mut associations = Vec::new();
    let mut seen = BTreeSet::new();
    for row in rows {
        let ships = |name| {
            row["operations"].as_array().is_some_and(|operations| {
                operations.iter().any(|operation| {
                    operation["operation"] == name
                        && operation["status"]
                            .as_str()
                            .is_some_and(|status| SHIPPED.contains(&status))
                })
            })
        };
        let extensions: Vec<String> = row["extensions"]
            .as_array()
            .map(|values| {
                values
                    .iter()
                    .filter_map(|value| value.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        if !ships("list") || extensions.is_empty() {
            continue;
        }
        let id = row["id"].as_str().ok_or("format without id")?;
        let label = row["label"].as_str().ok_or("format without label")?;
        let prog_id = format!(
            "ArcForge.{}",
            id.chars()
                .filter(char::is_ascii_alphanumeric)
                .collect::<String>()
        );
        if prog_id.len() > 39 || prog_id.len() == "ArcForge.".len() {
            return Err(format!("format {id:?} gives an invalid ProgID {prog_id:?}").into());
        }
        // The label goes unescaped into a WiX attribute and an MSI
        // formatted value, where `&`, quotes, `<` and brackets mean
        // something; a percent sign means something only inside brackets,
        // and a plus sign nothing.
        if !label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " .()-%+".contains(c))
        {
            return Err(format!("format label {label:?} is not a plain type name").into());
        }
        let package = PACKAGES.iter().find(|(package, _)| *package == id);
        let type_name = match (label.strip_suffix(" stream"), package) {
            (Some(compressor), _) => format!("{compressor} compressed file"),
            (None, Some((_, name))) => (*name).to_owned(),
            (None, None) => format!("{label} archive"),
        };
        for extension in &extensions {
            if extension.is_empty()
                || extension.len() > 16
                || !extension.chars().all(|c| c.is_ascii_alphanumeric())
            {
                return Err(format!("format {id:?} has an invalid extension {extension:?}").into());
            }
            if !seen.insert(extension.to_ascii_lowercase()) {
                return Err(format!("extension .{extension} belongs to two formats").into());
            }
        }
        if associations
            .iter()
            .any(|association: &Association| association.prog_id == prog_id)
        {
            return Err(format!("two formats give the ProgID {prog_id}").into());
        }
        associations.push(Association {
            prog_id,
            icon: id.to_owned(),
            type_name,
            extensions,
            extract: ships("raw_extract"),
            open_as_folder: ships("raw_extract")
                && matches!(
                    id,
                    "zip" | "zip64" | "7z" | "tar-ustar" | "tar-gnu" | "tar-pax"
                ),
            test: ships("test"),
            preview: true,
        });
    }
    for package in formats["data"]["packages"].as_array().into_iter().flatten() {
        let association = package_association(package, &associations)?;
        for extension in &association.extensions {
            if !seen.insert(extension.to_ascii_lowercase()) {
                return Err(format!("extension .{extension} belongs to two formats").into());
            }
        }
        associations.push(association);
    }
    // Filter after validating both ordinary formats and package aliases.
    // The same list drives capabilities, verbs, Open With and previews.
    associations.retain_mut(|association| {
        association.extensions.retain(|extension| {
            !RESERVED_TYPES
                .lines()
                .any(|name| extension.eq_ignore_ascii_case(name))
        });
        !association.extensions.is_empty()
    });
    if associations.is_empty() {
        return Err("afc lists no format suitable for Explorer".into());
    }
    Ok(associations)
}

/// A ProgID for files that hold an archive under another name, such as an
/// XAPK (#1053). They get the actions, the icon and the preview of the format
/// in them.
fn package_association(package: &Value, formats: &[Association]) -> Result<Association> {
    let text = |name: &str| {
        package[name]
            .as_str()
            .filter(|text| {
                !text.is_empty()
                    && text
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || " -".contains(c))
            })
            .ok_or_else(|| format!("a package has no plain {name}: {package}"))
    };
    let format = text("format")?;
    let holds = formats
        .iter()
        .find(|association| association.icon == format)
        .ok_or_else(|| format!("no readable format {format} for a package"))?;
    let id: String = text("id")?
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let extensions = package["extensions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|extension| {
            extension
                .as_str()
                .filter(|text| {
                    (1..=16).contains(&text.len())
                        && text.chars().all(|c| c.is_ascii_alphanumeric())
                })
                .map(str::to_owned)
                .ok_or_else(|| format!("a package has an invalid extension: {package}"))
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let prog_id = format!("ArcForge.{id}");
    if prog_id.len() > 39
        || extensions.is_empty()
        || formats.iter().any(|known| known.prog_id == prog_id)
    {
        return Err(format!("a package gives no ProgID of its own: {package}").into());
    }
    Ok(Association {
        prog_id,
        icon: format.to_owned(),
        type_name: text("label")?.to_owned(),
        extensions,
        extract: holds.extract,
        open_as_folder: holds.open_as_folder,
        test: holds.test,
        preview: holds.preview,
    })
}

/// The WiX fragment that registers ArcForge for Open with, Default Apps
/// and App Paths. It never writes an extension's default value or a
/// `UserChoice` key: the default app stays the user's choice.
///
/// `Capabilities` is what offers ArcForge for every type. An extension's
/// `OpenWithProgids` makes it the program of a type that has none, but where
/// the type has a class default and the user never chose, a second ProgID
/// there makes Windows drop that default with its icon and type name
/// (#748). Windows 11 opens `.7z`, `.rar`, `.tar` and others through such a
/// default. Two searches read the default the user and the machine have,
/// and each extension is a component of its own that is left out when there
/// is one. A repair or an upgrade looks again.
pub(crate) fn associations_source(associations: &[Association]) -> Result<String> {
    // [INSTALLFOLDER] rather than [#ArcForgeExe]: a file reference from
    // another component trips ICE69, and the path is the same.
    const EXECUTABLE: &str = "&quot;[INSTALLFOLDER]arcforge.exe&quot;";
    let open = format!("{EXECUTABLE} -- &quot;%1&quot;");
    let icon = format!("{EXECUTABLE},0");
    let mut types = String::new();
    let mut capabilities = String::new();
    let mut prog_ids = String::new();
    let mut searches = String::new();
    let mut listed = String::new();
    let mut explorer_actions = explorer_verb(
        "AllFilesystemObjects",
        "Compress",
        "Compress with ArcForge…",
        "--compress",
        &icon,
        EXECUTABLE,
    );
    for association in associations {
        let prog_id = &association.prog_id;
        let resource = super::icons::windows_resource(&association.icon)
            .ok_or_else(|| format!("no document icon for {prog_id}"))?;
        let suffix = resource
            .checked_sub(100)
            .filter(|v| (1..=99).contains(v))
            .ok_or_else(|| format!("invalid icon series for {prog_id}"))?;
        prog_ids.push_str(&format!(
            r#"        <RegistryKey Root="HKMU" Key="Software\Classes\{prog_id}" ForceDeleteOnUninstall="yes">
          <RegistryValue Type="string" Value="{}" />
          <RegistryValue Key="DefaultIcon" Type="string" Value="{EXECUTABLE},-[IconSeries]{suffix:02}" />
          <RegistryValue Key="shell\open\command" Type="string" Value="{open}" />
        </RegistryKey>
"#,
            association.type_name
        ));
        for extension in &association.extensions {
            let file_type = format!("SystemFileAssociations\\.{extension}");
            for (supported, name, label, flag) in [
                (
                    association.open_as_folder,
                    "OpenAsFolder",
                    "Open as folder with ArcForge",
                    "--open-as-folder",
                ),
                (
                    association.extract,
                    "Extract",
                    "Extract with ArcForge…",
                    "--extract-archive",
                ),
                (
                    association.test,
                    "Test",
                    "Test with ArcForge",
                    "--test-archive",
                ),
            ] {
                if supported {
                    explorer_actions.push_str(&explorer_verb(
                        &file_type, name, label, flag, &icon, EXECUTABLE,
                    ));
                }
            }
            types.push_str(&format!(
                "          <RegistryValue Key=\"SupportedTypes\" Name=\".{extension}\" Type=\"string\" Value=\"\" />\n"
            ));
            capabilities.push_str(&format!(
                "          <RegistryValue Key=\"FileAssociations\" Name=\".{extension}\" Type=\"string\" Value=\"{prog_id}\" />\n"
            ));
            let id = extension.to_ascii_lowercase();
            let upper = extension.to_ascii_uppercase();
            let user = format!("ARCFORGE_DEFAULT_USER_{upper}");
            let machine = format!("ARCFORGE_DEFAULT_MACHINE_{upper}");
            searches.push_str(&format!(
                r#"    <Property Id="{user}" Secure="yes">
      <RegistrySearch Id="DefaultUser_{id}" Root="HKCU" Key="Software\Classes\.{extension}" Type="raw" />
    </Property>
    <Property Id="{machine}" Secure="yes">
      <RegistrySearch Id="DefaultMachine_{id}" Root="HKLM" Key="Software\Classes\.{extension}" Type="raw" Bitness="always64" />
    </Property>
"#
            ));
            listed.push_str(&format!(
                r#"      <Component Id="OpenWith_{id}" Transitive="yes" Condition="NOT {user} AND NOT {machine}">
        <RegistryValue Root="HKMU" Key="Software\Classes\.{extension}\OpenWithProgids" Name="{prog_id}" Type="string" Value="" KeyPath="yes" />
      </Component>
"#
            ));
        }
    }
    Ok(format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<!-- Generated by cargo xtask package from the formats the packaged
     afc lists (#59). Do not edit. -->
<Wix xmlns="http://wixtoolset.org/schemas/v4/wxs">
  <Fragment>
{searches}    <ComponentGroup Id="Associations" Directory="INSTALLFOLDER">
      <Component Id="Associations">
        <RegistryValue Root="HKMU" Key="Software\Stokaro\ArcForge" Name="Associations" Type="integer" Value="1" KeyPath="yes" />
        <!-- The name and icon Open with shows for arcforge.exe, and the
             types it lists the program for. Windows creates this key
             itself when the user browses to a portable arcforge.exe, and
             the user's default for a type may name it, so the package adds
             no open command there and removes only its own values. -->
        <RegistryKey Root="HKMU" Key="Software\Classes\Applications\arcforge.exe">
          <RegistryValue Name="FriendlyAppName" Type="string" Value="ArcForge" />
          <RegistryValue Key="DefaultIcon" Type="string" Value="{icon}" />
{types}        </RegistryKey>
        <!-- Default apps in Settings offers ArcForge; the user chooses. -->
        <RegistryKey Root="HKMU" Key="Software\Stokaro\ArcForge\Capabilities" ForceDeleteOnUninstall="yes">
          <RegistryValue Name="ApplicationName" Type="string" Value="ArcForge" />
          <RegistryValue Name="ApplicationDescription" Type="string" Value="Browse, preview, create and extract archives." />
          <RegistryValue Name="ApplicationIcon" Type="string" Value="{icon}" />
{capabilities}        </RegistryKey>
        <RegistryValue Root="HKMU" Key="Software\RegisteredApplications" Name="ArcForge" Type="string" Value="Software\Stokaro\ArcForge\Capabilities" />
        <!-- Run and Start find arcforge without PATH. -->
        <RegistryKey Root="HKMU" Key="Software\Microsoft\Windows\CurrentVersion\App Paths\arcforge.exe" ForceDeleteOnUninstall="yes">
          <RegistryValue Type="string" Value="[INSTALLFOLDER]arcforge.exe" />
        </RegistryKey>
        <!-- A ProgID per format, which Capabilities names for its extensions. -->
{prog_ids}{explorer_actions}      </Component>
      <!-- The program of a type that has none. A second ProgID would take the
           name, the icon and the program from a type that has a default. -->
{listed}    </ComponentGroup>
  </Fragment>
</Wix>
"#
    ))
}

fn explorer_verb(
    file_type: &str,
    name: &str,
    label: &str,
    flag: &str,
    icon: &str,
    executable: &str,
) -> String {
    format!(
        r#"        <RegistryKey Root="HKMU" Key="Software\Classes\{file_type}\shell\ArcForge.{name}" ForceDeleteOnUninstall="yes">
          <RegistryValue Type="string" Value="{label}" />
          <RegistryValue Name="Icon" Type="string" Value="{icon}" />
          <RegistryValue Name="MultiSelectModel" Type="string" Value="Single" />
          <RegistryValue Name="NeverDefault" Type="string" Value="" />
          <RegistryValue Key="command" Type="string" Value="{executable} {flag} -- &quot;%1&quot;" />
        </RegistryKey>
"#
    )
}

/// The MSI ProductVersion for a Cargo version: its numeric part, within
/// the 255.255.65535 Windows Installer allows.
pub(crate) fn product_version(version: &str) -> Result<String> {
    let numeric = version.split(['-', '+']).next().unwrap_or_default();
    let parts: Vec<_> = numeric.split('.').collect();
    let limits = [255_u32, 255, 65_535];
    if parts.len() != 3
        || parts
            .iter()
            .zip(limits)
            .any(|(part, limit)| part.parse::<u32>().map_or(true, |value| value > limit))
    {
        return Err(format!("{version} has no Windows Installer ProductVersion").into());
    }
    Ok(numeric.to_owned())
}

/// What a lifecycle-check package adds to the release package.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Variant {
    /// A lower version with one more file, which the upgrade must remove.
    pub older: bool,
    /// A deferred custom action that fails after the files are written.
    pub failure: bool,
}

/// The files one package is made of.
pub(crate) struct Sources<'a> {
    /// The package authoring, `release/windows/ArcForge.wxs`.
    pub package: &'a Path,
    /// The generated association fragment.
    pub associations: &'a Path,
    /// The generated registration of the Explorer preview handler.
    pub explorer_preview: &'a Path,
    /// The staged bundle whose files the package installs.
    pub payload: &'a Path,
    /// The `arcforge.exe` it installs: the bundle's, or another build's.
    pub application: &'a Path,
    /// The `arcforge_preview.dll` it installs, likewise.
    pub preview_library: &'a Path,
    pub icon: &'a Path,
}

/// The `wix build` arguments for one package.
pub(crate) fn build_arguments(
    target: &str,
    sources: &Sources<'_>,
    version: &str,
    variant: Variant,
    output: &Path,
) -> Result<Vec<OsString>> {
    let mut arguments: Vec<OsString> = vec![
        "build".into(),
        "-nologo".into(),
        "-arch".into(),
        architecture(target)?.into(),
        "-pdbtype".into(),
        "none".into(),
    ];
    let mut define = |name: &str, value: &std::ffi::OsStr| {
        let mut definition = OsString::from(format!("{name}="));
        definition.push(value);
        arguments.push("-d".into());
        arguments.push(definition);
    };
    define("PayloadDir", sources.payload.as_os_str());
    define("ApplicationExe", sources.application.as_os_str());
    define("PreviewLibrary", sources.preview_library.as_os_str());
    define("IconFile", sources.icon.as_os_str());
    define("ProductVersion", version.as_ref());
    if variant.older {
        define("ArcForgeTestOlder", "1".as_ref());
    }
    if variant.failure {
        define("ArcForgeTestFailure", "1".as_ref());
    }
    arguments.extend([
        sources.package.into(),
        sources.associations.into(),
        sources.explorer_preview.into(),
        "-o".into(),
        output.into(),
    ]);
    Ok(arguments)
}

fn dotnet(root: &Path) -> Command {
    let mut command = Command::new("dotnet");
    command.current_dir(root);
    command.env("DOTNET_CLI_TELEMETRY_OPTOUT", "1");
    command.env("DOTNET_NOLOGO", "1");
    command
}

/// Restore the pinned WiX tool and check the package nuget.org served.
fn restore_wix(root: &Path) -> Result<()> {
    crate::run(dotnet(root).args(["tool", "restore"]))?;
    let output = dotnet(root)
        .args(["nuget", "locals", "global-packages", "--list"])
        .output()?;
    if !output.status.success() {
        return Err("dotnet nuget locals failed".into());
    }
    let stdout = String::from_utf8(output.stdout)?;
    let packages = stdout
        .lines()
        .find_map(|line| line.trim().strip_prefix("global-packages:"))
        .map(|path| PathBuf::from(path.trim()))
        .ok_or("dotnet did not report its global packages folder")?;
    let package = packages
        .join("wix")
        .join(WIX_VERSION)
        .join(format!("wix.{WIX_VERSION}.nupkg"));
    let digest = super::hash_file(&package)?;
    if digest != WIX_PACKAGE_SHA256 {
        return Err(format!(
            "{} has SHA-256 {digest}, not the pinned {WIX_PACKAGE_SHA256}",
            package.display()
        )
        .into());
    }
    let extracted = package.parent().ok_or("the WiX package has no folder")?;
    verify_extracted_tool(&package, extracted)
}

/// `dotnet tool run` loads the files NuGet extracted from the package, not
/// the package itself, so each file under `tools/` must equal the pinned
/// package's entry, and no other file may be there.
pub(crate) fn verify_extracted_tool(package: &Path, extracted: &Path) -> Result<()> {
    let expected = tool_entries(package)?;
    if expected.is_empty() {
        return Err(format!("{} has no tools folder", package.display()).into());
    }
    let mut actual = BTreeMap::new();
    let tools = extracted.join("tools");
    let mut folders = vec![tools.clone()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                folders.push(path);
                continue;
            }
            let relative = path
                .strip_prefix(extracted)?
                .iter()
                .map(|part| part.to_str().ok_or("non-UTF-8 name in the WiX tool"))
                .collect::<std::result::Result<Vec<_>, _>>()?
                .join("/");
            actual.insert(relative, super::hash_file(&path)?);
        }
    }
    if actual != expected {
        let differing: Vec<_> = expected
            .keys()
            .chain(actual.keys())
            .filter(|name| expected.get(*name) != actual.get(*name))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .take(8)
            .collect();
        return Err(format!(
            "the extracted WiX tool in {} differs from the pinned package: {differing:?}",
            extracted.display()
        )
        .into());
    }
    Ok(())
}

/// A NuGet package entry's name as NuGet extracts it: NuGet escapes a
/// file name in the package as a URI path, a space as `%20` and `+` as
/// `%2B`, and unescapes it when it extracts the package.
fn unescape_entry_name(name: &str) -> Result<String> {
    let bytes = name.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escaped = (bytes[index] == b'%')
            .then(|| bytes.get(index + 1..index + 3))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        if let Some(byte) = escaped {
            decoded.push(byte);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded)
        .map_err(|_| format!("the package entry {name} does not unescape to UTF-8").into())
}

/// The SHA-256 of each file under `tools/` in a NuGet package, by the
/// name NuGet extracts it to.
fn tool_entries(package: &Path) -> Result<BTreeMap<String, String>> {
    use sha2::{Digest, Sha256};

    let mut archive = zip::ZipArchive::new(fs::File::open(package)?)?;
    let mut entries = BTreeMap::new();
    for index in 0..archive.len() {
        // Raw, as xtask's zip has no Deflate backend; flate2 inflates.
        let entry = archive.by_index_raw(index)?;
        let name = unescape_entry_name(&entry.name()?)?;
        if !name.starts_with("tools/") || name.ends_with('/') {
            continue;
        }
        let method = entry.compression();
        let mut reader: Box<dyn Read + '_> = if method == zip::CompressionMethod::Stored {
            Box::new(entry)
        } else if method == zip::CompressionMethod::DEFLATE {
            Box::new(flate2::read::DeflateDecoder::new(entry))
        } else {
            return Err(format!("{name} uses {method:?} compression").into());
        };
        let mut hash = Sha256::new();
        let mut buffer = [0_u8; 64 * 1024];
        loop {
            let count = reader.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            hash.update(&buffer[..count]);
        }
        if entries
            .insert(name.clone(), format!("{:x}", hash.finalize()))
            .is_some()
        {
            return Err(format!("{name} appears twice in {}", package.display()).into());
        }
    }
    Ok(entries)
}

/// The associations for the formats `cli` lists.
pub(crate) fn listed_associations(cli: &Path) -> Result<Vec<Association>> {
    let output = Command::new(cli).args(["formats", "--json"]).output()?;
    if !output.status.success() {
        return Err(format!("{} formats --json failed", cli.display()).into());
    }
    associations(&serde_json::from_slice(&output.stdout)?)
}

// ICE validates the database for Windows Installer. Also open it with the
// reader about to ship. A raw compound listing would hide a broken installer.
fn check_installer_listing(record: &Value, app: u64, cli: u64) -> Result<()> {
    let data = &record["data"];
    if record["kind"] != "list" || data["capabilities"]["id"] != "msi" {
        return Err("the packaged CLI did not recognize its Windows installer".into());
    }
    let entries = data["entries"]
        .as_array()
        .ok_or("missing installer entries")?;
    for (name, size) in [("arcforge.exe", app), ("afc.exe", cli)] {
        let path = format!("Files/PFiles64/ArcForge/{name}");
        let mut files = entries.iter().filter(|e| e["name"]["display"] == path);
        if !files
            .next()
            .is_some_and(|e| e["kind"] == "file" && e["size"] == size)
            || files.next().is_some()
        {
            return Err(format!("expected one {path} of {size} bytes in the installer").into());
        }
    }
    Ok(())
}

/// Build and validate one MSI from the bundle files in `payload`.
pub(crate) fn build(
    root: &Path,
    target: &str,
    payload: &Path,
    cli: &Path,
    variant: Variant,
    version: &str,
    output: &Path,
) -> Result<()> {
    if !cfg!(windows) {
        return Err("WiX builds an MSI only on Windows; package Windows targets there".into());
    }
    restore_wix(root)?;
    let work = output.with_extension("wix");
    if work.exists() {
        fs::remove_dir_all(&work)?;
    }
    fs::create_dir_all(&work)?;
    let listed = listed_associations(cli)?;
    let associations = work.join("Associations.wxs");
    fs::write(&associations, associations_source(&listed)?)?;
    let explorer_preview = work.join("ExplorerPreview.wxs");
    fs::write(&explorer_preview, super::explorer_preview::source(&listed))?;
    let mut application = payload.join("arcforge.exe");
    let mut preview_library = payload.join(super::explorer_preview::LIBRARY);
    if variant.older {
        // Different builds of the program and the preview handler, as in a
        // real older release: the upgrade must replace the files, also
        // while the window or Explorer's preview host has them open. The
        // loader ignores bytes after the image.
        for file in [&mut application, &mut preview_library] {
            let mut bytes = fs::read(&*file)?;
            bytes.extend_from_slice(b"\0ArcForge lifecycle check: older build\0");
            let name = file.file_name().ok_or("invalid payload file")?;
            *file = work.join(name);
            fs::write(&*file, bytes)?;
        }
    }
    // WiX picks its backend by the extension, so the partial file keeps .msi.
    let partial = output.with_extension("partial.msi");
    crate::release::remove_if_present(&partial)?;
    let arguments = build_arguments(
        target,
        &Sources {
            package: &root.join(SOURCE),
            associations: &associations,
            explorer_preview: &explorer_preview,
            payload,
            application: &application,
            preview_library: &preview_library,
            icon: &root.join("assets/brand/ArcForge.ico"),
        },
        version,
        variant,
        &partial,
    )?;
    crate::run(
        dotnet(root)
            .args(["tool", "run", "wix", "--"])
            .args(&arguments)
            .args(["-intermediateFolder"])
            .arg(work.join("obj")),
    )?;
    // Windows Installer's own consistency evaluators (ICE), less two that
    // misread deliberate choices: ICE57 takes the Start menu shortcut of a
    // per-user-or-machine package for per-user data under an HKMU key
    // path, and ICE61 flags AllowSameVersionUpgrades.
    crate::run(
        dotnet(root)
            .args(["tool", "run", "wix", "--", "msi", "validate", "-nologo"])
            .args(["-sice", "ICE57", "-sice", "ICE61"])
            .args(["-intermediateFolder"])
            .arg(work.join("validate"))
            .arg(&partial),
    )?;
    let listing = Command::new(cli)
        .arg("list")
        .arg(&partial)
        .arg("--json")
        .output()?;
    if !listing.status.success() {
        return Err(format!(
            "the packaged CLI could not list its own MSI: {}",
            String::from_utf8_lossy(&listing.stderr)
        )
        .into());
    }
    check_installer_listing(
        &serde_json::from_slice(&listing.stdout)?,
        fs::metadata(&application)?.len(),
        fs::metadata(cli)?.len(),
    )?;
    crate::release::remove_if_present(output)?;
    fs::rename(&partial, output)?;
    fs::remove_dir_all(&work)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn format(id: &str, label: &str, extensions: &[&str], list: &str) -> Value {
        json!({
            "id": id,
            "label": label,
            "extensions": extensions,
            "operations": [
                {"operation": "detect", "status": "verified"},
                {"operation": "list", "status": list},
            ],
        })
    }

    fn listing(formats: Vec<Value>) -> Value {
        json!({"kind": "formats", "data": {"formats": formats}})
    }

    #[test]
    fn package_requires_the_installers_logical_executables() {
        let listing = json!({
            "kind": "list",
            "data": {
                "capabilities": {"id": "msi"},
                "entries": [
                    {"kind": "file", "name": {"display": "Files/PFiles64/ArcForge/arcforge.exe"}, "size": 20},
                    {"kind": "file", "name": {"display": "Files/PFiles64/ArcForge/afc.exe"}, "size": 10}
                ]
            }
        });
        assert!(check_installer_listing(&listing, 20, 10).is_ok());
        assert!(check_installer_listing(&listing, 21, 10).is_err());
        let mut raw = listing.clone();
        raw["data"]["entries"][0]["name"]["display"] = json!("Raw storage/arcforge.exe");
        assert!(check_installer_listing(&raw, 20, 10).is_err());
        let mut missing = listing.clone();
        missing["data"]["entries"][1]["kind"] = json!("directory");
        assert!(check_installer_listing(&missing, 20, 10).is_err());
        let mut wrong = listing;
        wrong["data"]["capabilities"]["id"] = json!("ole-cfb");
        assert!(check_installer_listing(&wrong, 20, 10).is_err());
    }

    #[test]
    fn bundled_lha_includes_both_preview_extensions() -> Result<()> {
        let mut lha = format("lha", "LHA", &["lzh", "lha"], "partial");
        lha["provider"] = json!("lha-rs");
        let listed = associations(&json!({"data": {
            "formats":[lha],
        }}))?;
        let source = super::super::explorer_preview::source(&listed);
        assert!(source.contains("PreviewUser_lzh"), "{source}");
        assert!(source.contains("PreviewUser_lha"), "{source}");
        Ok(())
    }

    #[test]
    fn product_names_with_a_percent_or_plus_sign_are_type_names_but_markup_is_not() -> Result<()> {
        let alcohol = associations(&listing(vec![format(
            "mds",
            "Alcohol 120% image",
            &["mds"],
            "verified",
        )]))?;
        assert_eq!(alcohol[0].type_name, "Alcohol 120% image archive");
        let hfs = associations(&listing(vec![format(
            "hfsplus",
            "HFS+ volume",
            &["hfsplus"],
            "verified",
        )]))?;
        assert_eq!(hfs[0].type_name, "HFS+ volume archive");
        for label in [
            "Tom & Jerry",
            "A \"quoted\" name",
            "[ProgramFilesFolder]",
            "<b>",
        ] {
            let error = associations(&listing(vec![format("x", label, &["x"], "verified")]))
                .unwrap_err()
                .to_string();
            assert!(error.contains("not a plain type name"), "{label}: {error}");
        }
        Ok(())
    }

    #[test]
    fn associations_cover_every_shipped_readable_format_only() -> Result<()> {
        let formats = listing(vec![
            format("zip", "ZIP", &["zip"], "verified"),
            format("tar-ustar", "TAR (USTAR)", &["tar", "tgz"], "partial"),
            format("lzma-alone", "LZMA (.lzma) stream", &["lzma"], "partial"),
            format(
                "compress",
                "Unix compress (.Z) stream",
                &["Z"],
                "experimental",
            ),
            format("iso", "ISO 9660", &["iso"], "planned"),
            format("arj", "ARJ", &["arj"], "unsupported"),
            format("pkg", "PKG", &["pkg"], "partial"),
            json!({"id": "zip64", "label": "ZIP64", "operations": []}),
        ]);
        let associations = associations(&formats)?;
        assert_eq!(
            associations
                .iter()
                .map(|association| (
                    association.prog_id.as_str(),
                    association.type_name.as_str(),
                    association.extensions.join(",")
                ))
                .collect::<Vec<_>>(),
            [
                ("ArcForge.zip", "ZIP archive", "zip".to_owned()),
                (
                    "ArcForge.tarustar",
                    "TAR (USTAR) archive",
                    "tar,tgz".to_owned()
                ),
                (
                    "ArcForge.lzmaalone",
                    "LZMA (.lzma) compressed file",
                    "lzma".to_owned()
                ),
                (
                    "ArcForge.compress",
                    "Unix compress (.Z) compressed file",
                    "Z".to_owned()
                ),
                ("ArcForge.pkg", "macOS installer package", "pkg".to_owned()),
            ]
        );
        Ok(())
    }

    #[test]
    fn listing_a_windows_package_or_document_does_not_claim_its_type() -> Result<()> {
        let formats = listing(vec![
            format("zip", "ZIP", &["zip", "MSI", "msix"], "verified"),
            format("msi", "Installer", &["msm", "msp"], "verified"),
            format("iso", "ISO", &["iso", "img", "vhd", "vhdx"], "partial"),
            format("chm", "Help", &["chm", "eml", "mhtml", "mht"], "verified"),
        ]);
        let items = associations(&formats)?;
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].extensions, ["zip"]);
        let xml = associations_source(&items)?.to_ascii_lowercase();
        assert!(xml.contains(r"classes\.zip\openwithprogids"));
        assert!(!xml.contains(".msi"));
        assert!(!xml.contains("arcforge.msi"));
        Ok(())
    }

    #[test]
    fn associations_reject_ambiguous_or_unsafe_registrations() {
        for formats in [
            vec![
                format("zip", "ZIP", &["zip"], "verified"),
                format("zipx", "ZIPX", &["ZIP"], "partial"),
            ],
            vec![format("zip", "ZIP", &["zip\\..\\x"], "verified")],
            vec![format("zip", "ZIP", &[""], "verified")],
            vec![format("zip", "ZIP [x]", &["zip"], "verified")],
            vec![format("zip", "ZIP \"x\"", &["zip"], "verified")],
            vec![format("--", "ZIP", &["zip"], "verified")],
            vec![
                format("t-ar", "TAR", &["tar"], "verified"),
                format("ta-r", "TAR", &["tbz"], "verified"),
            ],
            vec![format("iso", "ISO", &["iso"], "planned")],
        ] {
            assert!(
                associations(&listing(formats.clone())).is_err(),
                "{formats:?}"
            );
        }
        assert!(associations(&json!({"data": {}})).is_err());
    }

    /// An XAPK is a ZIP file under a name of its own (#1053).
    #[test]
    fn packages_have_a_type_of_their_own_with_the_actions_of_their_format() -> Result<()> {
        let mut zip = format("zip", "ZIP", &["zip"], "verified");
        zip["operations"].as_array_mut().unwrap().extend([
            json!({"operation": "raw_extract", "status": "verified"}),
            json!({"operation": "test", "status": "verified"}),
        ]);
        let mut formats = listing(vec![zip]);
        let package = |id: &str, format: &str, extensions: &[&str]| json!({"id": id, "label": "Android package", "format": format, "extensions": extensions});
        formats["data"]["packages"] = json!([package("android-packages", "zip", &["apk", "xapk"])]);
        let associations = associations(&formats)?;
        assert_eq!(associations.len(), 2);
        let android = &associations[1];
        assert_eq!(android.prog_id, "ArcForge.androidpackages");
        assert_eq!(android.type_name, "Android package");
        assert!(android.extract && android.open_as_folder && android.test && android.preview);
        let previews = super::super::explorer_preview::source(&associations);
        for extension in ["zip", "apk", "xapk"] {
            for scope in ["User", "Machine"] {
                let id = format!("Preview{scope}_{extension}\"");
                assert!(previews.contains(&id), "missing {id}\n{previews}");
            }
        }
        let source = associations_source(&associations)?;
        for expected in [
            r#"Key="Software\Classes\.apk\OpenWithProgids" Name="ArcForge.androidpackages""#,
            r#"Key="FileAssociations" Name=".xapk" Type="string" Value="ArcForge.androidpackages""#,
            r#"<RegistryValue Type="string" Value="Android package" />"#,
            r#"SystemFileAssociations\.apk\shell\ArcForge.Extract"#,
        ] {
            assert!(source.contains(expected), "missing {expected}\n{source}");
        }
        for wrong in [
            package("android-packages", "7z", &["xapk"]),
            package("android-packages", "zip", &["zip"]),
            package("android-packages", "zip", &["x.k"]),
            package("android-packages", "zip", &[]),
            package("zip", "zip", &["xapk"]),
        ] {
            formats["data"]["packages"] = json!([wrong.clone()]);
            assert!(super::associations(&formats).is_err(), "{wrong}");
        }
        Ok(())
    }

    #[test]
    fn the_association_fragment_offers_open_with_and_never_takes_the_default() {
        let source = associations_source(&[
            Association {
                prog_id: "ArcForge.zip".into(),
                icon: "zip".into(),
                type_name: "ZIP archive".into(),
                extensions: vec!["zip".into()],
                extract: true,
                open_as_folder: true,
                test: true,
                preview: true,
            },
            Association {
                prog_id: "ArcForge.tarustar".into(),
                icon: "tar-ustar".into(),
                type_name: "TAR (USTAR) archive".into(),
                extensions: vec!["tar".into(), "tgz".into()],
                extract: true,
                open_as_folder: true,
                test: false,
                preview: true,
            },
        ])
        .unwrap();
        for expected in [
            r#"Key="Software\Classes\.zip\OpenWithProgids" Name="ArcForge.zip""#,
            r#"Key="Software\Classes\.tgz\OpenWithProgids" Name="ArcForge.tarustar""#,
            r#"Key="Software\Classes\ArcForge.zip" ForceDeleteOnUninstall="yes""#,
            r#"<RegistryValue Type="string" Value="TAR (USTAR) archive" />"#,
            r#"Value="&quot;[INSTALLFOLDER]arcforge.exe&quot; -- &quot;%1&quot;""#,
            r#"Key="DefaultIcon" Type="string" Value="&quot;[INSTALLFOLDER]arcforge.exe&quot;,-[IconSeries]01""#,
            r#"Key="DefaultIcon" Type="string" Value="&quot;[INSTALLFOLDER]arcforge.exe&quot;,-[IconSeries]03""#,
            r#"Key="SupportedTypes" Name=".tar""#,
            r#"Key="FileAssociations" Name=".tgz" Type="string" Value="ArcForge.tarustar""#,
            r#"SystemFileAssociations\.tar\shell\ArcForge.OpenAsFolder"#,
            r#"SystemFileAssociations\.tgz\shell\ArcForge.OpenAsFolder"#,
            r#"Key="Software\RegisteredApplications" Name="ArcForge""#,
        ] {
            assert!(source.contains(expected), "missing {expected}\n{source}");
        }
        // Every write goes to HKMU: HKCU per user, HKLM per machine.
        let writes = |line: &&str| line.contains("Root=") && !line.contains("<RegistrySearch");
        for line in source.lines().filter(writes) {
            assert!(line.contains(r#"Root="HKMU""#), "{line}");
        }
        // An extension key gets only an OpenWithProgids value: no default
        // value, no UserChoice, no OpenWithList.
        for line in source.lines().filter(writes) {
            assert!(
                !line.contains(r"Classes\.") || line.contains(r"\OpenWithProgids"),
                "{line}"
            );
        }
        assert!(!source.contains("UserChoice"));
        assert!(!source.contains("OpenWithList"));
        // Applications\arcforge.exe may be Windows' key for a portable
        // copy: the package neither deletes it nor changes its command.
        let applications = source
            .split(r#"Key="Software\Classes\Applications\arcforge.exe""#)
            .nth(1)
            .and_then(|rest| rest.split("</RegistryKey>").next())
            .expect("Applications\\arcforge.exe key");
        assert!(!applications.contains("ForceDelete"), "{applications}");
        assert!(!applications.contains("shell"), "{applications}");
        assert!(applications.contains(r#"Name="FriendlyAppName""#));
        let template = std::fs::read_to_string(crate::workspace_root().unwrap().join(SOURCE))
            .expect("read the WiX source");
        assert!(!template.contains(r"Classes\."));
        assert!(!template.contains("UserChoice"));
    }

    #[test]
    fn explorer_only_exposes_shipped_archive_operations_and_uses_literal_paths() -> Result<()> {
        let mut zip = format("zip", "ZIP", &["zip"], "verified");
        zip["operations"].as_array_mut().unwrap().extend([
            json!({"operation": "raw_extract", "status": "verified"}),
            json!({"operation": "test", "status": "verified"}),
        ]);
        let mut iso = format("iso9660", "ISO", &["isz"], "verified");
        iso["operations"].as_array_mut().unwrap().extend([
            json!({"operation": "raw_extract", "status": "partial"}),
            json!({"operation": "test", "status": "planned"}),
        ]);
        let mut seven = format("7z", "7z", &["7z"], "verified");
        seven["operations"]
            .as_array_mut()
            .unwrap()
            .push(json!({"operation":"raw_extract","status":"verified"}));
        let formats = associations(&listing(vec![zip, iso, seven]))?;
        let source = associations_source(&formats)?;
        for (key, flag) in [
            (
                "SystemFileAssociations\\.zip\\shell\\ArcForge.OpenAsFolder",
                "--open-as-folder",
            ),
            (
                "SystemFileAssociations\\.7z\\shell\\ArcForge.OpenAsFolder",
                "--open-as-folder",
            ),
            (
                "AllFilesystemObjects\\shell\\ArcForge.Compress",
                "--compress",
            ),
            (
                "SystemFileAssociations\\.zip\\shell\\ArcForge.Extract",
                "--extract-archive",
            ),
            (
                "SystemFileAssociations\\.zip\\shell\\ArcForge.Test",
                "--test-archive",
            ),
            (
                "SystemFileAssociations\\.isz\\shell\\ArcForge.Extract",
                "--extract-archive",
            ),
        ] {
            let verb = source
                .split(&format!("Software\\Classes\\{key}\""))
                .nth(1)
                .and_then(|rest| rest.split("</RegistryKey>").next())
                .expect("installer owns the registered verb");
            assert!(verb.contains("ForceDeleteOnUninstall=\"yes\""));
            assert!(verb.contains("Name=\"NeverDefault\""));
            assert!(verb.contains("Name=\"MultiSelectModel\" Type=\"string\" Value=\"Single\""));
            assert!(verb.contains(&format!(
                "&quot;[INSTALLFOLDER]arcforge.exe&quot; {flag} -- &quot;%1&quot;"
            )));
        }
        assert!(!source.contains("SystemFileAssociations\\.isz\\shell\\ArcForge.Test"));
        assert!(!source.contains("SystemFileAssociations\\.isz\\shell\\ArcForge.OpenAsFolder"));
        Ok(())
    }

    /// Windows drops a class default, with its name and icon, when a second
    /// ProgID appears beside it (#748).
    #[test]
    fn a_type_with_a_default_keeps_its_open_with_list() {
        let source = associations_source(&[Association {
            prog_id: "ArcForge.compress".into(),
            icon: "compress".into(),
            type_name: "compress compressed file".into(),
            extensions: vec!["Z".into(), "taz".into()],
            extract: false,
            open_as_folder: false,
            test: false,
            preview: true,
        }])
        .unwrap();
        for (extension, id, upper) in [("Z", "z", "Z"), ("taz", "taz", "TAZ")] {
            for expected in [
                // See `only_the_found_handlers_are_secure`.
                format!(r#"<Property Id="ARCFORGE_DEFAULT_USER_{upper}" Secure="yes">"#),
                format!(r#"<Property Id="ARCFORGE_DEFAULT_MACHINE_{upper}" Secure="yes">"#),
                format!(
                    r#"<RegistrySearch Id="DefaultUser_{id}" Root="HKCU" Key="Software\Classes\.{extension}" Type="raw" />"#
                ),
                format!(
                    r#"<RegistrySearch Id="DefaultMachine_{id}" Root="HKLM" Key="Software\Classes\.{extension}" Type="raw" Bitness="always64" />"#
                ),
                format!(
                    r#"<Component Id="OpenWith_{id}" Transitive="yes" Condition="NOT ARCFORGE_DEFAULT_USER_{upper} AND NOT ARCFORGE_DEFAULT_MACHINE_{upper}">"#
                ),
            ] {
                assert!(source.contains(&expected), "missing {expected}\n{source}");
            }
        }
        // No list is written outside those components.
        let associations = source
            .split(r#"<Component Id="Associations">"#)
            .nth(1)
            .and_then(|rest| rest.split("</Component>").next())
            .expect("Associations component");
        assert!(!associations.contains("OpenWithProgids"), "{associations}");
        assert!(associations.contains(r#"Key="FileAssociations" Name=".Z""#));
    }

    #[test]
    fn the_extracted_wix_tool_must_match_its_package() -> Result<()> {
        use std::io::Write;
        use zip::write::SimpleFileOptions;

        let directory =
            std::env::temp_dir().join(format!("arcforge-wix-tool-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir(&directory)?;
        let package = directory.join("wix.nupkg");
        let mut writer = zip::ZipWriter::new(fs::File::create(&package)?);
        let stored =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, contents) in [
            ("wix.nuspec", b"<package />".as_slice()),
            ("tools/net6.0/any/wix.dll", b"tool".as_slice()),
            (
                "tools/net6.0/any/DotnetToolSettings.xml",
                b"<settings />".as_slice(),
            ),
            // NuGet escapes these names in the package.
            ("tools/net6.0/any/en%20US/strings.txt", b"space".as_slice()),
            ("tools/net6.0/any/C%2B%2B.dll", b"plus".as_slice()),
        ] {
            writer.start_file(name, stored)?;
            writer.write_all(contents)?;
        }
        writer.finish()?;
        let extracted = directory.join("extracted");
        let any = extracted.join("tools/net6.0/any");
        fs::create_dir_all(&any)?;
        fs::write(any.join("wix.dll"), b"tool")?;
        fs::write(any.join("DotnetToolSettings.xml"), b"<settings />")?;
        fs::create_dir(any.join("en US"))?;
        fs::write(any.join("en US/strings.txt"), b"space")?;
        fs::write(any.join("C++.dll"), b"plus")?;
        // NuGet's own files beside the tools folder do not count.
        fs::write(extracted.join("wix.nuspec"), b"<package />")?;
        verify_extracted_tool(&package, &extracted)?;
        fs::write(any.join("wix.dll"), b"changed")?;
        assert!(verify_extracted_tool(&package, &extracted).is_err());
        fs::write(any.join("wix.dll"), b"tool")?;
        fs::write(any.join("extra.dll"), b"extra")?;
        assert!(verify_extracted_tool(&package, &extracted).is_err());
        fs::remove_file(any.join("extra.dll"))?;
        // A name left escaped on disk is not the file NuGet extracts.
        fs::rename(any.join("C++.dll"), any.join("C%2B%2B.dll"))?;
        assert!(verify_extracted_tool(&package, &extracted).is_err());
        fs::rename(any.join("C%2B%2B.dll"), any.join("C++.dll"))?;
        verify_extracted_tool(&package, &extracted)?;
        fs::write(any.join("en US/strings.txt"), b"changed")?;
        assert!(verify_extracted_tool(&package, &extracted).is_err());
        fs::write(any.join("en US/strings.txt"), b"space")?;
        fs::remove_file(any.join("DotnetToolSettings.xml"))?;
        assert!(verify_extracted_tool(&package, &extracted).is_err());
        fs::remove_dir_all(&directory)?;
        Ok(())
    }

    #[test]
    fn package_entry_names_unescape_as_nuget_extracts_them() -> Result<()> {
        assert_eq!(
            unescape_entry_name("tools/a%20b/C%2B%2B.dll")?,
            "tools/a b/C++.dll"
        );
        assert_eq!(unescape_entry_name("tools/%e6%b5%8b.txt")?, "tools/测.txt");
        // A percent sign without two hex digits stays as it is.
        assert_eq!(unescape_entry_name("tools/100%.txt")?, "tools/100%.txt");
        assert_eq!(unescape_entry_name("tools/%zz%4")?, "tools/%zz%4");
        assert!(unescape_entry_name("tools/%ff.txt").is_err());
        Ok(())
    }

    #[test]
    fn no_property_that_chooses_the_folder_is_secure() {
        // A restricted elevated installation passes Secure properties from
        // a standard user's command line to the server side.
        let template = std::fs::read_to_string(crate::workspace_root().unwrap().join(SOURCE))
            .expect("read the WiX source");
        for id in [
            "ARCFORGE_FOLDER",
            "ARCFORGE_SAVED_USER_FOLDER",
            "ARCFORGE_SAVED_MACHINE_FOLDER",
            "ARCFORGE_SAVED_USER_PATH",
            "ARCFORGE_SAVED_MACHINE_PATH",
        ] {
            let declared = format!(r#"Id="{id}""#);
            for line in template.lines().filter(|line| line.contains(&declared)) {
                assert!(!line.contains("Secure"), "{line}");
            }
        }
        // A per-user installation stops beside a per-machine one.
        assert!(
            template.contains(
                r#"Condition="Installed OR ALLUSERS OR NOT ARCFORGE_SAVED_MACHINE_FOLDER""#
            )
        );
        assert!(template.contains("MSIINSTALLPERUSER=&quot;&quot;"));
    }

    #[test]
    fn folders_are_the_default_and_only_a_previous_explicit_choice_keeps_documents() {
        let template = include_str!("../../../release/windows/ArcForge.wxs");
        assert!(template.contains(r#"<Property Id="IconSeries" Value="2" />"#));
        assert!(template.contains(r#"&quot;[ARCFORGE_SAVED_USER_FOLDER]arcforge.exe&quot;,-101"#));
        assert!(template.contains(r#"Name="ArchiveIconStyles" Type="string" Value="v1""#));
        assert!(template.contains(r#"Id="IconSeries" Value="1""#));
        assert!(template.contains(r#"NOT ALLUSERS AND ARCFORGE_SAVED_USER_FOLDER AND ARCFORGE_ICON_STYLES = &quot;v1&quot; AND ARCFORGE_ZIP_ICON ~= PriorDocumentIcon"#));
    }

    #[test]
    fn same_version_updates_include_running_versioned_programs() {
        let source = include_str!("../../../release/windows/ArcForge.wxs");
        assert!(source.contains(r#"<Property Id="REINSTALLMODE" Value="emus" />"#));
    }

    #[test]
    fn only_a_successful_first_setup_offers_windows_file_defaults() {
        let template =
            std::fs::read_to_string(crate::workspace_root().unwrap().join(SOURCE)).unwrap();
        let success = template
            .split_once(r#"<Dialog Id="ExitDialog""#)
            .unwrap()
            .1
            .split_once("</Dialog>")
            .unwrap()
            .0;
        assert!(
            success.contains(r#"Event="DoAction" Value="ChooseFileTypes" Condition="FirstSetup""#)
        );
        assert_eq!(template.matches(r#"Event="DoAction""#).count(), 1);
        assert!(template.contains(r#"FileRef="ArcForgeExe" ExeCommand="--choose-file-types""#));
        assert!(!template.contains(r#"<Custom Action="ChooseFileTypes""#));
        assert!(template.contains("NOT WIX_UPGRADE_DETECTED AND NOT Installed AND NOT REMOVE"));
    }

    #[test]
    fn the_package_source_keeps_the_recorded_upgrade_code() {
        let template = std::fs::read_to_string(crate::workspace_root().unwrap().join(SOURCE))
            .expect("read the WiX source");
        let code = UPGRADE_CODE.trim_matches(['{', '}']);
        assert!(
            template.contains(&format!(r#"UpgradeCode="{code}""#)),
            "{SOURCE} lacks UpgradeCode {code}"
        );
    }

    #[test]
    fn product_versions_fit_windows_installer() -> Result<()> {
        assert_eq!(product_version("0.1.0-dev")?, "0.1.0");
        assert_eq!(product_version("1.2.3")?, "1.2.3");
        assert_eq!(product_version("255.255.65535+build")?, "255.255.65535");
        for invalid in ["256.0.0", "1.2.65536", "1.2", "1.2.3.4", "x.1.0", ""] {
            assert!(product_version(invalid).is_err(), "{invalid}");
        }
        Ok(())
    }

    #[test]
    fn build_arguments_pin_architecture_and_only_tests_add_variants() -> Result<()> {
        let arguments = |target, variant| {
            build_arguments(
                target,
                &Sources {
                    package: Path::new("ArcForge.wxs"),
                    associations: Path::new("Associations.wxs"),
                    explorer_preview: Path::new("ExplorerPreview.wxs"),
                    payload: Path::new("C:\\bundle with space"),
                    application: Path::new("C:\\bundle with space\\arcforge.exe"),
                    preview_library: Path::new("C:\\bundle with space\\arcforge_preview.dll"),
                    icon: Path::new("ArcForge.ico"),
                },
                "0.1.0",
                variant,
                Path::new("out.msi"),
            )
            .map(|arguments| {
                arguments
                    .into_iter()
                    .map(|argument| argument.into_string().unwrap())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
        };
        let release = arguments("x86_64-pc-windows-msvc", Variant::default())?;
        assert!(release.contains("-arch x64 "), "{release}");
        assert!(release.contains("-d PayloadDir=C:\\bundle with space "));
        assert!(release.contains("-d ApplicationExe=C:\\bundle with space\\arcforge.exe "));
        assert!(release.contains("-d PreviewLibrary=C:\\bundle with space\\arcforge_preview.dll "));
        assert!(release.contains("-d ProductVersion=0.1.0 "));
        assert!(release.contains(" Associations.wxs ExplorerPreview.wxs "));
        assert!(!release.contains("ArcForgeTest"), "{release}");
        let test = arguments(
            "aarch64-pc-windows-msvc",
            Variant {
                older: true,
                failure: true,
            },
        )?;
        assert!(test.contains("-arch arm64 "), "{test}");
        assert!(test.contains("-d ArcForgeTestOlder=1"));
        assert!(test.contains("-d ArcForgeTestFailure=1"));
        assert!(arguments("x86_64-unknown-linux-gnu", Variant::default()).is_err());
        Ok(())
    }
}

#[test]
fn build_smoke_installer() -> Result<()> {
    let root = crate::workspace_root()?;
    let payload = root.join("payload");
    for (name, version) in [("setup.msi","0.4.0"), ("upgrade.msi","0.4.1")] {
        build(&root, &std::env::var("TARGET")?, &payload, &payload.join("afc.exe"), Variant::default(), version, &root.join(name))?;
    }
    Ok(())
}
