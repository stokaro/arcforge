//! Benchmarks against official RAR and UnRAR on one fixed data set.
//!
//! Each measured operation runs in its own child process (`bench-op`), which
//! reports its wall time and peak resident size, so one operation's memory
//! never hides in another's.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use rars::{ArchiveReadOptions, ArchiveReader, ArchiveVersion, Builder};
use serde::{Deserialize, Serialize};

use crate::source::{Noise, words, x86_like};
use crate::util::{Result, fresh_dir};
use crate::{Tools, corpus};

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Measure {
    pub ms: f64,
    /// Peak resident size in bytes; absent where the system does not say.
    pub peak_rss: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_read: Option<u64>,
    /// User plus system time; stabler than wall time on a busy machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_ms: Option<f64>,
    /// The exit code of a tool run by `exec-log`, which records a failure
    /// instead of failing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    /// The error of a `dict-` operation, which records a failure instead of
    /// failing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Serialize)]
pub struct Row {
    pub operation: String,
    pub tool: String,
    pub median_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub median_cpu_ms: Option<f64>,
    pub peak_rss_mib: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes_read: Option<u64>,
}

const RUNS: usize = 3;
const SELECTED: &str = "many/f0999.txt";

fn dataset(root: &Path) -> Result<u64> {
    fs::create_dir_all(root.join("text"))?;
    fs::create_dir_all(root.join("bin"))?;
    fs::create_dir_all(root.join("many"))?;
    fs::write(root.join("text/words.txt"), words(3, 32 << 20))?;
    let mut random = vec![0; 16 << 20];
    Noise::new(5).fill(&mut random);
    fs::write(root.join("bin/random.bin"), random)?;
    fs::write(root.join("bin/x86.bin"), x86_like(16 << 20))?;
    for index in 0..1000u64 {
        fs::write(
            root.join(format!("many/f{index:04}.txt")),
            words(100 + index, 4096),
        )?;
    }
    Ok((64 << 20) + 1000 * 4096)
}

/// Run one operation in a child process and parse its report.
///
/// A rars operation is timed here, around its process, so it pays one process
/// start as an official tool does; the tool is timed by the child around its
/// own process (`exec`), which pays the same one start.
pub(crate) fn measure(args: &[OsString]) -> Result<Measure> {
    let exe = std::env::current_exe()?;
    let started = Instant::now();
    let output = Command::new(exe).arg("bench-op").args(args).output()?;
    let parent_ms = started.elapsed().as_secs_f64() * 1000.0;
    if !output.status.success() {
        return Err(format!(
            "bench-op {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().last().ok_or("bench-op printed nothing")?;
    let mut measure: Measure = serde_json::from_str(line)?;
    if args
        .first()
        .is_none_or(|op| op != "exec" && op != "exec-log")
    {
        measure.ms = parent_ms;
    }
    Ok(measure)
}

fn repeat(args: &[OsString], before: impl Fn() -> Result<()>) -> Result<Measure> {
    let mut times = Vec::new();
    let mut cpu = Vec::new();
    let mut peak = None;
    let mut bytes_read = None;
    for _ in 0..RUNS {
        before()?;
        let measure = measure(args)?;
        times.push(measure.ms);
        cpu.extend(measure.cpu_ms);
        peak = peak.max(measure.peak_rss);
        bytes_read = measure.bytes_read;
    }
    times.sort_by(f64::total_cmp);
    cpu.sort_by(f64::total_cmp);
    Ok(Measure {
        ms: times[RUNS / 2],
        peak_rss: peak,
        bytes_read,
        cpu_ms: cpu.get(cpu.len() / 2).copied(),
        ..Measure::default()
    })
}

pub(crate) fn os(items: &[&dyn AsRef<OsStr>]) -> Vec<OsString> {
    items
        .iter()
        .map(|item| item.as_ref().to_os_string())
        .collect()
}

pub fn run(tools: &Tools, out: &Path) -> Result<()> {
    let work = fresh_dir(&out.join("bench"))?;
    let tree = work.join("tree");
    let input_bytes = dataset(&tree)?;
    let archives = fresh_dir(&work.join("archives"))?;
    let dest = work.join("dest");
    let mut rows = Vec::new();
    let mut push = |operation: &str, tool: &str, measure: Measure, output: Option<&Path>| {
        let row = Row {
            operation: operation.into(),
            tool: tool.into(),
            median_ms: (measure.ms * 10.0).round() / 10.0,
            median_cpu_ms: measure.cpu_ms.map(|ms| (ms * 10.0).round() / 10.0),
            peak_rss_mib: measure
                .peak_rss
                .map(|bytes| (bytes as f64 / 1048576.0 * 10.0).round() / 10.0),
            output_bytes: output
                .and_then(|path| fs::metadata(path).ok())
                .map(|meta| meta.len()),
            bytes_read: measure.bytes_read,
        };
        println!(
            "{:<28} {:<22} {:>9.1} ms {:>9} cpu ms {:>8} MiB {:>12} B",
            row.operation,
            row.tool,
            row.median_ms,
            row.median_cpu_ms
                .map_or("-".into(), |ms| format!("{ms:.0}")),
            row.peak_rss_mib.map_or("-".into(), |mib| mib.to_string()),
            row.output_bytes
                .map_or("".into(), |bytes| bytes.to_string())
        );
        rows.push(row);
    };

    // Creation: every level tuned like rar, and rars's own ladder at the
    // levels where it differs.
    let no_setup = || Ok(());
    let levels = [
        ("m1", "1", false, true),
        ("m2", "2", false, false),
        ("m3", "3", false, true),
        ("m4", "4", false, true),
        ("m5", "5", false, true),
        ("m3-solid", "3", true, true),
    ];
    for (name, level, solid, own_ladder) in levels {
        let tunings: &[(&str, &str)] = if own_ladder && level != "1" {
            &[
                ("rar-like", "rars (rar-like)"),
                ("rars", "rars (own ladder)"),
            ]
        } else {
            &[("rar-like", "rars (rar-like)")]
        };
        for (tuning, label) in tunings {
            let archive = archives.join(format!("rars-{tuning}-{name}.rar"));
            let measure = repeat(
                &os(&[
                    &"rars-create",
                    &level,
                    &if solid { "1" } else { "0" },
                    &tree,
                    &archive,
                    tuning,
                ]),
                || {
                    let _ = fs::remove_file(&archive);
                    Ok(())
                },
            )?;
            push(&format!("create {name}"), label, measure, Some(&archive));
        }
        if let Some(rar) = &tools.rar {
            let archive = archives.join(format!("rar-{name}.rar"));
            let mut args = os(&[
                &"exec", &rar.path, &"a", &"-ma5", &"-r", &"-idq", &"-y", &"-ep1",
            ]);
            args.push(format!("-m{level}").into());
            if solid {
                args.push("-s".into());
            }
            args.push(archive.clone().into());
            let mut pattern = tree.clone().into_os_string();
            pattern.push(std::path::MAIN_SEPARATOR_STR);
            pattern.push("*");
            args.push(pattern);
            let measure = repeat(&args, || {
                let _ = fs::remove_file(&archive);
                Ok(())
            })?;
            push(
                &format!("create {name}"),
                &tool_label("RAR", rar),
                measure,
                Some(&archive),
            );
        }
    }

    // Reading the same archives: RAR's where available, else rars'.
    let maker = if tools.rar.is_some() {
        "rar"
    } else {
        "rars-rar-like"
    };
    for name in ["m3", "m3-solid"] {
        let archive = archives.join(format!("{maker}-{name}.rar"));
        let measure = repeat(&os(&[&"rars-list", &archive]), no_setup)?;
        push(&format!("list {name}"), "rars", measure, None);
        let measure = repeat(&os(&[&"rars-test", &archive]), no_setup)?;
        push(&format!("test {name}"), "rars", measure, None);
        let clean = || {
            fresh_dir(&dest)?;
            Ok(())
        };
        let measure = repeat(&os(&[&"rars-extract", &archive, &dest]), clean)?;
        push(&format!("extract all {name}"), "rars", measure, None);
        let measure = repeat(&os(&[&"rars-select", &archive, &SELECTED, &dest]), clean)?;
        push(&format!("extract one file {name}"), "rars", measure, None);
        if let Some(unrar) = &tools.unrar {
            let label = tool_label("UnRAR", unrar);
            let mut destination = dest.clone().into_os_string();
            destination.push(std::path::MAIN_SEPARATOR_STR);
            let measure = repeat(&os(&[&"exec", &unrar.path, &"lb", &archive]), no_setup)?;
            push(&format!("list {name}"), &label, measure, None);
            let measure = repeat(
                &os(&[&"exec", &unrar.path, &"t", &"-idq", &archive]),
                no_setup,
            )?;
            push(&format!("test {name}"), &label, measure, None);
            let measure = repeat(
                &os(&[
                    &"exec",
                    &unrar.path,
                    &"x",
                    &"-idq",
                    &"-o+",
                    &archive,
                    &destination,
                ]),
                clean,
            )?;
            push(&format!("extract all {name}"), &label, measure, None);
            let measure = repeat(
                &os(&[
                    &"exec",
                    &unrar.path,
                    &"x",
                    &"-idq",
                    &"-o+",
                    &archive,
                    &SELECTED,
                    &destination,
                ]),
                clean,
            )?;
            push(&format!("extract one file {name}"), &label, measure, None);
        }
    }
    let report = serde_json::json!({
        "input_bytes": input_bytes,
        "input": "32 MiB generated text, 16 MiB random, 16 MiB x86-like code, 1,000 text files of 4 KiB",
        "runs": RUNS,
        "threads_available": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "rar": tools.rar.as_ref().map(|tool| tool.version.clone()),
        "unrar": tools.unrar.as_ref().map(|tool| tool.version.clone()),
        "rows": rows,
    });
    corpus::write_json(&out.join("bench.json"), &report)?;
    Ok(())
}

/// "RAR 6.24" or "UnRAR 7.23": the name and the version number the tool
/// printed, so a row says which release it measured.
fn tool_label(name: &str, tool: &crate::util::Tool) -> String {
    let number = tool.version.split_whitespace().nth(1).unwrap_or("?");
    format!("{name} {number}")
}

struct Counting {
    file: fs::File,
    read: Arc<AtomicU64>,
}

impl Read for Counting {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let read = self.file.read(bytes)?;
        self.read.fetch_add(read as u64, Ordering::Relaxed);
        Ok(read)
    }
}

impl Seek for Counting {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.file.seek(position)
    }
}

/// The child side: run one operation and print its measurements.
pub fn op(args: &[String]) -> Result<()> {
    let started = Instant::now();
    let mut bytes_read = None;
    let mut exit_code = None;
    let mut error = None;
    // `exec` measures the tool it runs, never this process.
    let mut children = false;
    match args.first().map(String::as_str) {
        Some("rars-create") => {
            let (level, solid, tree, archive) = (&args[1], &args[2], &args[3], &args[4]);
            let tuning = match args.get(5).map(String::as_str) {
                Some("rars") => rars::CompressionTuning::Rars,
                _ => rars::CompressionTuning::RarLike,
            };
            let mut builder = Builder::new(ArchiveVersion::Rar50)
                .compression_level(Some(level.parse()?))
                .compression_tuning(tuning)
                .solid(solid == "1");
            let mut top: Vec<_> = fs::read_dir(tree)?.collect::<io::Result<_>>()?;
            top.sort_by_key(|entry| entry.file_name());
            for entry in top {
                builder.add_path(
                    &entry.path(),
                    entry.file_name().to_string_lossy().as_bytes(),
                )?;
            }
            builder.write_to_path(Path::new(archive), None)?;
        }
        Some("rars-list") => {
            let archive = ArchiveReader::read_reader(fs::File::open(&args[1])?)?;
            let count = archive.members().count();
            assert!(count > 1000);
        }
        Some("rars-test") => {
            let archive = ArchiveReader::read_reader(fs::File::open(&args[1])?)?;
            archive.test(None)?;
        }
        Some("rars-extract") => {
            let dest = PathBuf::from(&args[2]);
            let archive = ArchiveReader::read_reader(fs::File::open(&args[1])?)?;
            archive.extract_to(None, |meta| {
                let path = dest.join(rars::entry_relative_path(&meta.name)?);
                if meta.is_directory {
                    fs::create_dir_all(&path)?;
                    return Ok(Box::new(io::sink()));
                }
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                Ok(Box::new(io::BufWriter::new(fs::File::create(&path)?)) as Box<dyn Write>)
            })?;
        }
        Some("rars-select") => {
            let (wanted, dest) = (args[2].as_bytes(), PathBuf::from(&args[3]));
            let counter = Arc::new(AtomicU64::new(0));
            let archive = ArchiveReader::read_reader(Counting {
                file: fs::File::open(&args[1])?,
                read: counter.clone(),
            })?;
            let index = archive
                .members()
                .position(|member| member.meta.name == wanted)
                .ok_or("member not found")?;
            let mut reader = archive.open_member(index, ArchiveReadOptions::new())?;
            let mut file = fs::File::create(dest.join("selected"))?;
            io::copy(&mut reader, &mut file)?;
            bytes_read = Some(counter.load(Ordering::Relaxed));
        }
        Some("exec") => {
            let status = Command::new(&args[1])
                .args(&args[2..])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .status()?;
            if !status.success() {
                return Err(format!("{} exited with {status}", args[1]).into());
            }
            children = true;
        }
        // `exec-log LOG PROGRAM ARGS...`: the tool's output goes to LOG and
        // its exit code into the report, whatever it is.
        Some("exec-log") => {
            let log = fs::File::create(&args[1])?;
            let status = Command::new(&args[2])
                .args(&args[3..])
                .stdin(std::process::Stdio::null())
                .stdout(log.try_clone()?)
                .stderr(log)
                .status()?;
            exit_code = status.code();
            children = true;
        }
        Some(op) if op.starts_with("dict-") => {
            error = crate::dict::op(op, &args[1..]).err();
        }
        _ => return Err("unknown bench-op".into()),
    }
    let measure = Measure {
        ms: started.elapsed().as_secs_f64() * 1000.0,
        peak_rss: peak_rss(children),
        bytes_read,
        cpu_ms: cpu_ms(children),
        exit_code,
        error,
    };
    println!("{}", serde_json::to_string(&measure)?);
    Ok(())
}

#[cfg(unix)]
fn peak_rss(children: bool) -> Option<u64> {
    use nix::sys::resource::{UsageWho, getrusage};
    // Linux carries the peak of the process that spawned this one across
    // `exec` into `ru_maxrss`, so the harness's own peak would be the floor of
    // every rars operation. `VmHWM` covers this process image only.
    #[cfg(target_os = "linux")]
    if !children {
        let status = fs::read_to_string("/proc/self/status").ok()?;
        let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
        let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
        return Some(kib * 1024);
    }
    let who = if children {
        UsageWho::RUSAGE_CHILDREN
    } else {
        UsageWho::RUSAGE_SELF
    };
    let max = getrusage(who).ok()?.max_rss() as u64;
    // macOS reports bytes; Linux reports KiB.
    Some(if cfg!(target_os = "macos") {
        max
    } else {
        max * 1024
    })
}

#[cfg(not(unix))]
fn peak_rss(_: bool) -> Option<u64> {
    None
}

#[cfg(unix)]
fn cpu_ms(children: bool) -> Option<f64> {
    use nix::sys::resource::{UsageWho, getrusage};
    let usage = getrusage(if children {
        UsageWho::RUSAGE_CHILDREN
    } else {
        UsageWho::RUSAGE_SELF
    })
    .ok()?;
    let ms = |time: nix::sys::time::TimeVal| {
        time.tv_sec() as f64 * 1000.0 + time.tv_usec() as f64 / 1000.0
    };
    Some(ms(usage.user_time()) + ms(usage.system_time()))
}

#[cfg(not(unix))]
fn cpu_ms(_: bool) -> Option<f64> {
    None
}
