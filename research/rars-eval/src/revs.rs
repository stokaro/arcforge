//! RAR recovery volumes (`.rev`, #405).
//!
//! Official RAR makes a volume set with recovery volumes. Each scenario
//! damages or deletes volumes in its own copy; then rars reads the set,
//! rebuilds it from the recovery volumes (`rar50::repair_rev5_volumes_to`,
//! `rar15_40::repair_rev3_volumes_to`), and UnRAR tests what rars rebuilt.
//! UnRAR's and RAR's own reconstruction run on separate copies. rars writes
//! no recovery volumes: it writes the volume set, official RAR adds recovery
//! volumes to it, and rars rebuilds a deleted volume of that set.
//!
//! `rev [--out DIR]` needs official RAR (`RAR`) for the sets and UnRAR
//! (`UNRAR`) for the checks. `RAR4` names a RAR 6.x program, the last that
//! creates RAR 4 archives, for the RAR 3 recovery volume case.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use rars::{ArchiveReadOptions, ArchiveReader, ArchiveVersion, Builder, WriterResources};
use serde::Serialize;

use crate::source::{Noise, words};
use crate::util::{Entry, Result, Tool, fresh_dir, sha256_bytes, sha256_file, snapshot};
use crate::{Outcome, Tools, Verdict, compare, corpus, read};

const MIB: usize = 1 << 20;
const VOLUME: &str = "512k";
const VOLUME_BYTES: usize = 512 * 1024;
const RECOVERY_VOLUMES: usize = 3;

/// What one check found.
#[derive(Serialize)]
pub struct Check {
    pub set: String,
    pub scenario: String,
    pub tool: String,
    pub action: String,
    pub ok: bool,
    pub ms: u128,
    pub detail: String,
}

/// A volume set on disk: the data volumes in order and the recovery volumes.
#[derive(Clone)]
struct Set {
    volumes: Vec<PathBuf>,
    recovery: Vec<PathBuf>,
}

/// `name.partN.EXT`: N, counting from 1.
fn part_number(path: &Path) -> Option<usize> {
    let stem = path.file_stem()?.to_str()?;
    let (_, number) = stem.rsplit_once(".part")?;
    number.parse().ok()
}

fn list_set(dir: &Path) -> Result<Set> {
    let mut volumes = Vec::new();
    let mut recovery = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        match path.extension().and_then(OsStr::to_str) {
            Some("rar") => volumes.push(path),
            Some("rev") => recovery.push(path),
            _ => {}
        }
    }
    volumes.sort_by_key(|path| part_number(path));
    recovery.sort_by_key(|path| part_number(path));
    Ok(Set { volumes, recovery })
}

fn input(dir: &Path) -> Result<BTreeMap<String, Entry>> {
    fresh_dir(dir)?;
    fs::create_dir_all(dir.join("data"))?;
    let mut noise = vec![0; 3 * MIB];
    Noise::new(4051).fill(&mut noise);
    let text = words(4052, 3 * MIB);
    fs::write(dir.join("data/noise.bin"), &noise)?;
    fs::write(dir.join("data/words.txt"), &text)?;
    let mut expected = BTreeMap::new();
    expected.insert("data".to_string(), Entry::Dir);
    for (name, bytes) in [("data/noise.bin", &noise), ("data/words.txt", &text)] {
        expected.insert(
            name.to_string(),
            Entry::File {
                size: bytes.len() as u64,
                sha256: sha256_bytes(bytes),
            },
        );
    }
    Ok(expected)
}

/// Invert `len` bytes in the middle of a file.
fn damage(path: &Path, len: usize) -> Result<String> {
    let mut bytes = fs::read(path)?;
    let start = bytes.len() / 2;
    let end = (start + len).min(bytes.len());
    for byte in &mut bytes[start..end] {
        *byte = !*byte;
    }
    fs::write(path, &bytes)?;
    Ok(format!(
        "{} bytes inverted at offset {start} of {}",
        end - start,
        file_name(path)
    ))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

fn copy_set(set: &Set, dir: &Path) -> Result<Set> {
    fresh_dir(dir)?;
    let copy = |path: &PathBuf| -> Result<PathBuf> {
        let target = dir.join(path.file_name().ok_or("no file name")?);
        fs::copy(path, &target)?;
        Ok(target)
    };
    Ok(Set {
        volumes: set.volumes.iter().map(copy).collect::<Result<_>>()?,
        recovery: set.recovery.iter().map(copy).collect::<Result<_>>()?,
    })
}

fn hashes(dir: &Path) -> Result<BTreeMap<String, String>> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_file() {
            found.insert(file_name(&path), sha256_file(&path)?);
        }
    }
    Ok(found)
}

/// The volumes of a set as official RAR or rars wrote them.
struct Originals {
    dir: PathBuf,
    hashes: BTreeMap<String, String>,
}

/// How a directory of volumes compares with the original ones, and whether
/// every volume is back as it was.
fn compare_volumes(dir: &Path, originals: &Originals) -> Result<(bool, String)> {
    let original = &originals.hashes;
    let now = hashes(dir)?;
    let same = original
        .iter()
        .filter(|(name, hash)| name.ends_with(".rar") && now.get(*name) == Some(hash))
        .count();
    let total = original
        .keys()
        .filter(|name| name.ends_with(".rar"))
        .count();
    let extra: Vec<&String> = now
        .keys()
        .filter(|name| !original.contains_key(*name))
        .collect();
    // Where a volume that came back differs, against the original set.
    let mut differences = Vec::new();
    for (name, hash) in original.iter().filter(|(name, _)| name.ends_with(".rar")) {
        if now.get(name).is_none_or(|found| found == hash) {
            continue;
        }
        let (Ok(was), Ok(found)) = (fs::read(originals.dir.join(name)), fs::read(dir.join(name)))
        else {
            continue;
        };
        let offsets: Vec<usize> = (0..was.len().max(found.len()))
            .filter(|&at| was.get(at) != found.get(at))
            .collect();
        if let (Some(first), Some(last)) = (offsets.first(), offsets.last()) {
            differences.push(format!(
                "{name} differs in {} bytes, offsets {first} to {last} of {}",
                offsets.len(),
                was.len()
            ));
        }
    }
    Ok((
        same == total,
        format!(
            "{same} of {total} volumes identical to the originals{}{}",
            if differences.is_empty() {
                String::new()
            } else {
                format!(" ({})", differences.join("; "))
            },
            if extra.is_empty() {
                String::new()
            } else {
                format!("; new files {extra:?}")
            }
        ),
    ))
}

/// Extract with UnRAR into `dest` and compare with the source.
fn unrar_extract(
    unrar: &Tool,
    first: &Path,
    dest: &Path,
    expected: &BTreeMap<String, Entry>,
) -> Result<(bool, String)> {
    let (outcome, _) = crate::write::extract(unrar, first, None, dest)?;
    let source = Outcome {
        ok: true,
        error: None,
        entries: expected.clone(),
    };
    let (verdict, notes) = compare(&outcome, &source);
    Ok(match (outcome.ok, verdict) {
        (true, Verdict::Agree) => (true, "extracted tree matches the source".into()),
        _ => (
            false,
            format!(
                "{}{}",
                outcome.error.unwrap_or_default(),
                if notes.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", notes.join("; "))
                }
            ),
        ),
    })
}

fn rars_read_set(set: &Set, expected: &BTreeMap<String, Entry>) -> (bool, String) {
    let outcome = read::rars_read(&set.volumes, None);
    let source = Outcome {
        ok: true,
        error: None,
        entries: expected.clone(),
    };
    let (verdict, notes) = compare(&outcome, &source);
    match (outcome.ok, verdict) {
        (true, Verdict::Agree) => (true, "tree matches the source".into()),
        (false, _) => (false, outcome.error.unwrap_or_default()),
        _ => (false, notes.join("; ")),
    }
}

/// Test a set with `rars::test_volumes_with_options`, which checks the
/// volume numbers first. Reading goes through `extract_volumes_with_links`
/// ([`read::rars_read`]).
fn rars_test_set(set: &Set) -> (bool, String) {
    let archives = match set
        .volumes
        .iter()
        .map(ArchiveReader::read_path)
        .collect::<std::result::Result<Vec<_>, _>>()
    {
        Ok(archives) => archives,
        Err(error) => return (false, read::describe(&error)),
    };
    match rars::test_volumes_with_options(&archives, ArchiveReadOptions::new()) {
        Ok(()) => (true, "every member passes".into()),
        Err(error) => (false, read::describe(&error)),
    }
}

/// Rebuild a RAR 5 set from its recovery volumes into `out` with rars.
/// Every volume the set should have is written, rebuilt or not.
fn rars_rebuild_rev5(set: &Set, names: &[String], out: &Path) -> Result<(bool, String)> {
    fresh_dir(out)?;
    let mut notes = Vec::new();
    let mut recovery = Vec::new();
    for path in &set.recovery {
        match rars::rar50::Rev5Volume::parse(&fs::read(path)?) {
            Ok(volume) => recovery.push(volume),
            Err(error) => notes.push(format!(
                "{} refused: {}",
                file_name(path),
                read::describe(&error)
            )),
        }
    }
    let present: BTreeMap<usize, Vec<u8>> = set
        .volumes
        .iter()
        .filter_map(|path| Some((part_number(path)? - 1, fs::read(path).ok()?)))
        .collect();
    let data: Vec<Option<&[u8]>> = (0..names.len())
        .map(|index| present.get(&index).map(Vec::as_slice))
        .collect();
    let result = rars::rar50::repair_rev5_volumes_to(&data, &recovery, |index, bytes| {
        fs::write(out.join(&names[index]), bytes)?;
        Ok(())
    });
    match result {
        Ok(()) => Ok((true, notes.join("; "))),
        Err(error) => {
            notes.push(read::describe(&error));
            Ok((false, notes.join("; ")))
        }
    }
}

/// The bytes at the end of a RAR 3 recovery volume that are not recovery
/// data: the set's counts, the volume's number and a CRC32. RAR 4 volumes
/// made with recovery volumes end in as many reserved zero bytes.
const REV3_TRAILER: usize = 7;

/// Rebuild a RAR 4 set with rars. The RAR 3 recovery API takes each
/// recovery volume's number and the number of recovery volumes from the
/// caller, and trusts every data volume it is given; `missing` lists the
/// part numbers to give it as missing although they are there. With
/// `zero_trailers`, each recovery volume's trailer is zeroed first, as
/// rars's own test of the API does.
fn rars_rebuild_rev3(
    set: &Set,
    names: &[String],
    out: &Path,
    missing: &[usize],
    zero_trailers: bool,
) -> Result<(bool, String)> {
    fresh_dir(out)?;
    let present: BTreeMap<usize, Vec<u8>> = set
        .volumes
        .iter()
        .filter(|path| part_number(path).is_some_and(|part| !missing.contains(&part)))
        .filter_map(|path| Some((part_number(path)? - 1, fs::read(path).ok()?)))
        .collect();
    let recovery: Vec<(usize, Vec<u8>)> = set
        .recovery
        .iter()
        .filter_map(|path| {
            let mut bytes = fs::read(path).ok()?;
            if zero_trailers {
                let len = bytes.len();
                bytes[len.saturating_sub(REV3_TRAILER)..].fill(0);
            }
            Some((part_number(path)? - 1, bytes))
        })
        .collect();
    let rows: Vec<(usize, &[u8])> = recovery
        .iter()
        .map(|(index, bytes)| (*index, bytes.as_slice()))
        .collect();
    let data: Vec<Option<&[u8]>> = (0..names.len())
        .map(|index| present.get(&index).map(Vec::as_slice))
        .collect();
    let result =
        rars::rar15_40::repair_rev3_volumes_to(&data, RECOVERY_VOLUMES, &rows, |index, bytes| {
            fs::write(out.join(&names[index]), bytes)?;
            Ok(())
        });
    Ok(match result {
        Ok(()) => (true, String::new()),
        Err(error) => (false, read::describe(&error)),
    })
}

struct Recorder {
    checks: Vec<Check>,
}

impl Recorder {
    fn push(
        &mut self,
        set: &str,
        scenario: &str,
        tool: &str,
        action: &str,
        started: Instant,
        (ok, detail): (bool, String),
    ) {
        let check = Check {
            set: set.into(),
            scenario: scenario.into(),
            tool: tool.into(),
            action: action.into(),
            ok,
            ms: started.elapsed().as_millis(),
            detail,
        };
        println!(
            "{:<10} {:<22} {:<6} {:<30} {:<5} {}",
            check.set,
            check.scenario,
            check.tool,
            check.action,
            if check.ok { "ok" } else { "no" },
            check.detail
        );
        self.checks.push(check);
    }
}

/// A damage scenario: volumes to damage, volumes to delete, recovery
/// volumes to damage, all by part number.
struct Scenario {
    id: &'static str,
    damaged: &'static [usize],
    deleted: &'static [usize],
    damaged_recovery: &'static [usize],
}

const SCENARIOS: &[Scenario] = &[
    Scenario {
        id: "one-deleted",
        damaged: &[],
        deleted: &[6],
        damaged_recovery: &[],
    },
    Scenario {
        id: "one-damaged-one-deleted",
        damaged: &[3],
        deleted: &[6],
        damaged_recovery: &[],
    },
    Scenario {
        id: "and-a-damaged-rev",
        damaged: &[3],
        deleted: &[6],
        damaged_recovery: &[1],
    },
    Scenario {
        id: "four-deleted",
        damaged: &[],
        deleted: &[2, 4, 6, 8],
        damaged_recovery: &[],
    },
];

#[allow(clippy::too_many_arguments)]
fn scenarios(
    tools: &Tools,
    label: &str,
    rar: Option<&Tool>,
    set: &Set,
    expected: &BTreeMap<String, Entry>,
    work: &Path,
    rev5: bool,
    log: &mut Recorder,
) -> Result<()> {
    let names: Vec<String> = set.volumes.iter().map(|path| file_name(path)).collect();
    let dir = set.volumes[0].parent().ok_or("no parent")?.to_path_buf();
    let originals = Originals {
        hashes: hashes(&dir)?,
        dir,
    };
    for scenario in SCENARIOS {
        if scenario
            .deleted
            .iter()
            .chain(scenario.damaged)
            .any(|part| *part > names.len())
        {
            continue;
        }
        let base = work.join(format!("{label}-{}", scenario.id));
        let apply = |dir: &Path| -> Result<(Set, String)> {
            let copy = copy_set(set, dir)?;
            let mut what = Vec::new();
            for part in scenario.damaged {
                what.push(damage(&copy.volumes[part - 1], 4096)?);
            }
            for part in scenario.damaged_recovery {
                what.push(damage(&copy.recovery[part - 1], 64)?);
            }
            for part in scenario.deleted {
                fs::remove_file(&copy.volumes[part - 1])?;
                what.push(format!("{} deleted", names[part - 1]));
            }
            Ok((list_set(dir)?, what.join("; ")))
        };
        let (damaged, what) = apply(&base.join("input"))?;
        log.push(
            label,
            scenario.id,
            "-",
            "damage",
            Instant::now(),
            (true, what),
        );
        let before = hashes(&base.join("input"))?;

        let started = Instant::now();
        let result = rars_read_set(&damaged, expected);
        log.push(
            label,
            scenario.id,
            "rars",
            "read the damaged set",
            started,
            result,
        );
        let started = Instant::now();
        let result = rars_test_set(&damaged);
        log.push(
            label,
            scenario.id,
            "rars",
            "test the damaged set",
            started,
            result,
        );

        // RAR 5 recovery volumes record each volume's size and CRC32, so rars
        // finds a damaged volume itself. The RAR 3 API has to be told, and
        // takes the recovery data without the trailer.
        let mut variants: Vec<(&str, &[usize], bool)> = Vec::new();
        if rev5 {
            variants.push(("rebuild", &[], false));
        } else {
            variants.push(("rebuild from whole .rev files", &[], false));
            variants.push(("rebuild, .rev trailers zeroed", &[], true));
            if !scenario.damaged.is_empty() {
                variants.push((
                    "rebuild, zeroed, damaged given as missing",
                    scenario.damaged,
                    true,
                ));
            }
        }
        for (variant, missing, zero_trailers) in variants {
            let rebuilt = base.join(format!("rars-{}", variant.replace([' ', ',', '.'], "-")));
            let started = Instant::now();
            let (called, detail) = if rev5 {
                rars_rebuild_rev5(&damaged, &names, &rebuilt)?
            } else {
                rars_rebuild_rev3(&damaged, &names, &rebuilt, missing, zero_trailers)?
            };
            let unchanged = hashes(&base.join("input"))? == before;
            let (same, mut detail) = if called {
                let (same, volumes) = compare_volumes(&rebuilt, &originals)?;
                (
                    same,
                    if detail.is_empty() {
                        volumes
                    } else {
                        format!("{volumes}; {detail}")
                    },
                )
            } else {
                (false, detail)
            };
            detail.push_str(if unchanged {
                "; input unchanged"
            } else {
                "; INPUT CHANGED"
            });
            log.push(
                label,
                scenario.id,
                "rars",
                variant,
                started,
                (same && unchanged, detail),
            );
            if called {
                let rebuilt_set = list_set(&rebuilt)?;
                let started = Instant::now();
                let result = rars_read_set(&rebuilt_set, expected);
                log.push(
                    label,
                    scenario.id,
                    "rars",
                    "read what it rebuilt",
                    started,
                    result,
                );
                if let Some(unrar) = &tools.unrar {
                    let started = Instant::now();
                    let result = unrar_extract(
                        unrar,
                        &rebuilt_set.volumes[0],
                        &base.join("dest"),
                        expected,
                    )?;
                    log.push(
                        label,
                        scenario.id,
                        "UnRAR",
                        "extract what rars rebuilt",
                        started,
                        result,
                    );
                }
            }
        }

        // UnRAR rebuilds a set it extracts or tests in place, when it
        // misses a volume and finds enough recovery volumes; a second run
        // shows what the first left behind.
        if let Some(unrar) = &tools.unrar {
            for (action, command) in [("test", "t"), ("extract", "x")] {
                let (copy, _) = apply(&base.join(format!("unrar-{action}")))?;
                let dir = copy.volumes[0].parent().ok_or("no parent")?.to_path_buf();
                for attempt in ["", " again"] {
                    let dest = fresh_dir(&base.join(format!("unrar-{action}-dest")))?;
                    let started = Instant::now();
                    let mut destination = dest.clone().into_os_string();
                    destination.push(std::path::MAIN_SEPARATOR_STR);
                    let mut argv: Vec<&OsStr> = vec![
                        OsStr::new(command),
                        OsStr::new("-y"),
                        OsStr::new("-p-"),
                        copy.volumes[0].as_os_str(),
                    ];
                    if action == "extract" {
                        argv.push(&destination);
                    }
                    let run = unrar.run(&argv, Some(&dir))?;
                    let (_, volumes) = compare_volumes(&dir, &originals)?;
                    let mut detail = format!("exit {:?}: {}; {volumes}", run.status, run.tail());
                    let mut ok = run.ok();
                    if action == "extract" {
                        let (entries, _) = snapshot(&dest)?;
                        let source = Outcome {
                            ok: true,
                            error: None,
                            entries: expected.clone(),
                        };
                        let found = Outcome {
                            ok: true,
                            error: None,
                            entries,
                        };
                        let (verdict, _) = compare(&found, &source);
                        ok &= verdict == Verdict::Agree;
                        detail.push_str(&format!("; extracted tree {verdict:?}"));
                    }
                    log.push(
                        label,
                        scenario.id,
                        "UnRAR",
                        &format!("{action}{attempt}"),
                        started,
                        (ok, detail),
                    );
                }
            }
        }
        if let Some(rar) = rar {
            let (copy, _) = apply(&base.join("rar-rc"))?;
            let dir = copy.volumes[0].parent().ok_or("no parent")?.to_path_buf();
            let started = Instant::now();
            let run = rar.run(
                &[
                    OsStr::new("rc"),
                    OsStr::new("-y"),
                    copy.volumes[0].as_os_str(),
                ],
                Some(&dir),
            )?;
            // RAR exits 0 also when it reports "Reconstruction impossible",
            // so success is judged by the volumes.
            let (same, volumes) = compare_volumes(&dir, &originals)?;
            let detail = format!("exit {:?}: {}; {volumes}", run.status, run.tail());
            log.push(label, scenario.id, "RAR", "rc", started, (same, detail));
            if same && let Some(unrar) = &tools.unrar {
                let started = Instant::now();
                let rebuilt = list_set(&dir)?;
                let result =
                    unrar_extract(unrar, &rebuilt.volumes[0], &base.join("dest"), expected)?;
                log.push(
                    label,
                    scenario.id,
                    "UnRAR",
                    "extract RAR's rebuilt set",
                    started,
                    result,
                );
            }
        }
    }
    Ok(())
}

/// Make a set with official RAR in `dir` from `input/data`.
fn make_set(rar: &Tool, input: &Path, dir: &Path, format: &[&str]) -> Result<(Set, Vec<String>)> {
    fresh_dir(dir)?;
    let first = dir.join("set.rar");
    let mut args: Vec<&OsStr> = vec![OsStr::new("a")];
    args.extend(format.iter().map(OsStr::new));
    let volume = format!("-v{VOLUME}");
    let recovery = format!("-rv{RECOVERY_VOLUMES}");
    let switches = ["-m3", volume.as_str(), recovery.as_str(), "-idq", "-y"];
    args.extend(switches.iter().map(OsStr::new));
    args.push(first.as_os_str());
    args.push(OsStr::new("data"));
    let run = rar.run(&args, Some(input))?;
    if !run.ok() {
        return Err(format!("rar exited {:?}: {}", run.status, run.tail()).into());
    }
    let mut command = vec!["rar".to_string(), "a".to_string()];
    command.extend(format.iter().map(|arg| arg.to_string()));
    command.extend(["-m3", &volume, &recovery, "-idq", "-y", "set.rar", "data"].map(String::from));
    Ok((list_set(dir)?, command))
}

pub fn run(tools: &Tools, args: &[String]) -> Result<()> {
    let out = crate::flag(args, "--out")
        .map(PathBuf::from)
        .unwrap_or_else(|| corpus::root().join("target/report"));
    let out = std::path::absolute(out)?;
    let work = fresh_dir(&out.join("rev"))?;
    let expected = input(&work.join("input"))?;
    let mut log = Recorder { checks: Vec::new() };
    let mut sets = Vec::new();
    let rar4 = Tool::find("rar", "RAR4", &[]);

    if let Some(rar) = &tools.rar {
        let (set, command) = make_set(rar, &work.join("input"), &work.join("rar5"), &[])?;
        sets.push(serde_json::json!({
            "set": "rar5",
            "made_by": rar.version,
            "command": command,
            "volumes": set.volumes.iter().map(|path| file_name(path)).collect::<Vec<_>>(),
            "recovery_volumes": set.recovery.iter().map(|path| file_name(path)).collect::<Vec<_>>(),
            "bytes": hashes(&work.join("rar5"))?.keys().map(|name| (name.clone(), fs::metadata(work.join("rar5").join(name)).map(|meta| meta.len()).unwrap_or(0))).collect::<BTreeMap<_, _>>(),
        }));
        let started = Instant::now();
        let result = rars_read_set(&set, &expected);
        log.push("rar5", "intact", "rars", "read the set", started, result);
        for path in &set.recovery {
            let started = Instant::now();
            let result = match rars::rar50::Rev5Volume::parse(&fs::read(path)?) {
                Ok(volume) => (
                    true,
                    format!(
                        "{}: {} data and {} recovery volumes, number {}",
                        file_name(path),
                        volume.data_count,
                        volume.recovery_count,
                        volume.recovery_number
                    ),
                ),
                Err(error) => (false, read::describe(&error)),
            };
            log.push(
                "rar5",
                "intact",
                "rars",
                "parse the recovery volume",
                started,
                result,
            );
        }
        if let Some(unrar) = &tools.unrar {
            let started = Instant::now();
            let result = unrar_extract(unrar, &set.volumes[0], &work.join("dest"), &expected)?;
            log.push("rar5", "intact", "UnRAR", "extract", started, result);
        }
        scenarios(
            tools,
            "rar5",
            Some(rar),
            &set,
            &expected,
            &work,
            true,
            &mut log,
        )?;
    }

    // rars writes the volume set; official RAR adds recovery volumes to it.
    let rars_dir = fresh_dir(&work.join("rars-set"))?;
    let started = Instant::now();
    let mut builder = Builder::new(ArchiveVersion::Rar50)
        .compression_level(Some(3))
        .compression_tuning(rars::CompressionTuning::RarLike)
        .volume_size(Some(VOLUME_BYTES));
    builder.add_path(&work.join("input/data"), b"data")?;
    let written = builder.write_volumes_to_path(
        &rars_dir.join("set.part1.rar"),
        true,
        &WriterResources::default(),
        None,
    );
    log.push(
        "rars-set",
        "intact",
        "rars",
        "write the volume set",
        started,
        match &written {
            Ok(paths) => (true, format!("{} volumes", paths.len())),
            Err(error) => (false, read::describe(error)),
        },
    );
    log.push(
        "rars-set",
        "intact",
        "rars",
        "write recovery volumes",
        Instant::now(),
        (
            false,
            "not offered: rars parses and rebuilds from .rev files but has no API that writes them"
                .into(),
        ),
    );
    if written.is_ok() {
        let set = list_set(&rars_dir)?;
        if let Some(unrar) = &tools.unrar {
            let started = Instant::now();
            let result = unrar_extract(unrar, &set.volumes[0], &work.join("dest"), &expected)?;
            log.push("rars-set", "intact", "UnRAR", "extract", started, result);
        }
        if let Some(rar) = &tools.rar {
            let started = Instant::now();
            let recovery = format!("rv{RECOVERY_VOLUMES}");
            let run = rar.run(
                &[
                    OsStr::new(&recovery),
                    OsStr::new("-y"),
                    set.volumes[0].as_os_str(),
                ],
                Some(&rars_dir),
            )?;
            log.push(
                "rars-set",
                "intact",
                "RAR",
                "add recovery volumes (rv3)",
                started,
                (run.ok(), format!("exit {:?}: {}", run.status, run.tail())),
            );
            let set = list_set(&rars_dir)?;
            if run.ok() && !set.recovery.is_empty() {
                sets.push(serde_json::json!({
                    "set": "rars-set",
                    "made_by": "rars 0.13.2 with ArcForge's changes; .rev files by official RAR (rar rv3)",
                    "volumes": set.volumes.iter().map(|path| file_name(path)).collect::<Vec<_>>(),
                    "recovery_volumes": set.recovery.iter().map(|path| file_name(path)).collect::<Vec<_>>(),
                }));
                scenarios(
                    tools, "rars-set", None, &set, &expected, &work, true, &mut log,
                )?;
            }
        }
    }

    if let Some(rar4) = &rar4 {
        match make_set(rar4, &work.join("input"), &work.join("rar4"), &["-ma4"]) {
            Ok((set, command)) => {
                sets.push(serde_json::json!({
                    "set": "rar4",
                    "made_by": rar4.version,
                    "command": command,
                    "volumes": set.volumes.iter().map(|path| file_name(path)).collect::<Vec<_>>(),
                    "recovery_volumes": set.recovery.iter().map(|path| file_name(path)).collect::<Vec<_>>(),
                }));
                let started = Instant::now();
                let result = rars_read_set(&set, &expected);
                log.push("rar4", "intact", "rars", "read the set", started, result);
                scenarios(
                    tools,
                    "rar4",
                    Some(rar4),
                    &set,
                    &expected,
                    &work,
                    false,
                    &mut log,
                )?;
            }
            Err(error) => log.push(
                "rar4",
                "intact",
                "RAR",
                "make the set",
                Instant::now(),
                (false, error.to_string()),
            ),
        }
    }

    let report = serde_json::json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "tools": [&tools.rar, &tools.unrar, &rar4],
        "input": "data/noise.bin: 3 MiB of noise (xorshift seed 4051); data/words.txt: 3 MiB of generated words (seed 4052)",
        "volume_size": VOLUME,
        "recovery_volumes": RECOVERY_VOLUMES,
        "sets": sets,
        "checks": log.checks,
    });
    corpus::write_json(&out.join("rev.json"), &report)?;
    println!("report: {}", out.join("rev.json").display());
    Ok(())
}
