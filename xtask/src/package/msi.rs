//! The Windows installer (#59): an MSI built with WiX Toolset 5 from the
//! files of the development bundle. `release/windows/ArcForge.wxs` holds the
//! package; this module generates the file associations from the formats
//! the packaged CLI lists, runs WiX and validates the result.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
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
    pub type_name: String,
    pub extensions: Vec<String>,
}

/// Statuses of an operation ArcForge ships (docs/format-matrix.md).
const SHIPPED: &[&str] = &["verified", "partial", "experimental"];

/// The formats ArcForge can list, from `arcforge-cli formats --json`.
/// Only shipped formats are associated: a planned format never appears
/// in Open with.
pub(crate) fn associations(formats: &Value) -> Result<Vec<Association>> {
    let rows = formats["data"]["formats"]
        .as_array()
        .ok_or("arcforge-cli formats --json has no data.formats")?;
    let mut associations = Vec::new();
    let mut seen = BTreeSet::new();
    for row in rows {
        let lists = row["operations"].as_array().is_some_and(|operations| {
            operations.iter().any(|operation| {
                operation["operation"] == "list"
                    && operation["status"]
                        .as_str()
                        .is_some_and(|status| SHIPPED.contains(&status))
            })
        });
        let extensions: Vec<String> = row["extensions"]
            .as_array()
            .map(|values| {
                values
                    .iter()
                    .filter_map(|value| value.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        if !lists || extensions.is_empty() {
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
        if !label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " .()-".contains(c))
        {
            return Err(format!("format label {label:?} is not a plain type name").into());
        }
        let type_name = match label.strip_suffix(" stream") {
            Some(compressor) => format!("{compressor} compressed file"),
            None => format!("{label} archive"),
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
            type_name,
            extensions,
        });
    }
    if associations.is_empty() {
        return Err("arcforge-cli lists no readable format".into());
    }
    Ok(associations)
}

/// The WiX fragment that registers ArcForge for Open with, Default Apps
/// and App Paths. It never writes an extension's default value or a
/// `UserChoice` key: the default app stays the user's choice.
pub(crate) fn associations_source(associations: &[Association]) -> String {
    // [INSTALLFOLDER] rather than [#ArcForgeExe]: a file reference from
    // another component trips ICE69, and the path is the same.
    const EXECUTABLE: &str = "&quot;[INSTALLFOLDER]arcforge.exe&quot;";
    let open = format!("{EXECUTABLE} -- &quot;%1&quot;");
    let icon = format!("{EXECUTABLE},0");
    let mut types = String::new();
    let mut capabilities = String::new();
    let mut prog_ids = String::new();
    for association in associations {
        let prog_id = &association.prog_id;
        prog_ids.push_str(&format!(
            r#"        <RegistryKey Root="HKMU" Key="Software\Classes\{prog_id}" ForceDeleteOnUninstall="yes">
          <RegistryValue Type="string" Value="{}" />
          <RegistryValue Key="DefaultIcon" Type="string" Value="{icon}" />
          <RegistryValue Key="shell\open\command" Type="string" Value="{open}" />
        </RegistryKey>
"#,
            association.type_name
        ));
        for extension in &association.extensions {
            types.push_str(&format!(
                "          <RegistryValue Key=\"SupportedTypes\" Name=\".{extension}\" Type=\"string\" Value=\"\" />\n"
            ));
            capabilities.push_str(&format!(
                "          <RegistryValue Key=\"FileAssociations\" Name=\".{extension}\" Type=\"string\" Value=\"{prog_id}\" />\n"
            ));
            prog_ids.push_str(&format!(
                "        <RegistryValue Root=\"HKMU\" Key=\"Software\\Classes\\.{extension}\\OpenWithProgids\" Name=\"{prog_id}\" Type=\"string\" Value=\"\" />\n"
            ));
        }
    }
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<!-- Generated by cargo xtask package from the formats the packaged
     arcforge-cli lists (#59). Do not edit. -->
<Wix xmlns="http://wixtoolset.org/schemas/v4/wxs">
  <Fragment>
    <ComponentGroup Id="Associations" Directory="INSTALLFOLDER">
      <Component Id="Associations">
        <RegistryValue Root="HKMU" Key="Software\Stokaro\ArcForge" Name="Associations" Type="integer" Value="1" KeyPath="yes" />
        <!-- Open with lists the program for these types. -->
        <RegistryKey Root="HKMU" Key="Software\Classes\Applications\arcforge.exe" ForceDeleteOnUninstall="yes">
          <RegistryValue Name="FriendlyAppName" Type="string" Value="ArcForge" />
          <RegistryValue Key="DefaultIcon" Type="string" Value="{icon}" />
          <RegistryValue Key="shell\open\command" Type="string" Value="{open}" />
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
        <!-- A ProgID per format, offered in Open with for its extensions. -->
{prog_ids}      </Component>
    </ComponentGroup>
  </Fragment>
</Wix>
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
    /// The staged bundle whose files the package installs.
    pub payload: &'a Path,
    /// The `arcforge.exe` it installs: the bundle's, or another build's.
    pub application: &'a Path,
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
    Ok(())
}

/// The associations for the formats `cli` lists.
pub(crate) fn listed_associations(cli: &Path) -> Result<Vec<Association>> {
    let output = Command::new(cli).args(["formats", "--json"]).output()?;
    if !output.status.success() {
        return Err(format!("{} formats --json failed", cli.display()).into());
    }
    associations(&serde_json::from_slice(&output.stdout)?)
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
    let associations = work.join("Associations.wxs");
    fs::write(
        &associations,
        associations_source(&listed_associations(cli)?),
    )?;
    let mut application = payload.join("arcforge.exe");
    if variant.older {
        // A different build of the program, as in a real older release: the
        // upgrade must replace the file, and close it while it runs. The
        // loader ignores bytes after the image.
        let mut bytes = fs::read(&application)?;
        bytes.extend_from_slice(b"\0ArcForge lifecycle check: older build\0");
        application = work.join("arcforge.exe");
        fs::write(&application, bytes)?;
    }
    // WiX picks its backend by the extension, so the partial file keeps .msi.
    let partial = output.with_extension("partial.msi");
    crate::release::remove_if_present(&partial)?;
    let arguments = build_arguments(
        target,
        &Sources {
            package: &root.join(SOURCE),
            associations: &associations,
            payload,
            application: &application,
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
            ]
        );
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

    #[test]
    fn the_association_fragment_offers_open_with_and_never_takes_the_default() {
        let source = associations_source(&[
            Association {
                prog_id: "ArcForge.zip".into(),
                type_name: "ZIP archive".into(),
                extensions: vec!["zip".into()],
            },
            Association {
                prog_id: "ArcForge.tarustar".into(),
                type_name: "TAR (USTAR) archive".into(),
                extensions: vec!["tar".into(), "tgz".into()],
            },
        ]);
        for expected in [
            r#"Key="Software\Classes\.zip\OpenWithProgids" Name="ArcForge.zip""#,
            r#"Key="Software\Classes\.tgz\OpenWithProgids" Name="ArcForge.tarustar""#,
            r#"Key="Software\Classes\ArcForge.zip" ForceDeleteOnUninstall="yes""#,
            r#"<RegistryValue Type="string" Value="TAR (USTAR) archive" />"#,
            r#"Value="&quot;[INSTALLFOLDER]arcforge.exe&quot; -- &quot;%1&quot;""#,
            r#"Key="SupportedTypes" Name=".tar""#,
            r#"Key="FileAssociations" Name=".tgz" Type="string" Value="ArcForge.tarustar""#,
            r#"Key="Software\RegisteredApplications" Name="ArcForge""#,
        ] {
            assert!(source.contains(expected), "missing {expected}\n{source}");
        }
        // Every write goes to HKMU: HKCU per user, HKLM per machine.
        for line in source.lines().filter(|line| line.contains("Root=")) {
            assert!(line.contains(r#"Root="HKMU""#), "{line}");
        }
        // An extension key gets only an OpenWithProgids value: no default
        // value, no UserChoice, no OpenWithList.
        for line in source.lines().filter(|line| line.contains(r"Classes\.")) {
            assert!(line.contains(r"\OpenWithProgids"), "{line}");
        }
        assert!(!source.contains("UserChoice"));
        assert!(!source.contains("OpenWithList"));
        let template = std::fs::read_to_string(crate::workspace_root().unwrap().join(SOURCE))
            .expect("read the WiX source");
        assert!(!template.contains(r"Classes\."));
        assert!(!template.contains("UserChoice"));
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
                    payload: Path::new("C:\\bundle with space"),
                    application: Path::new("C:\\bundle with space\\arcforge.exe"),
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
        assert!(release.contains("-d ProductVersion=0.1.0 "));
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
