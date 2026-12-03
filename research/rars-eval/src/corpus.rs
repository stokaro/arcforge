//! Reading corpus: archives made by RAR itself, never by the candidate.
//!
//! * `reference`: made here by official RAR 7.23 from the source tree, with
//!   the exact commands recorded beside them.
//! * `libarchive`: libarchive's RAR test files, fetched at a pinned commit.
//! * `legacy`: RAR 1.3 to 2.50 archives made by the DOS and early Windows RAR
//!   releases, fetched from the rars repository at the evaluated tag.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::util::{Result, Tool, fresh_dir, sha256_bytes, sha256_file, snapshot};
use crate::{Outcome, source};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub sources: BTreeMap<String, Source>,
    pub cases: Vec<Case>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Source {
    pub repository: String,
    pub commit: String,
    pub license: String,
    /// Directory of the files inside the repository.
    pub prefix: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Case {
    pub id: String,
    /// `reference`, `libarchive` or `legacy`.
    pub source: String,
    /// Volumes in order; one file for a single archive.
    pub files: Vec<CaseFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    /// What the case exercises, for the capability matrix.
    pub features: Vec<String>,
    /// Who made it.
    pub encoder: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CaseFile {
    /// Path inside the source; `.uu` files are decoded on fetch.
    pub path: String,
    /// SHA-256 of the archive bytes, after decoding.
    #[serde(default)]
    pub sha256: String,
}

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub fn manifest_path() -> PathBuf {
    root().join("corpus/cases.json")
}

pub fn load() -> Result<Manifest> {
    Ok(serde_json::from_slice(&fs::read(manifest_path())?)?)
}

pub fn cache_dir() -> PathBuf {
    root().join("target/corpus")
}

impl Case {
    /// Where the archive files are on disk, in volume order.
    pub fn paths(&self) -> Vec<PathBuf> {
        self.files
            .iter()
            .map(|file| match self.source.as_str() {
                "reference" => root().join("corpus").join(&file.path),
                _ => cache_dir().join(&self.source).join(local_name(&file.path)),
            })
            .collect()
    }
}

/// The cached file keeps the source's directories, which tell same-named
/// files of different RAR versions apart.
fn local_name(path: &str) -> String {
    path.strip_suffix(".uu").unwrap_or(path).to_string()
}

/// curl options for one corpus file, so that a dead network fails in about
/// a minute instead of hanging. A connection that is not open in 15 seconds
/// and a transfer that stays under 1 KiB/s for 30 seconds count as timeouts.
/// curl retries timeouts and unknown hosts three times, 1, 2 and 4 seconds
/// apart; a refused connection fails at once.
const CURL_ARGS: &[&str] = &[
    "-sSfL",
    "--connect-timeout",
    "15",
    "--speed-limit",
    "1024",
    "--speed-time",
    "30",
    "--max-time",
    "120",
    "--retry",
    "3",
];

/// Download the third-party files with curl and check their hashes. A file
/// already on disk is downloaded again only when its hash does not match, so
/// a restored cache makes no requests. With `update`, record hashes that the
/// manifest does not have yet.
pub fn fetch(update: bool) -> Result<()> {
    let mut manifest = load()?;
    let mut changed = false;
    let (mut checked, mut third_party, mut downloaded) = (0, 0, 0);
    for case in &mut manifest.cases {
        if case.source == "reference" {
            for file in &case.files {
                let actual = sha256_file(&root().join("corpus").join(&file.path))?;
                if actual != file.sha256 {
                    return Err(format!("{}: {} has sha256 {actual}", case.id, file.path).into());
                }
                checked += 1;
            }
            continue;
        }
        let source = manifest
            .sources
            .get(&case.source)
            .ok_or_else(|| format!("{}: unknown source {}", case.id, case.source))?;
        let dir = cache_dir().join(&case.source);
        fs::create_dir_all(&dir)?;
        for file in &mut case.files {
            let target = dir.join(local_name(&file.path));
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            if !target.exists() || sha256_file(&target)? != file.sha256 {
                let mut raw = target.clone().into_os_string();
                raw.push(".download");
                let raw = PathBuf::from(raw);
                let url = format!(
                    "{}/raw/{}/{}{}",
                    source.repository, source.commit, source.prefix, file.path
                );
                let status = std::process::Command::new("curl")
                    .args(CURL_ARGS)
                    .arg("-o")
                    .arg(&raw)
                    .arg(&url)
                    .status()?;
                if !status.success() {
                    return Err(format!("download failed: {url}").into());
                }
                downloaded += 1;
                let bytes = fs::read(&raw)?;
                fs::remove_file(&raw)?;
                let bytes = if file.path.ends_with(".uu") {
                    uudecode(&bytes).ok_or_else(|| format!("{url}: not uuencoded"))?
                } else {
                    bytes
                };
                fs::write(&target, &bytes)?;
            }
            let actual = sha256_file(&target)?;
            if actual != file.sha256 {
                if update && file.sha256.is_empty() {
                    file.sha256 = actual;
                    changed = true;
                } else {
                    return Err(format!("{}: {} has sha256 {actual}", case.id, file.path).into());
                }
            }
            checked += 1;
            third_party += 1;
        }
    }
    if changed {
        write_json(&manifest_path(), &manifest)?;
    }
    println!(
        "checked {checked} corpus files against cases.json; \
         downloaded {downloaded} of {third_party} third-party files"
    );
    Ok(())
}

/// Decode the first uuencoded file in `text`.
fn uudecode(text: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(text).ok()?;
    let mut lines = text.lines().skip_while(|line| !line.starts_with("begin "));
    lines.next()?;
    let mut out = Vec::new();
    for line in lines {
        if line == "end" {
            return Some(out);
        }
        let bytes = line.as_bytes();
        let Some(&first) = bytes.first() else {
            continue;
        };
        let len = ((first.wrapping_sub(b' ')) & 0x3f) as usize;
        if len == 0 {
            continue;
        }
        let sextet = |at: usize| bytes.get(at).map_or(0, |c| c.wrapping_sub(b' ') & 0x3f);
        let mut decoded = Vec::with_capacity(len + 3);
        let mut at = 1;
        while decoded.len() < len {
            let (a, b, c, d) = (sextet(at), sextet(at + 1), sextet(at + 2), sextet(at + 3));
            decoded.push(a << 2 | b >> 4);
            decoded.push(b << 4 | c >> 2);
            decoded.push(c << 6 | d);
            at += 4;
        }
        decoded.truncate(len);
        out.extend_from_slice(&decoded);
    }
    None
}

pub fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    fs::write(path, text)?;
    Ok(())
}

/// The reference archives: each line is the case id, its RAR switches and
/// the features it covers.
pub const REFERENCE: &[(&str, &[&str], &[&str])] = &[
    ("ref-m0", &["-m0"], &["rar5", "stored"]),
    ("ref-m1", &["-m1"], &["rar5", "compressed", "level-1"]),
    ("ref-m3", &["-m3"], &["rar5", "compressed", "level-3"]),
    ("ref-m5", &["-m5"], &["rar5", "compressed", "level-5"]),
    (
        "ref-solid",
        &["-m3", "-s"],
        &["rar5", "compressed", "solid"],
    ),
    (
        "ref-password",
        &["-m3", "-psecret"],
        &["rar5", "compressed", "encrypted"],
    ),
    (
        "ref-header-encrypted",
        &["-m3", "-hpsecret"],
        &["rar5", "compressed", "encrypted", "header-encrypted"],
    ),
    (
        "ref-blake2",
        &["-m3", "-htb"],
        &["rar5", "compressed", "blake2sp"],
    ),
    (
        "ref-volumes",
        &["-m3", "-v32k"],
        &["rar5", "compressed", "volumes"],
    ),
    (
        "ref-solid-volumes",
        &["-m3", "-s", "-v32k"],
        &["rar5", "compressed", "solid", "volumes"],
    ),
    (
        "ref-recovery",
        &["-m3", "-rr10%"],
        &["rar5", "compressed", "recovery-record"],
    ),
    (
        "ref-comment",
        &["-m3", "-zCOMMENT"],
        &["rar5", "compressed", "comment"],
    ),
    (
        "ref-quick-open",
        &["-m3", "-qo+"],
        &["rar5", "compressed", "quick-open"],
    ),
    (
        "ref-times",
        &["-m3", "-tsm4", "-tsc4", "-tsa4"],
        &["rar5", "compressed", "timestamps"],
    ),
    (
        "ref-dict-128k",
        &["-m3", "-md128k"],
        &["rar5", "compressed", "dictionary-128k"],
    ),
];

pub const REFERENCE_PASSWORD: &str = "secret";

/// Make the reference archives with official RAR. The source tree gets its
/// symlink on systems that have them, stored as a link (`-ol`).
pub fn make_reference(rar: &Tool) -> Result<()> {
    let work = fresh_dir(&root().join("target/reference-work"))?;
    let tree = work.join("tree");
    source::materialize(&tree)?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(source::LINK_TARGET, tree.join(source::LINK_NAME))?;
    fs::write(work.join("COMMENT"), "ArcForge reference archive\n")?;
    let out = root().join("corpus/reference");
    fresh_dir(&out)?;
    let mut manifest = load()?;
    manifest.cases.retain(|case| case.source != "reference");
    let mut commands = Vec::new();
    for (id, switches, features) in REFERENCE {
        let archive = out.join(format!("{id}.rar"));
        let mut args: Vec<std::ffi::OsString> = ["a", "-ma5", "-r", "-ol", "-idq", "-y"]
            .map(Into::into)
            .to_vec();
        for switch in *switches {
            if let Some(file) = switch.strip_prefix("-z") {
                args.push(format!("-z{}", work.join(file).display()).into());
            } else {
                args.push(switch.into());
            }
        }
        args.push(archive.clone().into());
        args.push("*".into());
        let arg_refs: Vec<&OsStr> = args.iter().map(|arg| arg.as_os_str()).collect();
        let run = rar.run(&arg_refs, Some(&tree))?;
        if !run.ok() {
            return Err(format!("{id}: rar failed: {}", run.tail()).into());
        }
        let mut files: Vec<PathBuf> = fs::read_dir(&out)?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| {
                path.file_name()
                    .and_then(OsStr::to_str)
                    .is_some_and(|name| {
                        name == format!("{id}.rar") || name.starts_with(&format!("{id}.part"))
                    })
            })
            .collect();
        files.sort();
        let files = files
            .iter()
            .map(|path| -> Result<CaseFile> {
                Ok(CaseFile {
                    path: format!("reference/{}", path.file_name().unwrap().to_string_lossy()),
                    sha256: sha256_bytes(&fs::read(path)?),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        commands.push(format!(
            "rar a -ma5 -r -ol -idq -y {} {id}.rar *",
            switches.join(" ")
        ));
        manifest.cases.push(Case {
            id: id.to_string(),
            source: "reference".into(),
            files,
            password: switches
                .iter()
                .any(|switch| switch.starts_with("-p") || switch.starts_with("-hp"))
                .then(|| REFERENCE_PASSWORD.to_string()),
            features: features.iter().map(|feature| feature.to_string()).collect(),
            encoder: rar.version.clone(),
        });
    }
    manifest.cases.sort_by(|a, b| {
        (a.source.as_str(), a.id.as_str()).cmp(&(b.source.as_str(), b.id.as_str()))
    });
    write_json(&manifest_path(), &manifest)?;
    write_json(
        &out.join("commands.json"),
        &serde_json::json!({
            "encoder": rar.version,
            "source_tree": "src/source.rs, with the symlink created on disk",
            "commands": commands,
        }),
    )?;
    Ok(())
}

/// Extract a case with UnRAR into `dir` and describe the result.
pub fn unrar_outcome(unrar: &Tool, case: &Case, dir: &Path) -> Result<Outcome> {
    fresh_dir(dir)?;
    let password = match &case.password {
        Some(password) => format!("-p{password}"),
        None => "-p-".into(),
    };
    let first = &case.paths()[0];
    // UnRAR takes a destination only when it ends with a separator.
    let mut destination = dir.as_os_str().to_owned();
    destination.push(std::path::MAIN_SEPARATOR_STR);
    let args: Vec<&OsStr> = vec![
        OsStr::new("x"),
        OsStr::new("-y"),
        OsStr::new("-o+"),
        OsStr::new("-idq"),
        OsStr::new(&password),
        first.as_os_str(),
        &destination,
    ];
    let run = unrar.run(&args, None)?;
    let (entries, _) = snapshot(dir)?;
    // Exit code 10 means there was nothing to extract, not a failure.
    let ok = run.ok() || (run.status == Some(10) && entries.is_empty());
    Ok(Outcome {
        ok,
        error: (!ok).then(|| format!("exit {:?}: {}", run.status, run.tail())),
        entries,
    })
}

/// Extract a single-archive case with bsdtar, which reads without passwords.
pub fn bsdtar_outcome(bsdtar: &Tool, case: &Case, dir: &Path) -> Result<Outcome> {
    fresh_dir(dir)?;
    let first = &case.paths()[0];
    let args: Vec<&OsStr> = vec![
        OsStr::new("-x"),
        OsStr::new("-f"),
        first.as_os_str(),
        OsStr::new("-C"),
        dir.as_os_str(),
    ];
    let run = bsdtar.run(&args, None)?;
    let (entries, _) = snapshot(dir)?;
    Ok(Outcome {
        ok: run.ok(),
        error: (!run.ok()).then(|| format!("exit {:?}: {}", run.status, run.tail())),
        entries,
    })
}
