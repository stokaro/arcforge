//! `cargo xtask rars-pin`: check the rars commit ArcForge builds.
//!
//! ArcForge takes rars from the `arcforge` branch of stokaro/rars as a Git
//! dependency pinned to one commit (see `docs/reference/rars.md` and the
//! branch's `ARCFORGE.md`). This checks that the workspace and
//! `research/rars-eval` pin the same commit, that both lockfiles resolve
//! it, that the commit is on the fork's `arcforge` branch, and that the
//! reference names the commit and the upstream master commit the branch is
//! based on. Reading the branches needs Git and network access, so the
//! command is not part of `cargo xtask check`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::Result;

const FORK: &str = "https://github.com/stokaro/rars";
const UPSTREAM: &str = "https://github.com/bitplane/rars";
const MANIFESTS: [&str; 2] = ["Cargo.toml", "research/rars-eval/Cargo.toml"];
const LOCKFILES: [&str; 2] = ["Cargo.lock", "research/rars-eval/Cargo.lock"];
const REFERENCE: &str = "docs/reference/rars.md";
/// The fork's package once it is renamed for crates.io; the code still says
/// `rars` (docs/reference/rars.md#publishing-as-arcforge-rars).
const PUBLISHED_NAME: &str = "arcforge-rars";

/// Where the two branches are read from: refs fetched into a private
/// repository, or a clone of the fork the way `ARCFORGE.md` sets one up.
struct Branches {
    repository: PathBuf,
    fork: &'static str,
    upstream: &'static str,
}

/// Check the pin. `clone` is a clone of the fork with `origin/arcforge` and
/// `upstream/master`; without one both branches are fetched.
pub fn run(root: &Path, clone: Option<&Path>) -> Result<()> {
    let revision = pinned(root)?;
    let branches = match clone {
        Some(directory) => Branches {
            repository: directory.to_path_buf(),
            fork: "refs/remotes/origin/arcforge",
            upstream: "refs/remotes/upstream/master",
        },
        None => {
            let repository = std::env::var_os("CARGO_TARGET_DIR")
                .map_or_else(|| root.join("target"), PathBuf::from)
                .join("rars-pin");
            fetch(&repository)?;
            Branches {
                repository,
                fork: "refs/remotes/fork/arcforge",
                upstream: "refs/remotes/upstream/master",
            }
        }
    };
    let git = |args: &[&str]| -> Result<String> {
        let output = Command::new("git")
            .arg("-C")
            .arg(&branches.repository)
            .args(args)
            .output()?;
        if !output.status.success() {
            return Err(format!(
                "git {} failed in {}: {}",
                args.join(" "),
                branches.repository.display(),
                String::from_utf8_lossy(&output.stderr).trim()
            )
            .into());
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    let head = git(&[
        "rev-parse",
        "--verify",
        &format!("{}^{{commit}}", branches.fork),
    ])?;
    git(&["cat-file", "-e", &format!("{revision}^{{commit}}")]).map_err(|_| {
        format!(
            "the pinned rars commit {revision} is not in {FORK}; push it to the arcforge branch"
        )
    })?;
    let on_branch = Command::new("git")
        .arg("-C")
        .arg(&branches.repository)
        .args(["merge-base", "--is-ancestor", &revision, &head])
        .status()?;
    if !on_branch.success() {
        return Err(format!(
            "the pinned rars commit {revision} is not on the arcforge branch of {FORK} (head {head}); pin a commit of the branch"
        )
        .into());
    }
    let base = git(&["merge-base", &revision, branches.upstream])?;
    let modifications = git(&["rev-list", "--count", &format!("{base}..{revision}")])?;
    let behind = git(&["rev-list", "--count", &format!("{revision}..{head}")])?;
    check_reference(&read(root, REFERENCE)?, &revision, &base)?;
    println!(
        "rars is pinned to {revision}, {modifications} commits on upstream {base}; the arcforge branch is {behind} commits ahead of the pin."
    );
    Ok(())
}

fn read(root: &Path, path: &str) -> Result<String> {
    fs::read_to_string(root.join(path)).map_err(|error| format!("{path}: {error}").into())
}

/// The commit every manifest pins, after checking that each pins the fork
/// and the lockfiles resolve that commit.
fn pinned(root: &Path) -> Result<String> {
    let mut revisions = Vec::new();
    for manifest in MANIFESTS {
        revisions.push(
            manifest_revision(&read(root, manifest)?)
                .map_err(|error| format!("{manifest}: {error}"))?,
        );
    }
    let revision = revisions[0].clone();
    if let Some(other) = revisions.iter().position(|pin| *pin != revision) {
        return Err(format!(
            "{} pins rars at {revision} and {} at {}; pin the same commit",
            MANIFESTS[0], MANIFESTS[other], revisions[other]
        )
        .into());
    }
    for lockfile in LOCKFILES {
        check_lockfile(&read(root, lockfile)?, &revision)
            .map_err(|error| format!("{lockfile}: {error}"))?;
    }
    Ok(revision)
}

/// The `rev` of the `rars` dependency, which must come from the fork.
fn manifest_revision(manifest: &str) -> std::result::Result<String, String> {
    let lines: Vec<&str> = manifest
        .lines()
        .filter(|line| line.trim_start().starts_with("rars ="))
        .collect();
    let [line] = lines.as_slice() else {
        return Err(format!(
            "expected one rars dependency, found {}",
            lines.len()
        ));
    };
    if let Some(package) = quoted(line, "package")
        && package != PUBLISHED_NAME
    {
        return Err(format!(
            "the rars dependency takes the package {package}, not {PUBLISHED_NAME}"
        ));
    }
    let git = quoted(line, "git").ok_or("the rars dependency names no git repository")?;
    if git != FORK {
        return Err(format!("rars comes from {git}, not {FORK}"));
    }
    let revision = quoted(line, "rev").ok_or("the rars dependency pins no rev")?;
    if !is_full_sha(revision) {
        return Err(format!(
            "the rars rev {revision} is not a full lowercase commit SHA"
        ));
    }
    Ok(revision.to_owned())
}

/// The value of `key = "value"` in one line of TOML.
fn quoted<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let mut rest = line;
    while let Some(at) = rest.find(key) {
        let before = rest[..at].chars().next_back();
        let after = rest[at + key.len()..].trim_start();
        rest = &rest[at + key.len()..];
        if before.is_some_and(|character| character.is_alphanumeric() || character == '_') {
            continue;
        }
        if let Some(value) = after.strip_prefix('=') {
            let value = value.trim_start().strip_prefix('"')?;
            return value.split('"').next();
        }
    }
    None
}

fn is_full_sha(text: &str) -> bool {
    text.len() == 40
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// The lockfile holds one rars package, under its own name or as
/// `arcforge-rars`, resolved from the fork at `revision`.
fn check_lockfile(lockfile: &str, revision: &str) -> std::result::Result<(), String> {
    let sources: Vec<(&str, Option<&str>)> = lockfile
        .split("[[package]]")
        .filter_map(|package| {
            let name = package.lines().find_map(|line| {
                line.trim()
                    .strip_prefix("name = ")
                    .map(|name| name.trim_matches('"'))
            })?;
            (name == "rars" || name == PUBLISHED_NAME).then_some((name, package))
        })
        .map(|(name, package)| {
            let source = package
                .lines()
                .find_map(|line| line.trim().strip_prefix("source = "))
                .map(|source| source.trim_matches('"'));
            (name, source)
        })
        .collect();
    let expected = format!("git+{FORK}?rev={revision}#{revision}");
    match sources.as_slice() {
        [(_, Some(source))] if *source == expected => Ok(()),
        [(name, source)] => Err(format!(
            "{name} resolves to {}, not {expected}; run cargo update -p {name}",
            source.unwrap_or("a path")
        )),
        _ => Err(format!(
            "expected one rars package, found {}",
            sources.len()
        )),
    }
}

/// The reference names the pinned commit and the upstream base in full.
fn check_reference(reference: &str, revision: &str, base: &str) -> Result<()> {
    for (what, commit) in [("pinned rars commit", revision), ("upstream base", base)] {
        if !reference.contains(commit) {
            return Err(format!("{REFERENCE} does not name the {what}, {commit}").into());
        }
    }
    Ok(())
}

/// Fetch the fork's `arcforge` branch and upstream's `master` into a private
/// repository, commits only.
fn fetch(repository: &Path) -> Result<()> {
    if !repository.join("HEAD").exists() {
        fs::create_dir_all(repository)?;
        crate::run(
            Command::new("git")
                .arg("-C")
                .arg(repository)
                .args(["init", "--quiet", "--bare"]),
        )?;
    }
    let git = |args: &[&str]| crate::run(Command::new("git").arg("-C").arg(repository).args(args));
    for (remote, url, branch) in [("fork", FORK, "arcforge"), ("upstream", UPSTREAM, "master")] {
        git(&["config", &format!("remote.{remote}.url"), url])?;
        git(&["config", &format!("remote.{remote}.promisor"), "true"])?;
        git(&[
            "config",
            &format!("remote.{remote}.partialclonefilter"),
            "tree:0",
        ])?;
        git(&[
            "fetch",
            "--quiet",
            "--filter=tree:0",
            remote,
            &format!("+refs/heads/{branch}:refs/remotes/{remote}/{branch}"),
        ])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{check_lockfile, check_reference, manifest_revision, quoted};

    const REV: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn a_manifest_must_pin_the_fork_at_a_full_commit() {
        let manifest = format!(
            "[workspace.dependencies]\nrars = {{ git = \"https://github.com/stokaro/rars\", rev = \"{REV}\" }}\nzeroize = \"1\"\n"
        );
        assert_eq!(manifest_revision(&manifest).unwrap(), REV);
        // Renamed for crates.io, with the version the published crate has.
        let renamed = format!(
            "rars = {{ package = \"arcforge-rars\", version = \"=0.13.6\", git = \"https://github.com/stokaro/rars\", rev = \"{REV}\" }}\n"
        );
        assert_eq!(manifest_revision(&renamed).unwrap(), REV);
        for (manifest, problem) in [
            ("rars = { path = \"vendor/rars\" }\n", "no git repository"),
            (
                "rars = { git = \"https://github.com/bitplane/rars\", rev = \"abc\" }\n",
                "not https://github.com/stokaro/rars",
            ),
            (
                "rars = { git = \"https://github.com/stokaro/rars\", branch = \"arcforge\" }\n",
                "pins no rev",
            ),
            (
                "rars = { git = \"https://github.com/stokaro/rars\", rev = \"0123456\" }\n",
                "not a full lowercase commit SHA",
            ),
            ("serde = \"1\"\n", "found 0"),
            (
                "rars = { package = \"rars-fork\", git = \"https://github.com/stokaro/rars\", rev = \"abc\" }\n",
                "not arcforge-rars",
            ),
        ] {
            let error = manifest_revision(manifest).unwrap_err();
            assert!(error.contains(problem), "{manifest}: {error}");
        }
    }

    #[test]
    fn a_key_is_found_only_as_a_whole_word() {
        let line = "rars = { prerev = \"no\", rev = \"yes\" }";
        assert_eq!(quoted(line, "rev"), Some("yes"));
        assert_eq!(quoted(line, "git"), None);
    }

    #[test]
    fn the_lockfile_must_resolve_the_pinned_commit() {
        let lock = |source: &str| {
            format!(
                "[[package]]\nname = \"rand\"\nversion = \"1\"\n\n[[package]]\nname = \"rars\"\nversion = \"0.13.2+arcforge\"\n{source}dependencies = []\n"
            )
        };
        let pinned = format!("source = \"git+https://github.com/stokaro/rars?rev={REV}#{REV}\"\n");
        assert!(check_lockfile(&lock(&pinned), REV).is_ok());
        let other = pinned.replace("#0123", "#ffff");
        assert!(
            check_lockfile(&lock(&other), REV)
                .unwrap_err()
                .contains("cargo update -p rars")
        );
        assert!(
            check_lockfile(&lock(""), REV)
                .unwrap_err()
                .contains("a path")
        );
        assert!(check_lockfile("", REV).unwrap_err().contains("found 0"));
        let renamed = lock(&pinned).replace("name = \"rars\"", "name = \"arcforge-rars\"");
        assert!(check_lockfile(&renamed, REV).is_ok());
        assert!(
            check_lockfile(&renamed.replace("#0123", "#ffff"), REV)
                .unwrap_err()
                .contains("cargo update -p arcforge-rars")
        );
    }

    #[test]
    fn the_reference_must_name_the_pin_and_the_base() {
        let base = "fedcba9876543210fedcba9876543210fedcba98";
        let reference = format!("Pinned: `{REV}` on upstream `{base}`.");
        assert!(check_reference(&reference, REV, base).is_ok());
        let error = check_reference(&format!("Pinned: `{REV}`."), REV, base).unwrap_err();
        assert!(error.to_string().contains("upstream base"), "{error}");
    }
}
