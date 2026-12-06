//! RAR 7 dictionaries over 4 GiB (#405).
//!
//! RAR 7 writes a dictionary over 4 GiB in its v70 member format, and only
//! data that repeats more than 4 GiB back needs one. The input is one file of
//! 64 MiB of noise, 4 GiB of zeros and the same 64 MiB again, so the second
//! copy starts 4160 MiB after the first, and a small text file. Official RAR
//! packs it with a 4224 MiB dictionary (4 GiB and one 32nd, the smallest RAR 7
//! size above 4 GiB), which reaches the first copy, and with 4 GiB, which
//! does not: the difference in size shows the larger dictionary was used.
//! rars, UnRAR and `arcforge-cli` then list, test and extract the archives,
//! each operation in its own process for its time and peak memory, and rars
//! tries to write the same archive.
//!
//! `dict [--out DIR] [--keep]` needs official RAR for the archives; `--keep`
//! reuses the input and archives an earlier run left in DIR. The work needs
//! about 13 GiB of disk and 11 GiB of memory.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use rars::{ArchiveReadOptions, ArchiveReader, ArchiveVersion, Builder};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::bench::{self, Measure, os};
use crate::source::{Noise, words};
use crate::util::{Entry, Result, Tool, fresh_dir, hex, sha256_bytes, snapshot};
use crate::{Outcome, Tools, Verdict, compare, corpus};

/// The file that needs the large dictionary, and a small one beside it.
pub const BIG: &str = "long-repeat.bin";
pub const NOTES: &str = "notes.txt";
const MIB: u64 = 1 << 20;
/// The noise at the start and again at the end of [`BIG`].
const BLOCK: u64 = 64 * MIB;
/// The zeros between the two copies.
const GAP: u64 = 4096 * MIB;
/// 4 GiB and one 32nd: the smallest RAR 7 dictionary above 4 GiB.
pub const DICTIONARY: u64 = 4224 * MIB;
/// What RAR, UnRAR and ArcForge unpack by default.
pub const FOUR_GIB: u64 = 4096 * MIB;
// The repeat lies beyond 4 GiB and within the dictionary.
const _: () = assert!(BLOCK + GAP > FOUR_GIB && BLOCK + GAP + BLOCK <= DICTIONARY);
const NOISE_SEED: u64 = 405;
const NOTES_BYTES: usize = 64 * 1024;

/// One measured operation.
#[derive(Serialize)]
pub struct Step {
    pub archive: String,
    pub step: String,
    pub tool: String,
    pub ok: bool,
    pub ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peak_rss_mib: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    /// The tool's last output lines, the error, or how the extracted tree
    /// compares with the source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// A member as rars lists it.
#[derive(Serialize)]
pub struct Member {
    pub name: String,
    pub size: u64,
    pub packed: u64,
    /// 0 for the RAR 5 algorithm, 1 for RAR 7's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub algorithm: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<u8>,
    /// What the header declares; absent for stored members.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dictionary: Option<u64>,
}

#[derive(Serialize)]
pub struct ArchiveReport {
    pub id: String,
    pub made_by: String,
    pub command: Vec<String>,
    pub bytes: u64,
    pub rars_members: Vec<Member>,
    /// `Compression:` of each member in `unrar lta`.
    pub unrar_compression: BTreeMap<String, String>,
}

/// The dictionary a RAR 5 or RAR 7 compression-info field declares, as the
/// RAR 5.0 format description gives it: 128 KiB doubled N times, and for the
/// RAR 7 algorithm, F 32nds of that added.
pub fn declared_dictionary(info: u64) -> (u8, u8, u64) {
    let algorithm = (info & 0x3f) as u8;
    let method = ((info >> 7) & 7) as u8;
    let base = (128 * 1024u64) << ((info >> 10) & 0x1f);
    let fraction = if algorithm == 1 {
        (info >> 15) & 0x1f
    } else {
        0
    };
    (algorithm, method, base + base / 32 * fraction)
}

fn members(path: &Path) -> std::result::Result<Vec<Member>, String> {
    let archive = ArchiveReader::read_path(path).map_err(|error| crate::read::describe(&error))?;
    Ok(archive
        .members()
        .map(|member| {
            let (algorithm, method, dictionary) = match &member.detail {
                rars::ArchiveMemberDetail::Rar50Plus {
                    compression_info, ..
                } => {
                    let (algorithm, method, dictionary) = declared_dictionary(*compression_info);
                    (
                        Some(algorithm),
                        Some(method),
                        (!member.meta.is_stored && !member.meta.is_directory).then_some(dictionary),
                    )
                }
                _ => (None, None, None),
            };
            Member {
                name: String::from_utf8_lossy(&member.meta.name).into_owned(),
                size: member.meta.unpacked_size,
                packed: member.meta.packed_size,
                algorithm,
                method,
                dictionary,
            }
        })
        .collect())
}

/// Write the input below `dir` and return what every reader must give back.
/// The zeros between the copies are a hole where the file system has them.
fn make_input(dir: &Path, write: bool) -> Result<BTreeMap<String, Entry>> {
    let mut block = vec![0; BLOCK as usize];
    Noise::new(NOISE_SEED).fill(&mut block);
    let notes = words(NOISE_SEED, NOTES_BYTES);
    if write {
        fresh_dir(dir)?;
        let mut file = fs::File::create(dir.join(BIG))?;
        file.write_all(&block)?;
        file.seek(SeekFrom::Start(BLOCK + GAP))?;
        file.write_all(&block)?;
        file.sync_all()?;
        fs::write(dir.join(NOTES), &notes)?;
    }
    let mut hasher = Sha256::new();
    hasher.update(&block);
    let zeros = vec![0; MIB as usize];
    for _ in 0..GAP / MIB {
        hasher.update(&zeros);
    }
    hasher.update(&block);
    let mut expected = BTreeMap::new();
    expected.insert(
        BIG.to_string(),
        Entry::File {
            size: 2 * BLOCK + GAP,
            sha256: hex(&hasher.finalize()),
        },
    );
    expected.insert(
        NOTES.to_string(),
        Entry::File {
            size: notes.len() as u64,
            sha256: sha256_bytes(&notes),
        },
    );
    Ok(expected)
}

fn mib(bytes: Option<u64>) -> Option<f64> {
    bytes.map(|bytes| (bytes as f64 / 1048576.0 * 10.0).round() / 10.0)
}

fn step(archive: &str, name: &str, tool: &str, measure: &Measure, ok: bool) -> Step {
    Step {
        archive: archive.into(),
        step: name.into(),
        tool: tool.into(),
        ok,
        ms: (measure.ms * 10.0).round() / 10.0,
        cpu_ms: measure.cpu_ms.map(|ms| ms.round()),
        peak_rss_mib: mib(measure.peak_rss),
        exit_code: measure.exit_code,
        detail: measure.error.clone(),
    }
}

/// The last lines of a tool's log.
fn tail(log: &Path, lines: usize) -> String {
    let text = fs::read_to_string(log).unwrap_or_default();
    let kept: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    kept[kept.len().saturating_sub(lines)..].join(" | ")
}

/// Run an external tool in its own measured process, keeping its output.
fn tool_step(
    work: &Path,
    archive: &str,
    name: &str,
    label: &str,
    program: &Path,
    args: &[&dyn AsRef<OsStr>],
) -> Result<Step> {
    let log = work.join(format!("{archive}-{}.log", name.replace(' ', "-")));
    let mut full = os(&[&"exec-log", &log, &program]);
    full.extend(os(args));
    let measure = bench::measure(&full)?;
    let mut row = step(archive, name, label, &measure, measure.exit_code == Some(0));
    row.detail = Some(tail(&log, 4));
    Ok(row)
}

/// Compare an extracted tree with the source, then remove it.
fn check_tree(dest: &Path, expected: &BTreeMap<String, Entry>) -> Result<(bool, String)> {
    let (entries, _) = snapshot(dest)?;
    let found = Outcome {
        ok: true,
        error: None,
        entries,
    };
    let source = Outcome {
        ok: true,
        error: None,
        entries: expected.clone(),
    };
    let (verdict, notes) = compare(&found, &source);
    fresh_dir(dest)?;
    Ok(match verdict {
        Verdict::Agree => (true, "names, sizes and SHA-256 match the source".into()),
        _ => (false, notes.join("; ")),
    })
}

fn print(row: &Step) {
    println!(
        "{:<11} {:<28} {:<11} {:<5} {:>10.1} s {:>9} MiB  {}",
        row.archive,
        row.step,
        row.tool,
        if row.ok { "ok" } else { "FAIL" },
        row.ms / 1000.0,
        row.peak_rss_mib
            .map_or("-".into(), |mib| format!("{mib:.0}")),
        row.detail.as_deref().unwrap_or("")
    );
}

pub fn run(tools: &Tools, args: &[String]) -> Result<()> {
    let out = crate::flag(args, "--out")
        .map(PathBuf::from)
        .unwrap_or_else(|| corpus::root().join("target/report"));
    let out = std::path::absolute(out)?;
    let keep = args.iter().any(|arg| arg == "--keep");
    let work = out.join("dict");
    if !keep {
        fresh_dir(&work)?;
    }
    fs::create_dir_all(&work)?;
    let input = work.join("input");
    let reuse_input = keep && input.join(BIG).is_file() && input.join(NOTES).is_file();
    let expected = make_input(&input, !reuse_input)?;
    let dest = fresh_dir(&work.join("dest"))?;
    let cli = Tool::find("arcforge-cli", "ARCFORGE_CLI", &["arcforge-cli"]);
    let mut steps: Vec<Step> = Vec::new();
    let mut archives: Vec<ArchiveReport> = Vec::new();
    let record = |row: Step, steps: &mut Vec<Step>| {
        print(&row);
        steps.push(row);
    };

    // Official RAR: the dictionary over 4 GiB, and 4 GiB for comparison.
    // RAR 7 chooses the v70 format itself for a dictionary over 4 GiB.
    let made: Vec<(&str, String)> = vec![
        ("rar-4224m", format!("-md{}m", DICTIONARY / MIB)),
        ("rar-4g", "-md4g".into()),
    ];
    for (id, switch) in &made {
        let archive = work.join(format!("{id}.rar"));
        let command: Vec<String> = [
            "rar", "a", "-m3", switch, "-ep1", "-idq", "-y", "ARCHIVE", BIG, NOTES,
        ]
        .map(String::from)
        .to_vec();
        if let Some(rar) = &tools.rar
            && !(keep && archive.is_file())
        {
            let _ = fs::remove_file(&archive);
            let row = tool_step(
                &work,
                id,
                "create",
                "RAR 7.23",
                &rar.path,
                &[
                    &"a",
                    &"-m3",
                    switch,
                    &"-ep1",
                    &"-idq",
                    &"-y",
                    &archive,
                    &input.join(BIG),
                    &input.join(NOTES),
                ],
            )?;
            record(row, &mut steps);
        }
        if !archive.is_file() {
            continue;
        }
        archives.push(ArchiveReport {
            id: id.to_string(),
            made_by: tools
                .rar
                .as_ref()
                .map_or("official RAR".into(), |rar| rar.version.clone()),
            command,
            bytes: fs::metadata(&archive)?.len(),
            rars_members: members(&archive).unwrap_or_default(),
            unrar_compression: tools
                .unrar
                .as_ref()
                .map(|unrar| unrar_compression(unrar, &archive))
                .transpose()?
                .unwrap_or_default(),
        });
    }

    let limit = FOUR_GIB.to_string();
    for (id, _) in &made {
        let archive = work.join(format!("{id}.rar"));
        if !archive.is_file() {
            continue;
        }
        let large = *id == "rar-4224m";
        let measure = bench::measure(&os(&[&"dict-open", &archive]))?;
        let ok = measure.error.is_none();
        record(step(id, "list", "rars", &measure, ok), &mut steps);
        let measure = bench::measure(&os(&[&"dict-test", &archive, &"none"]))?;
        let ok = measure.error.is_none();
        record(step(id, "test", "rars", &measure, ok), &mut steps);
        // ArcForge's provider read with this limit (DICTIONARY_LIMIT) until #583.
        let measure = bench::measure(&os(&[&"dict-test", &archive, &limit]))?;
        let ok = measure.error.is_none() != large;
        record(
            step(id, "test with a 4 GiB limit", "rars", &measure, ok),
            &mut steps,
        );
        if large {
            let measure = bench::measure(&os(&[&"dict-extract", &archive, &dest]))?;
            let mut row = step(id, "extract", "rars", &measure, measure.error.is_none());
            if row.ok {
                let (same, detail) = check_tree(&dest, &expected)?;
                row.ok = same;
                row.detail = Some(detail);
            }
            fresh_dir(&dest)?;
            record(row, &mut steps);
        }
        if let Some(unrar) = &tools.unrar {
            let row = tool_step(
                &work,
                id,
                "list",
                "UnRAR 7.23",
                &unrar.path,
                &[&"lt", &archive],
            )?;
            record(row, &mut steps);
            let row = tool_step(
                &work,
                id,
                "test",
                "UnRAR 7.23",
                &unrar.path,
                &[&"t", &archive],
            )?;
            record(row, &mut steps);
            if large {
                // RAR documents both switches; UnRAR's help lists neither.
                for switch in [format!("-md{}m", DICTIONARY / MIB), "-mdx5g".into()] {
                    let row = tool_step(
                        &work,
                        id,
                        &format!("test {switch}"),
                        "UnRAR 7.23",
                        &unrar.path,
                        &[&"t", &switch, &archive],
                    )?;
                    record(row, &mut steps);
                }
                let mut destination = dest.clone().into_os_string();
                destination.push(std::path::MAIN_SEPARATOR_STR);
                let switch = format!("-md{}m", DICTIONARY / MIB);
                let mut row = tool_step(
                    &work,
                    id,
                    &format!("extract {switch}"),
                    "UnRAR 7.23",
                    &unrar.path,
                    &[&"x", &"-o+", &"-idq", &switch, &archive, &destination],
                )?;
                if row.ok {
                    let (same, detail) = check_tree(&dest, &expected)?;
                    row.ok = same;
                    row.detail = Some(detail);
                }
                fresh_dir(&dest)?;
                record(row, &mut steps);
            }
        }
        if let Some(rar) = &tools.rar
            && large
        {
            // RAR itself, where UnRAR does not take the switch.
            let switch = format!("-md{}m", DICTIONARY / MIB);
            let row = tool_step(
                &work,
                id,
                &format!("test {switch}"),
                "RAR 7.23",
                &rar.path,
                &[&"t", &switch, &archive],
            )?;
            record(row, &mut steps);
        }
        if let Some(cli) = &cli {
            for command in ["info", "test"] {
                let row = tool_step(
                    &work,
                    id,
                    command,
                    "arcforge-cli",
                    &cli.path,
                    &[&command, &archive],
                )?;
                record(row, &mut steps);
            }
            if large {
                let output = dest.join("cli");
                let mut row = tool_step(
                    &work,
                    id,
                    "extract",
                    "arcforge-cli",
                    &cli.path,
                    &[&"extract", &archive, &"--output", &output],
                )?;
                let mut found = Vec::new();
                if output.is_dir() {
                    let (entries, _) = snapshot(&output)?;
                    found.extend(entries.keys().cloned());
                }
                row.detail = Some(format!(
                    "{}; left in the output: {found:?}",
                    row.detail.unwrap_or_default()
                ));
                record(row, &mut steps);
                fresh_dir(&dest)?;
            }
        }
    }

    // rars writing the same archive with the same dictionary, at
    // ArcForge's default level, and the small file alone.
    let dictionary = DICTIONARY.to_string();
    for (id, files) in [
        ("rars-4224m", vec![input.join(BIG), input.join(NOTES)]),
        ("rars-4224m-small", vec![input.join(NOTES)]),
    ] {
        let archive = work.join(format!("{id}.rar"));
        let _ = fs::remove_file(&archive);
        let mut args = os(&[&"dict-create", &archive, &dictionary, &"3"]);
        args.extend(files.iter().map(|path| path.clone().into_os_string()));
        let measure = bench::measure(&args)?;
        let written = measure.error.is_none() && archive.is_file();
        let mut row = step(id, "create, level 3 RAR-like", "rars", &measure, written);
        if written {
            row.detail = Some(format!("{} bytes", fs::metadata(&archive)?.len()));
        }
        record(row, &mut steps);
        if !written {
            continue;
        }
        archives.push(ArchiveReport {
            id: id.to_string(),
            made_by: "rars 0.13.2 with ArcForge's changes".into(),
            command: vec![format!(
                "Builder::new(Rar70).dictionary_size({DICTIONARY}).compression_level(3)"
            )],
            bytes: fs::metadata(&archive)?.len(),
            rars_members: members(&archive).unwrap_or_default(),
            unrar_compression: tools
                .unrar
                .as_ref()
                .map(|unrar| unrar_compression(unrar, &archive))
                .transpose()?
                .unwrap_or_default(),
        });
        let mut expected_here = expected.clone();
        if files.len() == 1 {
            expected_here.remove(BIG);
        }
        if let Some(unrar) = &tools.unrar {
            let row = tool_step(
                &work,
                id,
                "test",
                "UnRAR 7.23",
                &unrar.path,
                &[&"t", &archive],
            )?;
            record(row, &mut steps);
            let mut destination = dest.clone().into_os_string();
            destination.push(std::path::MAIN_SEPARATOR_STR);
            let switch = format!("-md{}m", DICTIONARY / MIB);
            let mut row = tool_step(
                &work,
                id,
                &format!("extract {switch}"),
                "UnRAR 7.23",
                &unrar.path,
                &[&"x", &"-o+", &"-idq", &switch, &archive, &destination],
            )?;
            if row.ok {
                let (same, detail) = check_tree(&dest, &expected_here)?;
                row.ok = same;
                row.detail = Some(detail);
            }
            fresh_dir(&dest)?;
            record(row, &mut steps);
        }
        if let Some(rar) = &tools.rar {
            let switch = format!("-md{}m", DICTIONARY / MIB);
            let row = tool_step(
                &work,
                id,
                &format!("test {switch}"),
                "RAR 7.23",
                &rar.path,
                &[&"t", &switch, &archive],
            )?;
            record(row, &mut steps);
        }
    }

    let report = serde_json::json!({
        "input": {
            "files": expected,
            "layout": format!(
                "{BIG}: {} MiB of noise (xorshift seed {NOISE_SEED}), {} MiB of zeros, the same {} MiB again; {NOTES}: {} KiB of generated words",
                BLOCK / MIB, GAP / MIB, BLOCK / MIB, NOTES_BYTES / 1024
            ),
            "distance_of_the_repeat": BLOCK + GAP,
        },
        "dictionary": DICTIONARY,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "threads_available": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        "tools": [&tools.rar, &tools.unrar, &cli],
        "archives": archives,
        "steps": steps,
    });
    corpus::write_json(&out.join("dict.json"), &report)?;
    println!("report: {}", out.join("dict.json").display());
    Ok(())
}

/// `Compression:` of each member in UnRAR's technical listing.
fn unrar_compression(unrar: &Tool, archive: &Path) -> Result<BTreeMap<String, String>> {
    let run = unrar.run(&[OsStr::new("lta"), archive.as_os_str()], None)?;
    let mut found = BTreeMap::new();
    let mut name = String::new();
    for line in run.stdout.lines().map(str::trim) {
        if let Some(value) = line.strip_prefix("Name: ") {
            name = value.to_string();
        } else if let Some(value) = line.strip_prefix("Compression: ") {
            found.insert(name.clone(), value.to_string());
        }
    }
    if found.is_empty() {
        found.insert("(none)".into(), run.tail());
    }
    Ok(found)
}

/// The child side of the `dict-` operations; an error is recorded, not
/// raised.
pub fn op(name: &str, args: &[String]) -> std::result::Result<(), String> {
    let describe = |error: rars::Error| crate::read::describe(&error);
    match name {
        "dict-open" => {
            let archive = ArchiveReader::read_path(&args[0]).map_err(describe)?;
            let count = archive.members().count();
            if count == 0 {
                return Err("no members".into());
            }
        }
        "dict-test" => {
            let archive = ArchiveReader::read_path(&args[0]).map_err(describe)?;
            let mut options = ArchiveReadOptions::new();
            if args[1] != "none" {
                let limit = args[1].parse().map_err(|_| "bad limit".to_string())?;
                options = options.with_rar50_dictionary_size_limit(limit);
            }
            archive.test_with_options(options).map_err(describe)?;
        }
        "dict-extract" => {
            let dest = PathBuf::from(&args[1]);
            let archive = ArchiveReader::read_path(&args[0]).map_err(describe)?;
            archive
                .extract_to_with_options(ArchiveReadOptions::new(), |meta| {
                    let path = dest.join(rars::entry_relative_path(&meta.name)?);
                    if meta.is_directory {
                        fs::create_dir_all(&path)?;
                        return Ok(Box::new(io::sink()));
                    }
                    if let Some(parent) = path.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    Ok(Box::new(io::BufWriter::new(fs::File::create(&path)?)) as Box<dyn Write>)
                })
                .map_err(describe)?;
        }
        "dict-create" => {
            let archive = PathBuf::from(&args[0]);
            let dictionary: u64 = args[1].parse().map_err(|_| "bad dictionary".to_string())?;
            let level: u8 = args[2].parse().map_err(|_| "bad level".to_string())?;
            let mut builder = Builder::new(ArchiveVersion::Rar70)
                .compression_level(Some(level))
                .compression_tuning(rars::CompressionTuning::RarLike)
                .dictionary_size(Some(dictionary));
            for path in &args[3..] {
                let path = Path::new(path);
                let name: OsString = path.file_name().ok_or("no file name")?.to_owned();
                builder
                    .add_path(path, name.to_string_lossy().as_bytes())
                    .map_err(describe)?;
            }
            builder.write_to_path(&archive, None).map_err(describe)?;
        }
        _ => return Err(format!("unknown operation {name}")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_declared_dictionary_follows_the_format_description() {
        // RAR 5: 128 KiB doubled 15 times is 4 GiB.
        assert_eq!(declared_dictionary(15 << 10), (0, 0, FOUR_GIB));
        // RAR 7: 4 GiB and one 32nd, method 3.
        let info = 1 | (3 << 7) | (15 << 10) | (1 << 15);
        assert_eq!(declared_dictionary(info), (1, 3, DICTIONARY));
        // The fraction counts only for the RAR 7 algorithm.
        assert_eq!(declared_dictionary((15 << 10) | (1 << 15)).2, FOUR_GIB);
    }
}
