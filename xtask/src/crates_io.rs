//! `cargo xtask crates-io`: which crates can go to crates.io now, and what
//! the others wait for.
//!
//! ArcForge publishes the crates in [`PUBLISHED`]
//! (`docs/development.md#publishing-on-cratesio`); every other crate of the
//! workspace has `publish = false`. crates.io accepts only dependencies it
//! has. When a crate is packaged, Cargo replaces a Git dependency, a crate of
//! `vendor/` named by path and a `[patch.crates-io]` entry with the registry's
//! crate of the same name, so ArcForge's changes to that dependency would be
//! lost or the crate would not build. This command lists such dependencies for
//! each published crate, packages and verifies the crates that have none, and
//! lists the files of the others. ArcForge's builds of other projects' crates
//! ([`FORKS`]) are published under ArcForge's prefix; a crate that needs one
//! waits only until crates.io has its version. Packaging and that check read
//! the crates.io index, so the command needs network access and is not part
//! of `cargo xtask check`. That one, and `cargo xtask layers`, run
//! [`check_requirements`], which reads only the manifests.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::Result;

/// The crates published on crates.io, in the order of publication: each
/// comes after the workspace crates it depends on.
pub const PUBLISHED: [&str; 5] = [
    "arcforge-platform-fs",
    "arcforge-quantum",
    "arcforge-sfx",
    "arcforge-core",
    "arcforge-cli",
];
/// ArcForge's builds of other projects' crates. The workspace builds them
/// from a Git commit (`arcforge-rars`) or from `vendor/`; a package that
/// needs one names its crates.io version, published before it.
const FORKS: [&str; 3] = ["arcforge-rars", "arcforge-lzma-rust2", "arcforge-zip"];
/// Files every published crate carries.
const REQUIRED_FILES: [&str; 3] = ["Cargo.toml", "LICENSE", "README.md"];
/// crates.io refuses a larger `.crate` file.
const MAX_CRATE_BYTES: u64 = 10 * 1024 * 1024;
const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

/// What keeps a published crate off crates.io.
#[derive(Debug, Default, PartialEq, Eq)]
struct Waits {
    /// Dependencies crates.io does not have, as "name version (source)".
    dependencies: BTreeSet<String>,
    /// Published workspace crates it depends on that wait themselves.
    crates: BTreeSet<String>,
}

impl Waits {
    fn is_empty(&self) -> bool {
        self.dependencies.is_empty() && self.crates.is_empty()
    }
}

pub fn run(root: &Path) -> Result<()> {
    let metadata = crate::metadata(root, true)?;
    let waits = waits(&metadata, root, &mut on_crates_io)?;
    let ready: Vec<&str> = PUBLISHED
        .into_iter()
        .filter(|name| waits[*name].is_empty())
        .collect();
    let target = PathBuf::from(
        metadata["target_directory"]
            .as_str()
            .ok_or("metadata has no target directory")?,
    );
    let version = |name: &str| -> Result<String> {
        package_named(&metadata, name)?["version"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("{name} has no version").into())
    };

    // The files of every published crate, the waiting ones included.
    for name in PUBLISHED {
        let output = crate::cargo(root)
            .args(["package", "--list", "--locked", "--allow-dirty", "-p", name])
            .output()?;
        if !output.status.success() {
            return Err(format!(
                "cargo package --list -p {name} failed: {}",
                String::from_utf8_lossy(&output.stderr).trim_end()
            )
            .into());
        }
        let listed = String::from_utf8_lossy(&output.stdout);
        let files: BTreeSet<&str> = listed.lines().map(str::trim).collect();
        for required in REQUIRED_FILES {
            if !files.contains(required) {
                return Err(format!("the package of {name} leaves out {required}").into());
            }
        }
    }

    // One Cargo run, so a crate verifies against the packages of the others.
    if !ready.is_empty() {
        let mut package = crate::cargo(root);
        package.args(["package", "--locked", "--allow-dirty"]);
        for name in &ready {
            package.args(["-p", name]);
        }
        crate::run(&mut package)?;
        for name in &ready {
            let file = target
                .join("package")
                .join(format!("{name}-{}.crate", version(name)?));
            let bytes = fs::metadata(&file)
                .map_err(|error| format!("{}: {error}", file.display()))?
                .len();
            if bytes > MAX_CRATE_BYTES {
                return Err(format!(
                    "{} is {bytes} bytes; crates.io takes at most {MAX_CRATE_BYTES}",
                    file.display()
                )
                .into());
            }
        }
    }

    println!("crates.io, in the order of publication:");
    for name in PUBLISHED {
        let wait = &waits[name];
        if wait.is_empty() {
            println!("  {name}: packaged and verified");
            continue;
        }
        let mut reasons: Vec<String> = wait.dependencies.iter().cloned().collect();
        reasons.extend(
            wait.crates
                .iter()
                .map(|name| format!("{name}, which waits too")),
        );
        println!("  {name}: waits for {}", reasons.join(", "));
    }
    Ok(())
}

/// The published libraries among [`PUBLISHED`]. Another program builds them
/// next to its own dependencies; `arcforge-cli` is built by itself.
const LIBRARIES: [&str; 4] = [
    "arcforge-platform-fs",
    "arcforge-quantum",
    "arcforge-sfx",
    "arcforge-core",
];

/// Refuses a published library that asks for one exact version of another
/// project's crate, or sets an upper bound of its own. Cargo builds one version
/// of a crate for each compatible range, so such a library cannot be added to
/// a program that already uses a later one (#992).
pub fn check_requirements(root: &Path) -> Result<()> {
    let narrow = narrow_requirements(&crate::metadata(root, false)?)?;
    if narrow.is_empty() {
        println!("The published libraries accept later compatible versions of other crates.");
        return Ok(());
    }
    Err(format!(
        "a published library must name the lowest version of another project's crate, as in \"1.2.3\"; Cargo.lock fixes the one ArcForge builds with (docs/development.md#versions-of-other-crates):\n{}",
        narrow.into_iter().collect::<Vec<_>>().join("\n")
    )
    .into())
}

/// The requirements that are not "this version or a later compatible one".
/// ArcForge's own crates and its builds of other crates are released
/// together and name each other exactly; development dependencies do not
/// reach a crate's users.
fn narrow_requirements(metadata: &Value) -> Result<BTreeSet<String>> {
    let mut narrow = BTreeSet::new();
    for library in LIBRARIES {
        for dependency in package_named(metadata, library)?["dependencies"]
            .as_array()
            .ok_or_else(|| format!("{library} has no dependency list"))?
        {
            let name = dependency["name"]
                .as_str()
                .ok_or("dependency has no name")?;
            let requirement = dependency["req"]
                .as_str()
                .ok_or_else(|| format!("{name} has no version requirement"))?;
            if dependency["kind"].as_str() == Some("dev")
                || PUBLISHED.contains(&name)
                || FORKS.contains(&name)
                || (requirement.starts_with('^') && !requirement.contains(','))
            {
                continue;
            }
            narrow.insert(format!("{library}: {name} {requirement}"));
        }
    }
    Ok(narrow)
}

fn package_named<'a>(metadata: &'a Value, name: &str) -> Result<&'a Value> {
    metadata["packages"]
        .as_array()
        .ok_or("metadata has no packages")?
        .iter()
        .find(|package| package["name"] == name)
        .ok_or_else(|| format!("no package {name}").into())
}

/// Whether crates.io has `version` of `name`, from its sparse index. Two
/// versions that differ only after `+` are one version there.
fn on_crates_io(name: &str, version: &str) -> Result<bool> {
    let url = format!("https://index.crates.io/{}", index_path(name));
    let output = Command::new("curl")
        .args(["--silent", "--show-error", "--location"])
        .args(["--write-out", "\n%{http_code}", &url])
        .output()
        .map_err(|error| format!("curl {url}: {error}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    let (body, status) = text.rsplit_once('\n').unwrap_or(("", &text));
    match (output.status.success(), status.trim()) {
        (true, "404") => Ok(false),
        (true, "200") => {
            let wanted = version.split('+').next().unwrap_or(version);
            Ok(body.lines().filter(|line| !line.is_empty()).any(|line| {
                serde_json::from_str::<Value>(line).is_ok_and(|entry| {
                    entry["vers"]
                        .as_str()
                        .is_some_and(|vers| vers.split('+').next() == Some(wanted))
                })
            }))
        }
        _ => Err(format!(
            "reading {url} failed: HTTP {}, {}",
            status.trim(),
            String::from_utf8_lossy(&output.stderr).trim_end()
        )
        .into()),
    }
}

/// A crate's file in the crates.io index, by the index's layout.
fn index_path(name: &str) -> String {
    let name = name.to_ascii_lowercase();
    match name.len() {
        1 => format!("1/{name}"),
        2 => format!("2/{name}"),
        3 => format!("3/{}/{name}", &name[..1]),
        _ => format!("{}/{}/{name}", &name[..2], &name[2..4]),
    }
}

/// `publish = false` is an empty list of registries.
fn publishable(package: &Value) -> bool {
    package["publish"]
        .as_array()
        .is_none_or(|registries| !registries.is_empty())
}

/// For each crate of [`PUBLISHED`], what it waits for, after checking that
/// exactly those workspace crates can be published. `on_crates_io` says
/// whether crates.io has a version of one of the [`FORKS`].
fn waits(
    metadata: &Value,
    root: &Path,
    on_crates_io: &mut dyn FnMut(&str, &str) -> Result<bool>,
) -> Result<BTreeMap<String, Waits>> {
    let packages: BTreeMap<&str, &Value> = metadata["packages"]
        .as_array()
        .ok_or("metadata has no packages")?
        .iter()
        .map(|package| Ok((package["id"].as_str().ok_or("package has no id")?, package)))
        .collect::<Result<_>>()?;
    let members: BTreeSet<&str> = metadata["workspace_members"]
        .as_array()
        .ok_or("metadata has no workspace members")?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let publishable_members: BTreeSet<&str> = members
        .iter()
        .filter(|id| {
            packages
                .get(*id)
                .is_some_and(|package| publishable(package))
        })
        .filter_map(|id| packages[id]["name"].as_str())
        .collect();
    if publishable_members != BTreeSet::from(PUBLISHED) {
        return Err(format!(
            "the workspace crates that can be published are {publishable_members:?}, not {PUBLISHED:?}; set publish = false in a crate that stays off crates.io, or add it to xtask/src/crates_io.rs and docs/development.md"
        )
        .into());
    }

    // Normal and build dependencies: a crate's users build those. Cargo
    // drops a development dependency without a version from the package.
    let mut edges: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for node in metadata["resolve"]["nodes"]
        .as_array()
        .ok_or("full dependency resolution is required")?
    {
        let id = node["id"].as_str().ok_or("resolve node has no id")?;
        let mut next = Vec::new();
        for dependency in node["deps"].as_array().into_iter().flatten() {
            let used = dependency["dep_kinds"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|kind| kind["kind"].as_str() != Some("dev"));
            if used {
                next.push(dependency["pkg"].as_str().ok_or("dependency has no pkg")?);
            }
        }
        edges.insert(id, next);
    }

    let describe = |package: &Value| -> String {
        let name = package["name"].as_str().unwrap_or_default();
        let version = package["version"].as_str().unwrap_or_default();
        let source = match package["source"].as_str() {
            Some(git) if git.starts_with("git+") => git
                .trim_start_matches("git+")
                .split('#')
                .next()
                .unwrap_or(git)
                .to_owned(),
            Some(other) => other.to_owned(),
            None => {
                let manifest = Path::new(package["manifest_path"].as_str().unwrap_or_default());
                let folder = manifest.parent().unwrap_or(manifest);
                folder
                    .strip_prefix(root)
                    .unwrap_or(folder)
                    .to_string_lossy()
                    .replace('\\', "/")
            }
        };
        format!("{name} {version} ({source})")
    };

    let mut result = BTreeMap::new();
    for name in PUBLISHED {
        let start = packages
            .iter()
            .find(|(id, package)| members.contains(**id) && package["name"] == name)
            .map(|(id, _)| *id)
            .ok_or_else(|| format!("no workspace crate {name}"))?;
        let mut wait = Waits::default();
        let mut queue = VecDeque::from([start]);
        let mut seen = BTreeSet::from([start]);
        while let Some(id) = queue.pop_front() {
            for next in edges.get(id).into_iter().flatten() {
                if !seen.insert(*next) {
                    continue;
                }
                let package = packages
                    .get(next)
                    .ok_or_else(|| format!("no package metadata for {next}"))?;
                let dependency = package["name"].as_str().unwrap_or_default();
                if members.contains(next) {
                    if !publishable(package) {
                        wait.dependencies
                            .insert(format!("{dependency}, which has publish = false"));
                    }
                } else if package["source"].as_str() != Some(CRATES_IO) {
                    let version = package["version"].as_str().unwrap_or_default();
                    let published =
                        FORKS.contains(&dependency) && on_crates_io(dependency, version)?;
                    if !published {
                        wait.dependencies.insert(describe(package));
                    }
                }
                queue.push_back(next);
            }
        }
        result.insert(name.to_owned(), wait);
    }
    // A published crate also waits for the published crates it depends on
    // that wait; with `-p` for each, Cargo verifies one against the packages
    // of the others.
    for name in PUBLISHED {
        let start = packages
            .iter()
            .find(|(id, package)| members.contains(**id) && package["name"] == name)
            .map(|(id, _)| *id)
            .ok_or_else(|| format!("no workspace crate {name}"))?;
        let mut queue = VecDeque::from([start]);
        let mut seen = BTreeSet::from([start]);
        let mut blocked = BTreeSet::new();
        while let Some(id) = queue.pop_front() {
            for next in edges.get(id).into_iter().flatten() {
                if seen.insert(*next) && members.contains(next) {
                    let dependency = packages[next]["name"].as_str().unwrap_or_default();
                    if result
                        .get(dependency)
                        .is_some_and(|wait: &Waits| !wait.dependencies.is_empty())
                    {
                        blocked.insert(dependency.to_owned());
                    }
                    queue.push_back(next);
                }
            }
        }
        result
            .get_mut(name)
            .ok_or("published crate missing")?
            .crates = blocked;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn package(name: &str, source: Option<&str>, publish: Option<Value>) -> Value {
        let folder = match source {
            None if name.starts_with("arcforge") => format!("/w/crates/{name}"),
            None => format!("/w/vendor/{name}"),
            Some(_) => format!("/registry/{name}"),
        };
        json!({
            "id": name,
            "name": name,
            "version": "1.0.0",
            "source": source,
            "publish": publish,
            "manifest_path": format!("{folder}/Cargo.toml"),
        })
    }

    /// crates.io has none of the forks.
    fn absent(_: &str, _: &str) -> Result<bool> {
        Ok(false)
    }

    /// The published crates, with these dependencies of `arcforge-core`.
    fn manifests(core: Value) -> Value {
        json!({"packages": PUBLISHED.map(|name| json!({
            "name": name,
            "dependencies": if name == "arcforge-core" { core.clone() } else { json!([]) },
        }))})
    }

    #[test]
    fn a_library_accepts_later_versions_of_other_crates() {
        let metadata = manifests(json!([
            {"name": "rustix", "req": "^1.1.6", "kind": null},
            {"name": "arcforge-platform-fs", "req": "=0.2.0-dev", "kind": null},
            {"name": "arcforge-zip", "req": "=9.8.3", "kind": null},
            {"name": "tempfile", "req": "=3.27.0", "kind": "dev"},
        ]));
        assert!(narrow_requirements(&metadata).unwrap().is_empty());
    }

    #[test]
    fn a_library_with_an_exact_or_capped_version_is_named() {
        let metadata = manifests(json!([
            {"name": "rustix", "req": "=1.1.6", "kind": null},
            {"name": "libc", "req": "~0.2.191", "kind": "build"},
            {"name": "jiff", "req": "^1.0.3, <1.2", "kind": null},
            {"name": "sha2", "req": "^0.10", "kind": null},
        ]));
        assert_eq!(
            narrow_requirements(&metadata).unwrap(),
            BTreeSet::from([
                "arcforge-core: jiff ^1.0.3, <1.2".to_owned(),
                "arcforge-core: libc ~0.2.191".to_owned(),
                "arcforge-core: rustix =1.1.6".to_owned(),
            ])
        );
    }

    fn node(id: &str, deps: &[(&str, Option<&str>)]) -> Value {
        json!({
            "id": id,
            "deps": deps
                .iter()
                .map(|(pkg, kind)| json!({"pkg": pkg, "dep_kinds": [{"kind": kind}]}))
                .collect::<Vec<_>>(),
        })
    }

    /// The published crates and a desktop crate; `core` reaches the given
    /// dependencies.
    fn workspace(extra_packages: Vec<Value>, core_deps: &[(&str, Option<&str>)]) -> Value {
        let mut packages: Vec<Value> = PUBLISHED
            .iter()
            .map(|name| package(name, None, None))
            .collect();
        packages.push(package("arcforge", None, Some(json!([]))));
        packages.push(package("serde", Some(CRATES_IO), None));
        packages.extend(extra_packages);
        let mut core = vec![
            ("arcforge-platform-fs", None),
            ("arcforge-quantum", None),
            ("arcforge-sfx", None),
            ("serde", None),
        ];
        core.extend_from_slice(core_deps);
        let mut members: Vec<&str> = PUBLISHED.to_vec();
        members.push("arcforge");
        json!({
            "packages": packages,
            "workspace_members": members,
            "resolve": {"nodes": [
                node("arcforge-platform-fs", &[("serde", None)]),
                node("arcforge-quantum", &[]),
                node("arcforge-sfx", &[]),
                node("arcforge-core", &core),
                node("arcforge-cli", &[("arcforge-core", None), ("arcforge-sfx", Some("dev"))]),
                node("arcforge", &[("arcforge-core", None)]),
                node("serde", &[]),
            ]},
        })
    }

    #[test]
    fn crates_with_only_registry_dependencies_are_ready() {
        let waits = waits(&workspace(Vec::new(), &[]), Path::new("/w"), &mut absent).unwrap();
        assert!(waits.values().all(Waits::is_empty), "{waits:?}");
    }

    #[test]
    fn a_git_or_vendored_dependency_holds_back_its_crate_and_the_crates_above() {
        let metadata = workspace(
            vec![
                package(
                    "rars",
                    Some("git+https://github.com/stokaro/rars?rev=abc#abc"),
                    None,
                ),
                package("zip", None, None),
            ],
            &[
                ("rars", None),
                ("zip", Some("build")),
                ("serde", Some("dev")),
            ],
        );
        let waits = waits(&metadata, Path::new("/w"), &mut absent).unwrap();
        assert!(waits["arcforge-platform-fs"].is_empty());
        assert_eq!(
            waits["arcforge-core"].dependencies,
            BTreeSet::from([
                "rars 1.0.0 (https://github.com/stokaro/rars?rev=abc)".to_owned(),
                "zip 1.0.0 (vendor/zip)".to_owned(),
            ])
        );
        assert!(waits["arcforge-core"].crates.is_empty());
        assert!(waits["arcforge-cli"].dependencies.len() == 2);
        assert_eq!(
            waits["arcforge-cli"].crates,
            BTreeSet::from(["arcforge-core".to_owned()])
        );
    }

    #[test]
    fn a_fork_holds_back_its_crates_only_until_crates_io_has_its_version() {
        let metadata = workspace(
            vec![
                package(
                    "arcforge-rars",
                    Some("git+https://github.com/stokaro/rars?rev=abc#abc"),
                    None,
                ),
                package("zip", None, None),
            ],
            &[("arcforge-rars", None), ("zip", None)],
        );
        let mut asked = Vec::new();
        let mut published = |name: &str, version: &str| {
            asked.push(format!("{name} {version}"));
            Ok(true)
        };
        let found = waits(&metadata, Path::new("/w"), &mut published).unwrap();
        // A vendored crate that is not one of ArcForge's published builds
        // still holds its crate back.
        assert_eq!(
            found["arcforge-core"].dependencies,
            BTreeSet::from(["zip 1.0.0 (vendor/zip)".to_owned()])
        );
        assert!(
            asked.contains(&"arcforge-rars 1.0.0".to_owned()),
            "{asked:?}"
        );
        assert!(
            !asked.iter().any(|name| name.starts_with("zip")),
            "{asked:?}"
        );

        let found = waits(&metadata, Path::new("/w"), &mut absent).unwrap();
        assert!(
            found["arcforge-core"]
                .dependencies
                .contains("arcforge-rars 1.0.0 (https://github.com/stokaro/rars?rev=abc)"),
            "{found:?}"
        );
    }

    #[test]
    fn index_paths_follow_the_crates_io_layout() {
        assert_eq!(index_path("arcforge-zip"), "ar/cf/arcforge-zip");
        assert_eq!(index_path("Serde"), "se/rd/serde");
        assert_eq!(index_path("syn"), "3/s/syn");
        assert_eq!(index_path("cc"), "2/cc");
        assert_eq!(index_path("a"), "1/a");
    }

    #[test]
    fn a_development_dependency_holds_back_nothing() {
        let metadata = workspace(vec![package("zip", None, None)], &[("zip", Some("dev"))]);
        let waits = waits(&metadata, Path::new("/w"), &mut absent).unwrap();
        assert!(waits["arcforge-core"].is_empty(), "{waits:?}");
    }

    #[test]
    fn every_other_workspace_crate_has_publish_false() {
        let mut metadata = workspace(Vec::new(), &[]);
        metadata["packages"][PUBLISHED.len()]["publish"] = Value::Null;
        let error = waits(&metadata, Path::new("/w"), &mut absent)
            .unwrap_err()
            .to_string();
        assert!(error.contains("set publish = false"), "{error}");

        let root = crate::workspace_root().unwrap();
        waits(&crate::metadata(&root, true).unwrap(), &root, &mut absent).unwrap();
    }
}
