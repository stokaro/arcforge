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
//! waits only until crates.io has its version. A version stays as it was
//! published, so a fork that changed since needs a new one: the command
//! compares its files with the published package. The same goes for a crate
//! with a version of its own ([`OWN_VERSION`]), which is compared with the
//! commit that its release tag names. Packaging and the checks of the forks
//! read crates.io, so the command needs network access and is not part of
//! `cargo xtask check`. That one, and `cargo xtask layers`, run
//! [`check_requirements`], which reads only the manifests.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::Result;

/// The crates published on crates.io, in the order of publication: each
/// comes after the workspace crates it depends on.
pub const PUBLISHED: [&str; 6] = [
    "arcforge-platform-fs",
    "arcforge-quantum",
    "arcforge-asar",
    "arcforge-sfx",
    "arcforge-core",
    "arcforge-cli",
];
/// The crates among [`PUBLISHED`] with a version of their own: they are for
/// any program and are released when they change. The others have the version
/// of the workspace and are released together. Such a crate names its version
/// in its own manifest, describes it in its `CHANGELOG.md`, and is asked for
/// with a normal requirement (`version = "0.1.0"`). [`check_requirements`]
/// says what is missing.
const OWN_VERSION: [&str; 1] = ["arcforge-asar"];
/// ArcForge's builds of other projects' crates. The workspace builds them
/// from a Git commit (`arcforge-rars`) or from `vendor/`; a package that
/// needs one names its crates.io version, published before it.
const FORKS: [&str; 3] = ["arcforge-rars", "arcforge-lzma-rust2", "arcforge-zip"];
/// Files every published crate carries.
const REQUIRED_FILES: [&str; 3] = ["Cargo.toml", "LICENSE", "README.md"];
/// crates.io refuses a larger `.crate` file.
const MAX_CRATE_BYTES: u64 = 10 * 1024 * 1024;
/// What a crate with a version of its own carries as well.
const CHANGELOG: &str = "CHANGELOG.md";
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
    let mut changed = Vec::new();
    for name in FORKS {
        changed.extend(changed_fork(root, package_named(&metadata, name)?)?);
    }
    if !changed.is_empty() {
        return Err(format!(
            "crates.io keeps a version as it was published, so a changed fork needs a new version (docs/development.md#publishing-on-cratesio):\n{}",
            changed.join("\n")
        )
        .into());
    }
    let compared = check_releases(root, &metadata)?;
    let waits = waits(&metadata, root, &mut |name, version| {
        Ok(published_version(name, version)?.is_some())
    })?;
    let ready: Vec<&str> = PUBLISHED
        .into_iter()
        .filter(|name| waits[*name].is_empty())
        .collect();
    let target = PathBuf::from(
        metadata["target_directory"]
            .as_str()
            .ok_or("metadata has no target directory")?,
    );
    // The files of every published crate, the waiting ones included.
    for name in PUBLISHED {
        let files = packaged_files(root, name)?;
        let changelog = OWN_VERSION.contains(&name).then_some(CHANGELOG);
        for required in REQUIRED_FILES.into_iter().chain(changelog) {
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
                .join(format!("{name}-{}.crate", version(&metadata, name)?));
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
    for line in compared {
        println!("{line}");
    }
    Ok(())
}

fn version<'a>(metadata: &'a Value, name: &str) -> Result<&'a str> {
    package_named(metadata, name)?["version"]
        .as_str()
        .ok_or_else(|| format!("{name} has no version").into())
}

/// The files that the package of a workspace crate would have.
fn packaged_files(root: &Path, name: &str) -> Result<BTreeSet<String>> {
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
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|file| file.trim().replace('\\', "/"))
        .collect())
}

/// The tag of the commit that a crate with a version of its own is published
/// from.
fn release_tag(name: &str, version: &str) -> String {
    format!("{name}-v{version}")
}

/// Refuses a crate of [`OWN_VERSION`] that changed since the release of its
/// version. Returns a line for each that says what it was compared with.
fn check_releases(root: &Path, metadata: &Value) -> Result<Vec<String>> {
    let mut lines = Vec::new();
    let mut changed = Vec::new();
    for name in OWN_VERSION {
        let version = version(metadata, name)?;
        let manifest = package_named(metadata, name)?["manifest_path"]
            .as_str()
            .ok_or_else(|| format!("{name} has no manifest path"))?;
        let folder = Path::new(manifest)
            .parent()
            .ok_or("the manifest has no folder")?;
        let tag = release_tag(name, version);
        match changed_since(folder, &tag, &packaged_files(root, name)?)? {
            None => lines.push(format!(
                "{name} {version}: this clone has no tag {tag}, so it was not checked whether the crate changed since a release"
            )),
            Some(files) if files.is_empty() => {
                lines.push(format!("{name} {version}: the same as at its tag {tag}"));
            }
            Some(files) => changed.push(format!("  {name} {version}: {}", files.join(", "))),
        }
    }
    if changed.is_empty() {
        return Ok(lines);
    }
    Err(format!(
        "a crate with a version of its own changed since the tag of that version; raise the version in its Cargo.toml, in the root Cargo.toml and in its {CHANGELOG} (docs/development.md#a-crate-with-its-own-version):\n{}",
        changed.join("\n")
    )
    .into())
}

/// The files of the crate in `folder` that would be another in its package
/// than at `tag`, or `None` if the clone does not have the tag. `packaged` is
/// what the package has now. What the manifest takes from the workspace is not
/// compared, since a new compiler for ArcForge is no change of the crate.
fn changed_since(
    folder: &Path,
    tag: &str,
    packaged: &BTreeSet<String>,
) -> Result<Option<Vec<String>>> {
    let git = |args: &[&str]| -> Result<Option<String>> {
        let output = Command::new("git")
            .arg("-C")
            .arg(folder)
            .args(["-c", "core.quotePath=false"])
            .args(args)
            .output()?;
        Ok(output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned()))
    };
    let commit = format!("refs/tags/{tag}^{{commit}}");
    if git(&["rev-parse", "--verify", "--quiet", &commit])?.is_none() {
        return Ok(None);
    }
    let files = |listed: Option<String>| -> Result<BTreeSet<String>> {
        Ok(listed
            .ok_or_else(|| format!("git cannot compare {} with {tag}", folder.display()))?
            .lines()
            .map(str::to_owned)
            .collect())
    };
    // Both print paths from the folder on.
    let released = files(git(&["ls-tree", "-r", "--name-only", &commit, "."])?)?;
    let differing = files(git(&[
        "diff",
        "--name-only",
        "--no-renames",
        "--relative",
        &commit,
        "--",
        ".",
    ])?)?;
    let now = packaged
        .iter()
        .filter(|file| !GENERATED_FILES.contains(&file.as_str()) || *file == "Cargo.toml")
        .filter(|file| *file != "Cargo.toml.orig")
        .filter(|file| differing.contains(*file) || !released.contains(*file));
    // A file that is gone is a change unless the package never had it.
    let excluded = excluded(&fs::read_to_string(folder.join("Cargo.toml"))?)?;
    let gone = released
        .iter()
        .filter(|file| !folder.join(file).exists())
        .filter(|file| {
            !excluded
                .iter()
                .any(|path| Path::new(file).starts_with(path))
        });
    Ok(Some(
        now.chain(gone)
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
    ))
}

/// The files and folders that a manifest leaves out of the package. An array
/// of texts on one line is the same in TOML and JSON.
fn excluded(manifest: &str) -> Result<Vec<String>> {
    let Some(list) = manifest
        .lines()
        .find_map(|line| line.strip_prefix("exclude = "))
    else {
        return Ok(Vec::new());
    };
    serde_json::from_str(list)
        .map_err(|error| format!("write `exclude = [\"...\"]` on one line: {error}").into())
}

/// The published libraries among [`PUBLISHED`]. Another program builds them
/// next to its own dependencies; `arcforge-cli` is built by itself.
const LIBRARIES: [&str; 5] = [
    "arcforge-platform-fs",
    "arcforge-quantum",
    "arcforge-asar",
    "arcforge-sfx",
    "arcforge-core",
];

/// Refuses a published library that asks for one exact version of another
/// project's crate, or sets an upper bound of its own. Cargo builds one version
/// of a crate for each compatible range, so such a library cannot be added to
/// a program that already uses a later one (#992). Also refuses a published
/// crate whose version is neither the one of the workspace nor described as
/// its own.
pub fn check_requirements(root: &Path) -> Result<()> {
    let metadata = crate::metadata(root, false)?;
    let wrong = wrong_versions(&metadata, &mut |name| {
        let manifest = package_named(&metadata, name)?["manifest_path"]
            .as_str()
            .ok_or_else(|| format!("{name} has no manifest path"))?;
        Ok(fs::read_to_string(Path::new(manifest).with_file_name(CHANGELOG)).unwrap_or_default())
    })?;
    if !wrong.is_empty() {
        return Err(format!(
            "the versions of the published crates do not fit docs/development.md#publishing-on-cratesio:\n{}",
            wrong.join("\n")
        )
        .into());
    }
    let narrow = narrow_requirements(&metadata)?;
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

/// What is wrong with the versions of the published crates. `changelog` gives
/// the text of a crate's `CHANGELOG.md`.
fn wrong_versions(
    metadata: &Value,
    changelog: &mut dyn FnMut(&str) -> Result<String>,
) -> Result<Vec<String>> {
    let shared = version(metadata, "arcforge-core")?;
    let mut wrong = Vec::new();
    for name in PUBLISHED {
        let version = version(metadata, name)?;
        if !OWN_VERSION.contains(&name) {
            if version != shared {
                wrong.push(format!(
                    "{name} has version {version} and the workspace {shared}; take version.workspace, or add the crate to OWN_VERSION in xtask/src/crates_io.rs"
                ));
            }
            continue;
        }
        if version.contains('-') {
            wrong.push(format!(
                "{name} {version}: a normal requirement does not match a pre-release"
            ));
        }
        let heading = format!("## {version}");
        if !changelog(name)?
            .lines()
            .any(|line| line == heading || line.starts_with(&format!("{heading} ")))
        {
            wrong.push(format!("{name}: its {CHANGELOG} has no “{heading}”"));
        }
        // ArcForge is tested with this version only. A package that asks for
        // an earlier one could be built with one that lacks what it needs.
        for package in metadata["packages"].as_array().into_iter().flatten() {
            for dependency in package["dependencies"].as_array().into_iter().flatten() {
                let requirement = dependency["req"].as_str().unwrap_or_default();
                if dependency["name"] == name && requirement != format!("^{version}") {
                    let user = package["name"].as_str().unwrap_or_default();
                    wrong.push(format!(
                        "{user} asks for {name} {requirement}; write version = \"{version}\""
                    ));
                }
            }
        }
    }
    Ok(wrong)
}

/// The requirements that are not "this version or a later compatible one".
/// ArcForge's own crates and its builds of other crates are released
/// together and name each other exactly, except those with a version of their
/// own; development dependencies do not reach a crate's users.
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
                || (PUBLISHED.contains(&name) && !OWN_VERSION.contains(&name))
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

/// The version of `name` on crates.io that `version` would be, from its
/// sparse index. Two versions that differ only after `+` are one there.
fn published_version(name: &str, version: &str) -> Result<Option<String>> {
    let Some(index) = download(&format!("https://index.crates.io/{}", index_path(name)))? else {
        return Ok(None);
    };
    let number = |version: &str| version.split('+').next().unwrap_or_default().to_owned();
    let wanted = number(version);
    Ok(String::from_utf8_lossy(&index)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|entry| entry["vers"].as_str().map(str::to_owned))
        .find(|published| number(published) == wanted))
}

/// The bytes at `url`, or `None` where the server has nothing there.
pub(crate) fn download(url: &str) -> Result<Option<Vec<u8>>> {
    let output = Command::new("curl")
        .args(["--silent", "--show-error", "--location"])
        .args(["--write-out", "\n%{http_code}", url])
        .output()
        .map_err(|error| format!("curl {url}: {error}"))?;
    let mut bytes = output.stdout;
    let end = bytes.iter().rposition(|&byte| byte == b'\n').unwrap_or(0);
    let status = String::from_utf8_lossy(&bytes[end..]).trim().to_owned();
    bytes.truncate(end);
    match (output.status.success(), &*status) {
        (true, "404") => Ok(None),
        (true, "200") => Ok(Some(bytes)),
        _ => Err(format!(
            "reading {url} failed: HTTP {status}, {}",
            String::from_utf8_lossy(&output.stderr).trim_end()
        )
        .into()),
    }
}

/// How the fork `package` differs from the one that crates.io has under its
/// version, if it has one.
fn changed_fork(root: &Path, package: &Value) -> Result<Option<String>> {
    let name = package["name"].as_str().ok_or("package has no name")?;
    let version = package["version"]
        .as_str()
        .ok_or("package has no version")?;
    let Some(published) = published_version(name, version)? else {
        return Ok(None);
    };
    let url = format!(
        "https://static.crates.io/crates/{name}/{name}-{}.crate",
        published.replace('+', "%2B")
    );
    let bytes = download(&url)?.ok_or_else(|| format!("{url} is missing"))?;
    let files = crate_files(&bytes)?;
    // A Git dependency is what its commit is.
    if let Some(source) = package["source"].as_str() {
        let commit = source.rsplit_once('#').map_or("", |(_, commit)| commit);
        let built = published_commit(&files);
        return Ok((built.as_deref() != Some(commit)).then(|| {
            format!(
                "  {name} {published}: published from commit {}, not {commit}",
                built.as_deref().unwrap_or("unknown")
            )
        }));
    }
    let manifest = Path::new(
        package["manifest_path"]
            .as_str()
            .ok_or("no manifest path")?,
    );
    let folder = manifest.parent().ok_or("the manifest has no folder")?;
    let output = crate::cargo(root)
        .args(["package", "--list", "--allow-dirty", "--manifest-path"])
        .arg(manifest)
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "cargo package --list for {name} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim_end()
        )
        .into());
    }
    let mut ours = BTreeMap::new();
    for file in String::from_utf8_lossy(&output.stdout).lines() {
        if !GENERATED_FILES.contains(&file) {
            let on_disk = if file == "Cargo.toml.orig" {
                "Cargo.toml"
            } else {
                file
            };
            ours.insert(file.to_owned(), fs::read(folder.join(on_disk))?);
        }
    }
    let changed = changed_files(&files, &ours);
    Ok((!changed.is_empty()).then(|| format!("  {name} {published}: {}", changed.join(", "))))
}

/// What Cargo writes into a package. `Cargo.toml.orig` is the crate's own
/// manifest.
const GENERATED_FILES: [&str; 3] = ["Cargo.toml", "Cargo.lock", ".cargo_vcs_info.json"];

/// The files of a `.crate` by their path in the crate.
fn crate_files(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    let mut files = BTreeMap::new();
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.to_string_lossy().replace('\\', "/");
        // All of them are in one folder, `name-version`.
        if let Some((_, path)) = path.split_once('/') {
            let mut data = Vec::new();
            entry.read_to_end(&mut data)?;
            files.insert(path.to_owned(), data);
        }
    }
    Ok(files)
}

/// The commit that a package was made from.
fn published_commit(files: &BTreeMap<String, Vec<u8>>) -> Option<String> {
    let info: Value = serde_json::from_slice(files.get(".cargo_vcs_info.json")?).ok()?;
    Some(info["git"]["sha1"].as_str()?.to_owned())
}

/// The files that only one of the two packages has or that differ, without
/// those that Cargo writes.
fn changed_files(
    published: &BTreeMap<String, Vec<u8>>,
    ours: &BTreeMap<String, Vec<u8>>,
) -> Vec<String> {
    let names: BTreeSet<&String> = published.keys().chain(ours.keys()).collect();
    names
        .into_iter()
        .filter(|name| !GENERATED_FILES.contains(&name.as_str()))
        .filter(|name| published.get(*name) != ours.get(*name))
        .map(|name| match &**name {
            "Cargo.toml.orig" => "Cargo.toml".to_owned(),
            name => name.to_owned(),
        })
        .collect()
}

/// A crate's file in the crates.io index, by the index's layout.
pub(crate) fn index_path(name: &str) -> String {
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
            {"name": "arcforge-asar", "req": "^0.1.0", "kind": null},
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
            {"name": "arcforge-asar", "req": "=0.1.0", "kind": null},
        ]));
        assert_eq!(
            narrow_requirements(&metadata).unwrap(),
            BTreeSet::from([
                "arcforge-core: arcforge-asar =0.1.0".to_owned(),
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
            ("arcforge-asar", None),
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
                node("arcforge-asar", &[("serde", None)]),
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
    fn a_fork_that_changed_since_its_publication_is_named_with_its_files() {
        let package = |files: &[(&str, &str)]| {
            let mut writer = tar::Builder::new(flate2::write::GzEncoder::new(
                Vec::new(),
                flate2::Compression::fast(),
            ));
            for (path, data) in files {
                let mut header = tar::Header::new_gnu();
                header.set_size(data.len() as u64);
                header.set_mode(0o644);
                writer
                    .append_data(&mut header, format!("fork-1.0.0/{path}"), data.as_bytes())
                    .unwrap();
            }
            writer.into_inner().unwrap().finish().unwrap()
        };
        let published = crate_files(&package(&[
            (
                ".cargo_vcs_info.json",
                r#"{"git": {"sha1": "abc"}, "path_in_vcs": ""}"#,
            ),
            ("Cargo.lock", "generated"),
            ("Cargo.toml", "generated"),
            ("Cargo.toml.orig", "[package]"),
            ("src/lib.rs", "one"),
            ("src/old.rs", "gone"),
        ]))
        .unwrap();
        assert_eq!(published_commit(&published).as_deref(), Some("abc"));
        let ours = |files: &[(&str, &str)]| -> BTreeMap<String, Vec<u8>> {
            files
                .iter()
                .map(|(name, data)| ((*name).to_owned(), data.as_bytes().to_vec()))
                .collect()
        };
        let same = ours(&[
            ("Cargo.toml.orig", "[package]"),
            ("src/lib.rs", "one"),
            ("src/old.rs", "gone"),
        ]);
        assert!(changed_files(&published, &same).is_empty());
        let changed = ours(&[
            ("Cargo.toml.orig", "[package] # new"),
            ("src/lib.rs", "two"),
            ("src/new.rs", "added"),
        ]);
        assert_eq!(
            changed_files(&published, &changed),
            ["Cargo.toml", "src/lib.rs", "src/new.rs", "src/old.rs"]
        );
    }

    #[test]
    fn a_crate_has_the_shared_version_or_describes_its_own() {
        let crates = |asar: &str, quantum: &str| {
            json!({"packages": PUBLISHED.map(|name| json!({
                "name": name,
                "version": match name {
                    "arcforge-asar" => asar,
                    "arcforge-quantum" => quantum,
                    _ => "0.2.0-dev",
                },
            }))})
        };
        let check = |metadata: &Value, changelog: &str| {
            wrong_versions(metadata, &mut |_| Ok(changelog.to_owned())).unwrap()
        };
        let good = crates("0.1.0", "0.2.0-dev");
        for heading in ["## 0.1.0", "## 0.1.0 (2026-12-24)"] {
            assert!(check(&good, &format!("# Changes\n\n{heading}\n")).is_empty());
        }
        let wrong = check(&good, "## 0.1.0-rc.1\n## 0.1.01\n");
        assert_eq!(wrong, ["arcforge-asar: its CHANGELOG.md has no “## 0.1.0”"]);
        let wrong = check(&crates("0.1.1-dev", "0.3.0"), "## 0.1.1-dev");
        assert_eq!(wrong.len(), 2, "{wrong:?}");
        assert!(wrong[0].contains("arcforge-quantum has version 0.3.0"));
        assert!(wrong[1].contains("does not match a pre-release"));
        let mut old = good.clone();
        old["packages"][4]["dependencies"] = json!([{"name": "arcforge-asar", "req": "=0.1.0"}]);
        assert_eq!(
            check(&old, "## 0.1.0"),
            ["arcforge-core asks for arcforge-asar =0.1.0; write version = \"0.1.0\""]
        );
    }

    /// A release is a tag. The files that the package leaves out can change
    /// without a new version.
    #[test]
    fn a_crate_that_changed_since_its_tag_is_named_with_its_files() {
        let root =
            std::env::temp_dir().join(format!("arcforge-own-version-{}", std::process::id()));
        let folder = root.join("crates/one");
        let write = |path: &str, text: &str| {
            let path = folder.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(["-c", "user.name=test", "-c", "user.email=test@example.org"])
                .args(["-c", "commit.gpgSign=false", "-c", "tag.gpgSign=false"])
                .args(["-c", "core.autocrlf=false"])
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        };
        let exclude = "exclude = [\"fuzz\", \"tests/fixtures.rs\"]\n";
        write("Cargo.toml", exclude);
        for path in [
            "src/lib.rs",
            "src/old.rs",
            "fuzz/target.rs",
            "tests/fixtures.rs",
        ] {
            write(path, "one\n");
        }
        git(&["init", "--quiet"]);
        git(&["add", "."]);
        git(&["commit", "--quiet", "-m", "release"]);
        let tag = release_tag("one", "1.0.0");
        assert_eq!(tag, "one-v1.0.0");
        let changed = |files: &[&str]| {
            let generated = [
                ".cargo_vcs_info.json",
                "Cargo.lock",
                "Cargo.toml",
                "Cargo.toml.orig",
            ];
            let packaged = files.iter().chain(&generated).map(|&file| file.to_owned());
            changed_since(&folder, &tag, &packaged.collect()).unwrap()
        };
        let before = ["src/lib.rs", "src/old.rs"];
        assert_eq!(changed(&before), None);
        git(&["tag", "-m", "one", &tag]);
        assert_eq!(changed(&before), Some(Vec::new()));

        // Another crate, and what is not in the package.
        fs::write(root.join("other"), "new").unwrap();
        write("fuzz/target.rs", "two\n");
        fs::remove_file(folder.join("tests/fixtures.rs")).unwrap();
        assert_eq!(changed(&before), Some(Vec::new()));

        write("src/lib.rs", "two\n");
        write("src/new.rs", "one\n");
        fs::remove_file(folder.join("src/old.rs")).unwrap();
        let names = ["src/lib.rs", "src/new.rs", "src/old.rs"].map(str::to_owned);
        assert_eq!(
            changed(&names.each_ref().map(|name| &**name)[..2]),
            Some(names.to_vec())
        );
        // The same after a commit, and with a changed manifest.
        write("Cargo.toml", &format!("# new\n{exclude}"));
        git(&["add", "."]);
        git(&["commit", "--quiet", "-m", "change"]);
        let files = changed(&["src/lib.rs", "src/new.rs"]).unwrap();
        assert_eq!(
            files,
            ["Cargo.toml", "src/lib.rs", "src/new.rs", "src/old.rs"]
        );
        let _ = fs::remove_dir_all(&root);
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
