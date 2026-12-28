//! The files of the Windows App SDK that ArcForge carries beside
//! `arcforge.exe` (#843).
//!
//! `release/windows/winui.json` names the packages of nuget.org and the
//! files, with a SHA-256 for each of them. `apps/arcforge/winui.manifest`
//! names the classes in these files for the manifest of the program.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io::{BufReader, Cursor, Read};
use std::path::{Path, PathBuf};

use flate2::bufread::DeflateDecoder;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::Result;

const PINNED: &str = "release/windows/winui.json";
const MANIFEST: &str = "apps/arcforge/winui.manifest";

/// Microsoft notices and ArcForge terms shipped beside the program.
const TEXTS: [(&str, &str); 3] = [
    ("release/windows/TERMS.txt", "ARCFORGE-WINDOWS-TERMS.txt"),
    (
        "release/windows/windows-app-sdk/LICENSE.txt",
        "WINDOWS-APP-SDK-LICENSE.txt",
    ),
    (
        "release/windows/windows-app-sdk/NOTICE.txt",
        "WINDOWS-APP-SDK-NOTICE.txt",
    ),
];

/// The folders of a package for a target of Rust.
const ARCHITECTURES: [(&str, &str); 2] = [("x86_64", "win-x64"), ("aarch64", "win-arm64")];

struct Runtime {
    json: Value,
}

struct Package<'a> {
    id: &'a str,
    version: &'a str,
    sha256: &'a str,
}

/// A file beside the program.
struct File<'a> {
    name: &'a str,
    package: &'a str,
    /// Its name in the package. The build tools of Microsoft put the
    /// resources of the controls into the `resources.pri` of a program. That
    /// file has nothing else in ArcForge.
    source: &'a str,
    sha256: &'a str,
}

impl Runtime {
    fn read(root: &Path) -> Result<Self> {
        let bytes = fs::read(root.join(PINNED)).map_err(|error| format!("{PINNED}: {error}"))?;
        let json: Value = serde_json::from_slice(&bytes)?;
        if json["schema"].as_u64() != Some(1) {
            return Err(format!("{PINNED}: expected schema 1").into());
        }
        Ok(Self { json })
    }

    fn packages(&self) -> Result<Vec<Package<'_>>> {
        fn text(value: &Value) -> Result<&str> {
            value
                .as_str()
                .ok_or_else(|| format!("{PINNED}: a package lacks a text").into())
        }
        self.json["packages"]
            .as_array()
            .ok_or("no packages")?
            .iter()
            .map(|package| {
                Ok(Package {
                    id: text(&package["id"])?,
                    version: text(&package["version"])?,
                    sha256: text(&package["sha256"])?,
                })
            })
            .collect()
    }

    /// The files, with their hashes for `architecture`.
    fn files(&self, architecture: &str) -> Result<Vec<File<'_>>> {
        self.json["files"]
            .as_object()
            .ok_or("no files")?
            .iter()
            .map(|(name, file)| {
                let entry = file["package"].as_str().zip(file[architecture].as_str());
                let (package, sha256) =
                    entry.ok_or_else(|| format!("{PINNED}: {name} is incomplete"))?;
                Ok(File {
                    name,
                    package,
                    source: file["source"].as_str().unwrap_or(name),
                    sha256,
                })
            })
            .collect()
    }
}

/// The key of a target's hashes, None for a system without WinUI.
fn architecture(target: &str) -> Result<Option<(&'static str, &'static str)>> {
    if !target.contains("windows") {
        return Ok(None);
    }
    ARCHITECTURES
        .into_iter()
        .find(|(name, _)| target.starts_with(name))
        .map(Some)
        .ok_or_else(|| format!("no WinUI runtime for {target}").into())
}

/// Put the runtime for `target` into `folder`.
pub(crate) fn stage(root: &Path, target: &str, folder: &Path) -> Result<()> {
    let Some((architecture, native)) = architecture(target)? else {
        return Ok(());
    };
    let runtime = Runtime::read(root)?;
    let files = runtime.files(architecture)?;
    for package in runtime.packages()? {
        let mut archive = Archive::open(root, &package)?;
        for file in files.iter().filter(|file| file.package == package.id) {
            let bytes = archive.read(&in_package(native, file.source))?;
            check_hash(file.name, &bytes, file.sha256)?;
            let output = folder.join(file.name);
            if let Some(parent) = output.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(output, bytes)?;
        }
    }
    for (source, name) in TEXTS {
        fs::copy(root.join(source), folder.join(name))
            .map_err(|error| format!("{source}: {error}"))?;
    }
    println!("Added {} files of the Windows App SDK", files.len());
    Ok(())
}

/// The files that the runtime adds to a bundle for `target`.
pub(crate) fn bundle_files(root: &Path, target: &str) -> Result<Vec<String>> {
    let Some((architecture, _)) = architecture(target)? else {
        return Ok(Vec::new());
    };
    let runtime = Runtime::read(root)?;
    Ok(runtime
        .files(architecture)?
        .iter()
        .map(|file| file.name)
        .chain(TEXTS.map(|(_, name)| name))
        .map(str::to_owned)
        .collect())
}

/// Check that `folder`, an unpacked bundle for `target`, has every file of
/// the runtime as pinned, with its notices and terms.
pub(crate) fn verify(root: &Path, target: &str, folder: &Path) -> Result<()> {
    let Some((architecture, _)) = architecture(target)? else {
        return Ok(());
    };
    for File { name, sha256, .. } in Runtime::read(root)?.files(architecture)? {
        let bytes = fs::read(folder.join(name)).map_err(|error| format!("{name}: {error}"))?;
        check_hash(name, &bytes, sha256)?;
    }
    for (source, name) in TEXTS {
        if fs::read(root.join(source))? != fs::read(folder.join(name))? {
            return Err(format!("{name} differs from {source}").into());
        }
    }
    Ok(())
}

/// How long before the end of its support a version of the SDK has to be
/// replaced, in days.
const NOTICE_DAYS: i64 = 90;

/// Compare the pinned packages with the newest ones, and the day with the end
/// of their support. ArcForge ships the security updates of the runtime
/// itself, so a newer version needs a look at its release notes.
pub(crate) fn check_current(root: &Path) -> Result<()> {
    let runtime = Runtime::read(root)?;
    let mut problems = Vec::new();
    for Package { id, version, .. } in runtime.packages()? {
        let url = format!(
            "https://api.nuget.org/v3-flatcontainer/{}/index.json",
            id.to_lowercase()
        );
        let index = crate::crates_io::download(&url)?
            .ok_or_else(|| format!("nuget.org does not have {id}"))?;
        let index: Value = serde_json::from_slice(&index)?;
        let newest = newest_release(&index).ok_or_else(|| format!("{id} has no release"))?;
        if number(newest) > number(version) {
            println!("behind   {id} {version}: newest {newest}");
            problems.push(format!("{id} {newest} is out"));
        } else {
            println!("current  {id} {version}");
        }
    }
    let until = runtime.json["supported_until"]
        .as_str()
        .ok_or("no end of support")?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    let left = day_number(until)? - i64::try_from(now.as_secs() / 86_400)?;
    println!("Microsoft supports this version until {until}, {left} more days");
    if left < NOTICE_DAYS {
        problems.push(format!("the support ends on {until}"));
    }
    if problems.is_empty() {
        return Ok(());
    }
    Err(format!(
        "the Windows App SDK in {PINNED} needs an update: {}; see docs/release.md#windows-app-sdk",
        problems.join(", ")
    )
    .into())
}

/// The newest version without a suffix such as `-experimental1`.
fn newest_release(index: &Value) -> Option<&str> {
    index["versions"]
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .filter(|version| !version.contains('-'))
        .max_by_key(|version| number(version))
}

fn number(version: &str) -> Vec<u64> {
    version
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

/// The days from 1970-01-01 to a date such as `2027-04-29`.
fn day_number(date: &str) -> Result<i64> {
    let parts: Vec<i64> = date
        .split('-')
        .map(str::parse)
        .collect::<std::result::Result<_, _>>()?;
    let &[year, month, day] = parts.as_slice() else {
        return Err(format!("{date} is not a date").into());
    };
    // Howard Hinnant's algorithm, with years that begin in March.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    Ok(era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468)
}

/// Write the hashes of the files and the manifest from the packages, after a
/// change of a version or of the list of files.
pub(crate) fn sync(root: &Path) -> Result<()> {
    let mut runtime = Runtime::read(root)?;
    let mut files = runtime.json["files"].clone();
    let mut classes = BTreeMap::new();
    for package in runtime.packages()? {
        let mut archive = Archive::open(root, &package)?;
        for (name, file) in files.as_object_mut().ok_or("no files")? {
            if file["package"].as_str() != Some(package.id) {
                continue;
            }
            let source = file["source"].as_str().unwrap_or(name).to_owned();
            for (architecture, native) in ARCHITECTURES {
                let bytes = archive.read(&in_package(native, &source))?;
                file[architecture] = json!(format!("{:x}", Sha256::digest(bytes)));
            }
        }
        let fragment = archive.read("runtimes-framework/package.appxfragment")?;
        classes.extend(classes_of(std::str::from_utf8(&fragment)?)?);
    }
    let known: Vec<String> = files
        .as_object()
        .ok_or("no files")?
        .keys()
        .map(|name| name.to_lowercase())
        .collect();
    classes.retain(|library, _| known.contains(&library.to_lowercase()));
    runtime.json["files"] = files;
    fs::write(
        root.join(PINNED),
        serde_json::to_string_pretty(&runtime.json)? + "\n",
    )?;
    fs::write(root.join(MANIFEST), manifest(&classes))?;
    println!("Wrote {PINNED} and {MANIFEST}.");
    Ok(())
}

fn in_package(native: &str, name: &str) -> String {
    format!("runtimes-framework/{native}/native/{name}")
}

/// The classes of each library in the part of an app package's manifest that
/// a NuGet package brings.
fn classes_of(fragment: &str) -> Result<BTreeMap<String, Vec<String>>> {
    let document = roxmltree::Document::parse(fragment.trim_start_matches('\u{feff}'))?;
    document
        .descendants()
        .filter(|node| node.has_tag_name_local("InProcessServer"))
        .map(|server| {
            let path = server
                .children()
                .find(|node| node.has_tag_name_local("Path"))
                .and_then(|node| node.text())
                .ok_or("a server has no path")?;
            let classes = server
                .children()
                .filter_map(|node| node.attribute("ActivatableClassId"))
                .map(str::to_owned)
                .collect();
            Ok((path.trim().to_owned(), classes))
        })
        .collect()
}

trait LocalName {
    fn has_tag_name_local(&self, name: &str) -> bool;
}

impl LocalName for roxmltree::Node<'_, '_> {
    fn has_tag_name_local(&self, name: &str) -> bool {
        self.is_element() && self.tag_name().name() == name
    }
}

/// The manifest of `arcforge.exe`, without the parts that the linker adds.
fn manifest(classes: &BTreeMap<String, Vec<String>>) -> String {
    let mut text = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<!-- Written by `cargo xtask winui-sync`. -->
<assembly manifestVersion="1.0" xmlns="urn:schemas-microsoft-com:asm.v1" xmlns:asmv3="urn:schemas-microsoft-com:asm.v3" xmlns:winrt="urn:schemas-microsoft-com:winrt.v1">
<compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
<application>
<maxversiontested Id="10.0.26100.0"/>
<supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
</application>
</compatibility>
<asmv3:application>
<asmv3:windowsSettings>
<dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
<dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
</asmv3:windowsSettings>
</asmv3:application>
"#,
    );
    for (library, classes) in classes {
        let _ = writeln!(text, "<asmv3:file name=\"{library}\">");
        for class in classes {
            let _ = writeln!(
                text,
                "<winrt:activatableClass name=\"{class}\" threadingModel=\"both\"/>"
            );
        }
        text.push_str("</asmv3:file>\n");
    }
    text.push_str("</assembly>\n");
    text
}

/// A package of nuget.org, which is a ZIP file.
struct Archive(zip::ZipArchive<Cursor<Vec<u8>>>);

impl Archive {
    /// Take the package from `target/winui`, or download it to there.
    fn open(root: &Path, package: &Package<'_>) -> Result<Self> {
        let Package {
            id,
            version,
            sha256,
        } = package;
        let cache: PathBuf = std::env::var_os("CARGO_TARGET_DIR")
            .map_or_else(|| root.join("target"), PathBuf::from)
            .join("winui");
        let file = cache.join(format!("{id}.{version}.nupkg"));
        let bytes = match fs::read(&file) {
            Ok(bytes) if check_hash(id, &bytes, sha256).is_ok() => bytes,
            _ => {
                let name = id.to_lowercase();
                let url = format!(
                    "https://api.nuget.org/v3-flatcontainer/{name}/{version}/{name}.{version}.nupkg"
                );
                println!("Downloading {url}");
                let bytes = crate::crates_io::download(&url)?
                    .ok_or_else(|| format!("nuget.org has no {id} {version}"))?;
                check_hash(id, &bytes, sha256)?;
                fs::create_dir_all(&cache)?;
                fs::write(&file, &bytes)?;
                bytes
            }
        };
        Ok(Self(zip::ZipArchive::new(Cursor::new(bytes))?))
    }

    fn read(&mut self, name: &str) -> Result<Vec<u8>> {
        let index = self
            .0
            .index_for_name(name)
            .ok_or_else(|| format!("the package has no {name}"))?;
        // This build of the ZIP reader has no Deflate, as bundles need none.
        let raw = self.0.by_index_raw(index)?;
        let mut bytes = Vec::new();
        match raw.compression() {
            zip::CompressionMethod::Stored => BufReader::new(raw).read_to_end(&mut bytes)?,
            _ => DeflateDecoder::new(BufReader::new(raw)).read_to_end(&mut bytes)?,
        };
        Ok(bytes)
    }
}

fn check_hash(name: &str, bytes: &[u8], expected: &str) -> Result<()> {
    let actual = format!("{:x}", Sha256::digest(bytes));
    if actual == expected {
        Ok(())
    } else {
        Err(format!("{name} has the SHA-256 {actual}, expected {expected}").into())
    }
}

/// A runtime of one small file, for the tests of bundles.
#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;

    const FILE: (&str, &[u8]) = ("en-us/runtime.dll", b"fixture runtime");

    pub(crate) fn write_source(root: &Path) -> Result<()> {
        let hash = format!("{:x}", Sha256::digest(FILE.1));
        fs::create_dir_all(root.join("release/windows/windows-app-sdk"))?;
        fs::write(
            root.join(PINNED),
            serde_json::to_vec(&json!({
                "schema": 1,
                "packages": [],
                "files": {FILE.0: {"package": "fixture", "x86_64": hash, "aarch64": hash}},
            }))?,
        )?;
        for (source, name) in TEXTS {
            fs::write(root.join(source), format!("fixture {name}"))?;
        }
        Ok(())
    }

    pub(crate) fn write_runtime(root: &Path, target: &str, folder: &Path) -> Result<()> {
        if !target.contains("windows") {
            return Ok(());
        }
        fs::create_dir_all(folder.join("en-us"))?;
        fs::write(folder.join(FILE.0), FILE.1)?;
        for (source, name) in TEXTS {
            fs::copy(root.join(source), folder.join(name))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
    }

    #[test]
    fn every_file_is_pinned_for_both_architectures() -> Result<()> {
        let runtime = Runtime::read(root())?;
        let packages: Vec<_> = runtime
            .packages()?
            .iter()
            .map(|package| package.id)
            .collect();
        for (architecture, _) in ARCHITECTURES {
            for file in runtime.files(architecture)? {
                assert!(packages.contains(&file.package), "{}", file.name);
                assert_eq!(file.sha256.len(), 64, "{}", file.name);
            }
        }
        Ok(())
    }

    #[test]
    fn dates_and_versions_are_compared_by_their_numbers() -> Result<()> {
        assert_eq!(day_number("1970-01-01")?, 0);
        assert_eq!(day_number("2000-03-01")?, 11_017);
        assert_eq!(day_number("2027-04-29")?, 20_937);
        assert!(day_number("April").is_err());
        let index = json!({"versions": ["1.8.0", "2.10.0", "2.9.1", "3.0.0-preview1"]});
        assert_eq!(newest_release(&index), Some("2.10.0"));
        assert_eq!(newest_release(&json!({"versions": []})), None);
        assert!(Runtime::read(root())?.json["supported_until"].is_string());
        Ok(())
    }

    /// The runtime has these for other programs. None of them may come into
    /// the package by a new list of files.
    #[test]
    fn both_windows_architectures_include_the_runtime_terms_and_privacy_notice() -> Result<()> {
        for (architecture, _) in ARCHITECTURES {
            let target = format!("{architecture}-pc-windows-msvc");
            let files = bundle_files(root(), &target)?;
            for name in [
                "WINDOWS-APP-SDK-LICENSE.txt",
                "WINDOWS-APP-SDK-NOTICE.txt",
                "ARCFORGE-WINDOWS-TERMS.txt",
            ] {
                assert!(files.iter().any(|file| file == name), "{target}: {name}");
            }
        }
        Ok(())
    }

    #[test]
    fn no_file_is_for_ai_widgets_or_search() -> Result<()> {
        for name in bundle_files(root(), "x86_64-pc-windows-msvc")? {
            let name = name.to_lowercase();
            for part in [
                "onnx", "directml", ".ai.", "widgets", "search", "push", "webview",
            ] {
                assert!(!name.contains(part), "{name}");
            }
        }
        Ok(())
    }

    #[test]
    fn the_windows_shell_opts_into_per_monitor_v2_before_creating_a_window() -> Result<()> {
        let text = fs::read_to_string(root().join(MANIFEST))?;
        for xml in [manifest(&BTreeMap::new()), text] {
            assert!(xml.contains(
                r#"<dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>"#
            ));
        }
        Ok(())
    }

    #[test]
    fn the_manifest_names_only_files_of_the_package() -> Result<()> {
        let text = fs::read_to_string(root().join(MANIFEST))?;
        let files: Vec<_> = bundle_files(root(), "aarch64-pc-windows-msvc")?
            .iter()
            .map(|name| name.to_lowercase())
            .collect();
        let named: Vec<_> = text
            .lines()
            .filter_map(|line| {
                line.strip_prefix("<asmv3:file name=\"")?
                    .strip_suffix("\">")
            })
            .collect();
        assert!(named.len() > 5);
        for name in named {
            assert!(files.contains(&name.to_lowercase()), "{name}");
        }
        // The class that starts everything.
        assert!(text.contains("name=\"Microsoft.UI.Xaml.Hosting.WindowsXamlManager\""));
        Ok(())
    }

    #[test]
    fn a_changed_or_missing_file_fails_the_check() -> Result<()> {
        let folder = std::env::temp_dir().join(format!("arcforge-winui-{}", std::process::id()));
        let target = "x86_64-pc-windows-msvc";
        fs::create_dir_all(&folder)?;
        fixtures::write_source(&folder)?;
        assert!(verify(&folder, target, &folder).is_err());
        fixtures::write_runtime(&folder, target, &folder)?;
        verify(&folder, target, &folder)?;
        verify(&folder, "x86_64-unknown-linux-gnu", Path::new("nowhere"))?;
        fs::write(folder.join("en-us/runtime.dll"), b"another")?;
        assert!(verify(&folder, target, &folder).is_err());
        fs::remove_dir_all(&folder)?;
        Ok(())
    }
}
