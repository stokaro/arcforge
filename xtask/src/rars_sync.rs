//! `cargo xtask rars-sync`: compare `vendor/rars` with the upstream revision
//! it was taken from, packaged the way crates.io packages it, and fail on a
//! changed file that no recorded modification lists.
//!
//! `vendor/rars-upstream.json` is the one place that records the upstream
//! URL, revision and crate path, and lists each modification with the files
//! it changes. The reference, `docs/reference/rars.md`, must name the same
//! revision and give each modification a section of the same title, so the
//! record and the prose cannot drift apart.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::Result;

const MANIFEST: &str = "vendor/rars-upstream.json";
const VENDORED: &str = "vendor/rars";
const REFERENCE: &str = "docs/reference/rars.md";

struct Upstream {
    url: String,
    revision: String,
    path: String,
    package: String,
}

struct Modification {
    title: String,
    files: Vec<String>,
}

/// Compare the copy with upstream. `checkout` is an existing clone at the
/// recorded revision; without one the revision is fetched, which needs
/// network access.
pub fn run(root: &Path, checkout: Option<&Path>) -> Result<()> {
    let (upstream, modifications) = read_manifest(root)?;
    check_reference(root, &upstream, &modifications)?;
    let work = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| root.join("target"), PathBuf::from)
        .join("rars-sync");
    fs::create_dir_all(&work)?;
    let checkout = match checkout {
        Some(directory) => {
            check_revision(directory, &upstream.revision)?;
            directory.to_path_buf()
        }
        None => fetch(&upstream, &work)?,
    };
    let packaged = package(&checkout, &upstream, &work)?;
    let changed = changed_files(&packaged, &root.join(VENDORED))?;
    let problems = coverage(&changed, &modifications);
    if !problems.is_empty() {
        return Err(format!(
            "{VENDORED} and upstream {} at {} differ outside the modifications {MANIFEST} lists:\n{}",
            upstream.url,
            upstream.revision,
            problems.join("\n")
        )
        .into());
    }
    println!(
        "{VENDORED} is upstream {} at {} with {} recorded modifications ({} files changed).",
        upstream.url,
        &upstream.revision[..12],
        modifications.len(),
        changed.len()
    );
    Ok(())
}

fn read_manifest(root: &Path) -> Result<(Upstream, Vec<Modification>)> {
    let value: Value = serde_json::from_slice(
        &fs::read(root.join(MANIFEST)).map_err(|error| format!("{MANIFEST}: {error}"))?,
    )?;
    if value["schema"].as_u64() != Some(1) {
        return Err(format!("{MANIFEST}: expected schema 1").into());
    }
    let text = |key: &str| -> Result<String> {
        value["upstream"][key]
            .as_str()
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| format!("{MANIFEST}: upstream.{key} must be a nonempty string").into())
    };
    let upstream = Upstream {
        url: text("url")?,
        revision: text("revision")?,
        path: text("path")?,
        package: text("package")?,
    };
    if upstream.revision.len() != 40
        || !upstream
            .revision
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(
            format!("{MANIFEST}: upstream.revision must be a full lowercase Git SHA").into(),
        );
    }
    let modifications = value["modifications"]
        .as_array()
        .ok_or_else(|| format!("{MANIFEST}: modifications must be an array"))?
        .iter()
        .map(|entry| {
            let title = entry["title"]
                .as_str()
                .filter(|title| !title.is_empty())
                .ok_or_else(|| format!("{MANIFEST}: each modification needs a title"))?;
            let files = entry["files"]
                .as_array()
                .filter(|files| !files.is_empty())
                .ok_or_else(|| format!("{MANIFEST}: {title}: files must be a nonempty array"))?
                .iter()
                .map(|file| {
                    file.as_str()
                        .filter(|file| is_relative_path(file))
                        .map(str::to_owned)
                        .ok_or_else(|| {
                            format!("{MANIFEST}: {title}: {file} is not a relative path").into()
                        })
                })
                .collect::<Result<Vec<_>>>()?;
            Ok(Modification {
                title: title.to_owned(),
                files,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((upstream, modifications))
}

fn is_relative_path(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['\\', ':'])
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// The reference names the recorded revision, and its modification sections
/// are the ones the manifest lists, in the same order.
fn check_reference(root: &Path, upstream: &Upstream, modifications: &[Modification]) -> Result<()> {
    let reference = fs::read_to_string(root.join(REFERENCE))
        .map_err(|error| format!("{REFERENCE}: {error}"))?;
    if !reference.contains(&upstream.revision) {
        return Err(format!(
            "{REFERENCE} does not name the upstream revision {MANIFEST} records, {}",
            upstream.revision
        )
        .into());
    }
    let sections = modification_sections(&reference);
    let listed: Vec<&str> = modifications
        .iter()
        .map(|entry| entry.title.as_str())
        .collect();
    if sections != listed {
        return Err(format!(
            "the modification sections of {REFERENCE} and the list in {MANIFEST} differ:\n  {REFERENCE}: {sections:?}\n  {MANIFEST}: {listed:?}"
        )
        .into());
    }
    Ok(())
}

/// The `###` headings under `## Modifications`, up to the next `##`.
fn modification_sections(reference: &str) -> Vec<&str> {
    let mut inside = false;
    let mut sections = Vec::new();
    for line in reference.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            inside = heading.trim() == "Modifications";
        } else if inside && let Some(title) = line.strip_prefix("### ") {
            sections.push(title.trim());
        }
    }
    sections
}

fn check_revision(directory: &Path, revision: &str) -> Result<()> {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(["rev-parse", "HEAD"])
        .output()?;
    let head = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() || head.trim() != revision {
        return Err(format!(
            "{} is not a checkout of {revision} (HEAD {})",
            directory.display(),
            head.trim()
        )
        .into());
    }
    Ok(())
}

/// A shallow clone of the recorded revision, reused while it is there.
fn fetch(upstream: &Upstream, work: &Path) -> Result<PathBuf> {
    let directory = work.join(format!("upstream-{}", upstream.revision));
    if check_revision(&directory, &upstream.revision).is_ok() {
        return Ok(directory);
    }
    if directory.exists() {
        fs::remove_dir_all(&directory)?;
    }
    fs::create_dir_all(&directory)?;
    let git = |args: &[&str]| crate::run(Command::new("git").arg("-C").arg(&directory).args(args));
    git(&["init", "--quiet"])?;
    git(&[
        "fetch",
        "--quiet",
        "--depth",
        "1",
        &upstream.url,
        &upstream.revision,
    ])?;
    git(&["checkout", "--quiet", "--detach", "FETCH_HEAD"])?;
    check_revision(&directory, &upstream.revision)?;
    Ok(directory)
}

/// `cargo package` of the upstream crate, unpacked: the tree the copy began
/// as. A checkout with uncommitted changes is refused by cargo.
fn package(checkout: &Path, upstream: &Upstream, work: &Path) -> Result<PathBuf> {
    let target = work.join("package-target");
    if target.exists() {
        fs::remove_dir_all(&target)?;
    }
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    crate::cargo_env::without_cargo_run_vars(&mut command);
    command
        .current_dir(checkout.join(&upstream.path))
        .args(["package", "--no-verify", "--quiet", "-p", &upstream.package])
        .arg("--target-dir")
        .arg(&target);
    crate::run(&mut command)?;
    let crates: Vec<PathBuf> = fs::read_dir(target.join("package"))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "crate")
        })
        .collect();
    let [archive] = crates.as_slice() else {
        return Err(format!("cargo package left {} crate files, not one", crates.len()).into());
    };
    let unpacked = work.join("packaged");
    if unpacked.exists() {
        fs::remove_dir_all(&unpacked)?;
    }
    fs::create_dir_all(&unpacked)?;
    tar::Archive::new(flate2::read::GzDecoder::new(fs::File::open(archive)?)).unpack(&unpacked)?;
    // The archive holds one directory, `<package>-<version>`.
    let mut entries = fs::read_dir(&unpacked)?;
    let root = entries.next().ok_or("the packaged crate is empty")??.path();
    if entries.next().is_some() {
        return Err("the packaged crate holds more than one top-level directory".into());
    }
    Ok(root)
}

/// The relative paths that differ between the two trees: changed, added or
/// removed. A `target` directory at the top of the copy is a build, not part
/// of it.
fn changed_files(upstream: &Path, copy: &Path) -> Result<BTreeSet<String>> {
    let upstream_files = files(upstream)?;
    let copy_files = files(copy)?;
    let mut changed = BTreeSet::new();
    for path in upstream_files.union(&copy_files) {
        let differs = match (upstream_files.contains(path), copy_files.contains(path)) {
            (true, true) => fs::read(upstream.join(path))? != fs::read(copy.join(path))?,
            _ => true,
        };
        if differs {
            changed.insert(path.clone());
        }
    }
    Ok(changed)
}

fn files(root: &Path) -> Result<BTreeSet<String>> {
    let mut found = BTreeSet::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(relative) = pending.pop() {
        for entry in fs::read_dir(root.join(&relative))? {
            let entry = entry?;
            let name = entry.file_name();
            let path = relative.join(&name);
            let kind = entry.file_type()?;
            if kind.is_dir() {
                if !(relative.as_os_str().is_empty() && name == "target") {
                    pending.push(path);
                }
            } else {
                let text = path
                    .to_str()
                    .ok_or_else(|| format!("{} is not UTF-8", path.display()))?;
                found.insert(text.replace('\\', "/"));
            }
        }
    }
    Ok(found)
}

/// A changed file no modification lists, and a listed file that is the same
/// as upstream's, each as a line of the report.
fn coverage(changed: &BTreeSet<String>, modifications: &[Modification]) -> Vec<String> {
    let listed: BTreeSet<&str> = modifications
        .iter()
        .flat_map(|entry| entry.files.iter().map(String::as_str))
        .collect();
    let mut problems: Vec<String> = changed
        .iter()
        .filter(|path| !listed.contains(path.as_str()))
        .map(|path| format!("  {path}: changed, but no modification lists it"))
        .collect();
    for entry in modifications {
        for path in &entry.files {
            if !changed.contains(path) {
                problems.push(format!(
                    "  {path}: listed by \"{}\", but the same as upstream's",
                    entry.title
                ));
            }
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::{Modification, coverage, modification_sections};
    use std::collections::BTreeSet;

    #[test]
    fn a_changed_file_must_be_listed_and_a_listed_file_must_be_changed() {
        let changed: BTreeSet<String> = ["Cargo.toml", "src/lib.rs", "src/new.rs"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        let modifications = [
            Modification {
                title: "One".into(),
                files: vec!["Cargo.toml".into(), "src/lib.rs".into()],
            },
            Modification {
                title: "Two".into(),
                files: vec!["src/lib.rs".into(), "src/gone.rs".into()],
            },
        ];
        assert_eq!(
            coverage(&changed, &modifications),
            [
                "  src/new.rs: changed, but no modification lists it",
                "  src/gone.rs: listed by \"Two\", but the same as upstream's",
            ]
        );
    }

    #[test]
    fn only_the_sections_under_modifications_count() {
        let reference = "# rars\n### Not this\n## Modifications\n### First\ntext\n### Second\n## Retired\n### Old\n";
        assert_eq!(modification_sections(reference), ["First", "Second"]);
    }
}
