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
//! lists the files of the others. Packaging reads the crates.io index, so the
//! command needs network access and is not part of `cargo xtask check`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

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
    let waits = waits(&metadata, root)?;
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

fn package_named<'a>(metadata: &'a Value, name: &str) -> Result<&'a Value> {
    metadata["packages"]
        .as_array()
        .ok_or("metadata has no packages")?
        .iter()
        .find(|package| package["name"] == name)
        .ok_or_else(|| format!("no package {name}").into())
}

/// `publish = false` is an empty list of registries.
fn publishable(package: &Value) -> bool {
    package["publish"]
        .as_array()
        .is_none_or(|registries| !registries.is_empty())
}

/// For each crate of [`PUBLISHED`], what it waits for, after checking that
/// exactly those workspace crates can be published.
fn waits(metadata: &Value, root: &Path) -> Result<BTreeMap<String, Waits>> {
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
                    wait.dependencies.insert(describe(package));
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
        let waits = waits(&workspace(Vec::new(), &[]), Path::new("/w")).unwrap();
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
        let waits = waits(&metadata, Path::new("/w")).unwrap();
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
    fn a_development_dependency_holds_back_nothing() {
        let metadata = workspace(vec![package("zip", None, None)], &[("zip", Some("dev"))]);
        let waits = waits(&metadata, Path::new("/w")).unwrap();
        assert!(waits["arcforge-core"].is_empty(), "{waits:?}");
    }

    #[test]
    fn every_other_workspace_crate_has_publish_false() {
        let mut metadata = workspace(Vec::new(), &[]);
        metadata["packages"][PUBLISHED.len()]["publish"] = Value::Null;
        let error = waits(&metadata, Path::new("/w")).unwrap_err().to_string();
        assert!(error.contains("set publish = false"), "{error}");

        let root = crate::workspace_root().unwrap();
        waits(&crate::metadata(&root, true).unwrap(), &root).unwrap();
    }
}
