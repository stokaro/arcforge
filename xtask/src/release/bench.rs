//! A bounded performance report for the unpacked package (#43).
//!
//! The packaged CLI creates one archive of each main format from a fixed,
//! generated corpus. It then times each archive's index (`list`), a
//! selective read of one entry (`preview`), whole-archive throughput
//! (`test` and `extract`), and the peak memory of an extraction where the
//! host's `time` program reports it. One more case measures cancellation
//! latency: how long `test` takes to stop after its cooperative deadline.
//! The report records the timings with the runner, CPU, operating system and
//! image, as JSON and as a markdown table for the job summary. Hosted
//! runners vary too much between runs and machines for a timing threshold
//! to mean anything, so the report gates nothing except a generous ceiling
//! per command: a command that hangs, or runs for minutes on a corpus the
//! CLI handles in about a second, fails the step.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{Manifest, Target, build_info, inspect_package, source_state};
use crate::{Options, Result};

const SCHEMA: &str = "arcforge.package-performance";
const SCHEMA_VERSION: u64 = 1;
/// Timed runs of each read operation; the report keeps every sample.
const RUNS: usize = 3;
/// A command over this fails the step as a hang or gross regression.
const CEILING: Duration = Duration::from_secs(120);
const ROOT: &str = "Bench corpus";
const NOTES: usize = 1000;
const NOTE_GROUPS: usize = 20;
const MEDIA_BYTES: usize = 4 * 1024 * 1024;

/// The formats the report covers, as `create --format` values, with the
/// archive name and the extra arguments that select the default method.
const FORMATS: [(&str, &str); 5] = [
    ("zip", "bench.zip"),
    ("7z", "bench.7z"),
    ("tar.gz", "bench.tar.gz"),
    ("tar.zst", "bench.tar.zst"),
    ("rar", "bench.rar"),
];
const READS: [&str; 4] = ["list", "preview", "test", "extract"];
/// The entry `preview` reads: one note in the middle of the corpus.
const PREVIEWED: &str = "Bench corpus/notes/10/note-0510.txt";
/// One bzip2 stream of 64 MiB of zeros, from CPython 3.15's
/// `bz2.compress(bytes(64 << 20), 9)`; [`CANCEL_STREAMS`] copies decode to
/// 2 GiB, far more than the CLI tests in [`CANCEL_AFTER`] seconds.
const CANCEL_STREAM: &str = "425a68393141592653590e09e2df015f8e4000c0000008200030804d4642a025a90a8097314159265359bc04b5c300a275c000c0000008200020a40836328a884d2a2a2138bb9229c2848500bb83e8";
const CANCEL_STREAMS: usize = 32;
const CANCEL_AFTER: u64 = 1;
/// `test` exits 12 when a limit stopped it.
const STOPPED_EXIT: i32 = 12;

/// A small deterministic generator, so every target times the same bytes.
struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit as u64) as usize
    }
}

const WORDS: [&str; 32] = [
    "archive", "entry", "folder", "stream", "header", "member", "offset", "record", "volume",
    "method", "level", "window", "block", "table", "index", "check", "copy", "save", "open",
    "read", "write", "list", "test", "extract", "name", "size", "time", "mode", "path", "data",
    "file", "note",
];

/// The corpus: relative path and contents, folders with no contents.
/// About 14 MiB in 1002 files: many small text notes, which stress the
/// index, one incompressible file and one large compressible table.
pub(crate) fn corpus() -> Vec<(String, Option<Vec<u8>>)> {
    let mut random = XorShift(0x2545_f491_4f6c_dd1d);
    let mut files = vec![(ROOT.to_owned(), None), (format!("{ROOT}/media"), None)];
    for group in 0..NOTE_GROUPS {
        files.push((format!("{ROOT}/notes/{group:02}"), None));
    }
    files.insert(2, (format!("{ROOT}/notes"), None));
    for index in 0..NOTES {
        let size = 1024 + random.below(11 * 1024);
        let mut text = String::with_capacity(size + 16);
        while text.len() < size {
            text.push_str(WORDS[random.below(WORDS.len())]);
            text.push(if random.below(12) == 0 { '\n' } else { ' ' });
        }
        files.push((
            format!(
                "{ROOT}/notes/{:02}/note-{index:04}.txt",
                index % NOTE_GROUPS
            ),
            Some(text.into_bytes()),
        ));
    }
    let noise: Vec<u8> = (0..MEDIA_BYTES / 8)
        .flat_map(|_| random.next().to_le_bytes())
        .collect();
    files.push((format!("{ROOT}/media/noise.bin"), Some(noise)));
    let mut table = String::with_capacity(MEDIA_BYTES + 64);
    let mut row = 0_u64;
    while table.len() < MEDIA_BYTES {
        let _ = writeln!(
            table,
            "{row},{},{},{}",
            WORDS[random.below(WORDS.len())],
            random.below(100_000),
            random.below(1000) as f64 / 10.0
        );
        row += 1;
    }
    files.push((format!("{ROOT}/media/table.csv"), Some(table.into_bytes())));
    files
}

fn corpus_digest(corpus: &[(String, Option<Vec<u8>>)]) -> String {
    let mut hash = Sha256::new();
    for (path, contents) in corpus {
        hash.update(path.as_bytes());
        hash.update([0]);
        if let Some(bytes) = contents {
            hash.update(Sha256::digest(bytes));
        }
    }
    format!("{:x}", hash.finalize())
}

/// Run the packaged CLI once with an empty `PATH`; return the elapsed time.
fn timed(work: &Path, cli: &Path, arguments: &[&str]) -> Result<Duration> {
    timed_with_exit(work, cli, arguments, 0)
}

/// Like [`timed`], for a command expected to exit with `expected`; the
/// standard output stays in `bench.stdout`.
fn timed_with_exit(work: &Path, cli: &Path, arguments: &[&str], expected: i32) -> Result<Duration> {
    let stdout = work.join("bench.stdout");
    let stderr = work.join("bench.stderr");
    let start = Instant::now();
    let mut child = Command::new(cli)
        .args(arguments)
        .current_dir(work)
        .env("PATH", "")
        .stdin(Stdio::null())
        .stdout(File::create(&stdout)?)
        .stderr(File::create(&stderr)?)
        .spawn()?;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > CEILING {
            child.kill()?;
            child.wait()?;
            return Err(format!(
                "packaged {arguments:?} ran for more than {} s on the benchmark corpus: a hang or a gross regression",
                CEILING.as_secs()
            )
            .into());
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    let elapsed = start.elapsed();
    let errors = fs::read_to_string(&stderr).unwrap_or_default();
    if status.code() != Some(expected) || !errors.is_empty() {
        return Err(
            format!("packaged {arguments:?} failed in the benchmark: {status}; {errors}").into(),
        );
    }
    Ok(elapsed)
}

/// The peak resident memory of one run, where the host's `time` program
/// reports it: BSD `time -l` on macOS, GNU `time -v` on Linux. None on
/// Windows and where the program is missing.
fn peak_memory(work: &Path, cli: &Path, arguments: &[&str]) -> Result<Option<u64>> {
    let time = Path::new("/usr/bin/time");
    let (flag, label, scale) = if cfg!(target_os = "macos") {
        ("-l", "maximum resident set size", 1)
    } else if cfg!(target_os = "linux") {
        ("-v", "Maximum resident set size (kbytes):", 1024)
    } else {
        return Ok(None);
    };
    if !time.is_file() {
        return Ok(None);
    }
    let output = Command::new(time)
        .arg(flag)
        .arg(cli)
        .args(arguments)
        .current_dir(work)
        .env("PATH", "")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "packaged {arguments:?} failed under {}: {}",
            time.display(),
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(String::from_utf8_lossy(&output.stderr)
        .lines()
        .find_map(|line| {
            let line = line.trim();
            let value = if cfg!(target_os = "macos") {
                line.strip_suffix(label)?.trim()
            } else {
                line.strip_prefix(label)?.trim()
            };
            value.parse::<u64>().ok().map(|value| value * scale)
        }))
}

/// The ID `list --json` gives the entry at `path`.
fn entry_id(listing: &[u8], path: &str) -> Result<String> {
    let listing: Value = serde_json::from_slice(listing)?;
    listing["data"]["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| entry["name"]["display"] == path)
        .map(|entry| entry["id"].to_string())
        .ok_or_else(|| format!("the benchmark listing has no {path}").into())
}

fn milliseconds(duration: Duration) -> f64 {
    (duration.as_secs_f64() * 10_000.0).round() / 10.0
}

fn count_files(root: &Path) -> Result<usize> {
    let mut count = 0;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            count += count_files(&entry.path())?;
        } else if kind.is_file() {
            count += 1;
        } else {
            return Err(format!(
                "the benchmark extraction made a link: {}",
                entry.path().display()
            )
            .into());
        }
    }
    Ok(count)
}

fn first_line(program: &str, arguments: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    output.status.success().then(|| line.to_owned())
}

/// What the runner reports about itself and the machine under it.
fn machine() -> Value {
    let variable = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let (cpu, memory, os_version, kernel) = if cfg!(target_os = "macos") {
        (
            first_line("/usr/sbin/sysctl", &["-n", "machdep.cpu.brand_string"]),
            first_line("/usr/sbin/sysctl", &["-n", "hw.memsize"])
                .and_then(|bytes| bytes.parse::<u64>().ok()),
            first_line("/usr/bin/sw_vers", &["-productVersion"]).map(|version| {
                let build = first_line("/usr/bin/sw_vers", &["-buildVersion"]).unwrap_or_default();
                format!("macOS {version} ({build})")
            }),
            first_line("/usr/bin/uname", &["-r"]),
        )
    } else if cfg!(target_os = "linux") {
        let cpuinfo = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        let field = |name: &str| {
            cpuinfo.lines().find_map(|line| {
                let (key, value) = line.split_once(':')?;
                (key.trim() == name).then(|| value.trim().to_owned())
            })
        };
        // ARM64 Linux names the core in /proc/cpuinfo by implementer and
        // part only; lscpu knows the common names.
        let lscpu = || {
            let output = Command::new("/usr/bin/lscpu")
                .env("LC_ALL", "C")
                .output()
                .ok()?;
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .find_map(|line| {
                    let (key, value) = line.split_once(':')?;
                    (key.trim() == "Model name").then(|| value.trim().to_owned())
                })
                .filter(|name| !name.is_empty() && name != "-")
        };
        let cpu = field("model name").or_else(lscpu).or_else(|| {
            Some(format!(
                "implementer {} part {}",
                field("CPU implementer")?,
                field("CPU part")?
            ))
        });
        let memory = fs::read_to_string("/proc/meminfo").ok().and_then(|text| {
            let kib = text
                .lines()
                .find_map(|line| line.strip_prefix("MemTotal:"))?;
            kib.trim()
                .trim_end_matches("kB")
                .trim()
                .parse::<u64>()
                .ok()
                .map(|kib| kib * 1024)
        });
        let os = fs::read_to_string("/etc/os-release").ok().and_then(|text| {
            text.lines()
                .find_map(|line| line.strip_prefix("PRETTY_NAME="))
                .map(|name| name.trim_matches('"').to_owned())
        });
        (cpu, memory, os, first_line("uname", &["-r"]))
    } else {
        let script = "$p = Get-CimInstance Win32_Processor | Select-Object -First 1; \
            $c = Get-CimInstance Win32_ComputerSystem; $o = Get-CimInstance Win32_OperatingSystem; \
            \"$($p.Name.Trim())|$($c.TotalPhysicalMemory)|$($o.Caption) $($o.Version)\"";
        let line = first_line(
            "powershell",
            &["-NoProfile", "-NonInteractive", "-Command", script],
        );
        let mut parts = line
            .as_deref()
            .unwrap_or("")
            .splitn(3, '|')
            .map(str::to_owned);
        let cpu = parts
            .next()
            .filter(|text| !text.is_empty())
            .or_else(|| variable("PROCESSOR_IDENTIFIER"));
        let memory = parts.next().and_then(|bytes| bytes.parse::<u64>().ok());
        (cpu, memory, parts.next(), None)
    };
    json!({
        "runner": {
            "environment": variable("RUNNER_ENVIRONMENT"),
            "os": variable("RUNNER_OS"),
            "arch": variable("RUNNER_ARCH"),
            "image_os": variable("ImageOS"),
            "image_version": variable("ImageVersion"),
        },
        "cpu": cpu,
        "logical_cpus": std::thread::available_parallelism().map(usize::from).ok(),
        "memory_bytes": memory,
        "os": os_version,
        "kernel": kernel,
    })
}

/// `cargo xtask bench-package --report NEW_DIR`: time the packaged CLI.
pub fn bench_package(root: &Path, options: &Options) -> Result<()> {
    let report_directory = options
        .report
        .as_deref()
        .ok_or("bench-package requires --report NEW_DIR")?;
    let manifest = Manifest::load(root)?;
    let host = crate::package::host_target(root)?;
    let target = &manifest
        .target(options.target.as_deref().unwrap_or(&host))?
        .for_variant(options.variant())?;
    let dist = options
        .directory
        .clone()
        .unwrap_or_else(|| target.variant.delivery_directory(root));
    let Some(execution) = crate::package::execution(&host, &target.target) else {
        return Err(format!("the benchmark runs {0}; host is {host}", target.target).into());
    };
    let (commit, dirty) = source_state(root)?;
    let expected_build = build_info(&manifest, target, commit.as_deref(), dirty);
    let (directory, digest) = inspect_package(root, &dist, target, &expected_build)?;
    fs::create_dir(report_directory).map_err(|error| {
        format!(
            "--report needs a new directory: {}: {error}",
            report_directory.display()
        )
    })?;
    let report = run(&directory.0, target)?;
    let report = json!({
        "schema": SCHEMA,
        "version": SCHEMA_VERSION,
        "package": {"archive": target.filename(), "archive_sha256": digest, "build": expected_build},
        "target": target.target,
        "translation": execution.translation(),
        "machine": machine(),
        "runs": RUNS,
        "ceiling_seconds": CEILING.as_secs(),
        "gate": "report only; a command over the ceiling fails",
        "corpus": report.corpus,
        "results": report.results,
        "cancellation": report.cancellation,
        "not_measured": ["temporary disk use"],
    });
    fs::write(
        report_directory.join("report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    let summary = summary(&report);
    fs::write(report_directory.join("summary.md"), &summary)?;
    print!("{summary}");
    Ok(())
}

struct Measured {
    corpus: Value,
    results: Vec<Value>,
    cancellation: Value,
}

fn run(bundle: &Path, target: &Target) -> Result<Measured> {
    let cli = bundle.join(target.cli()?);
    let work = bundle.join("bench");
    fs::create_dir(&work)?;
    let corpus = corpus();
    let mut bytes = 0_u64;
    let mut files = 0;
    for (path, contents) in &corpus {
        match contents {
            Some(contents) => {
                fs::write(work.join(path), contents)?;
                bytes += contents.len() as u64;
                files += 1;
            }
            None => fs::create_dir_all(work.join(path))?,
        }
    }
    let corpus_record = json!({
        "files": files,
        "folders": corpus.len() - files,
        "bytes": bytes,
        "sha256": corpus_digest(&corpus),
    });
    let mut results = Vec::new();
    for (format, archive) in FORMATS {
        let created = timed(
            &work,
            &cli,
            &[
                "create", "--format", format, "--output", archive, "--json", "--", ROOT,
            ],
        )?;
        let archive_bytes = fs::metadata(work.join(archive))?.len();
        results.push(result(format, "create", archive_bytes, bytes, &[created]));
        let mut previewed = String::new();
        for operation in READS {
            let mut samples = Vec::new();
            for run in 0..RUNS {
                let destination = format!("x-{run}");
                let arguments: Vec<&str> = match operation {
                    "extract" => vec!["extract", archive, "--output", &destination, "--json"],
                    "preview" => vec!["preview", archive, "--entry", &previewed, "--json"],
                    _ => vec![operation, archive, "--json"],
                };
                samples.push(timed(&work, &cli, &arguments)?);
                if operation == "list" && run == 0 {
                    previewed = entry_id(&fs::read(work.join("bench.stdout"))?, PREVIEWED)?;
                }
                if operation == "extract" {
                    let extracted = count_files(&work.join(&destination))?;
                    if extracted != files {
                        return Err(format!(
                            "packaged extract of {archive} wrote {extracted} files; the corpus has {files}"
                        )
                        .into());
                    }
                    fs::remove_dir_all(work.join(&destination))?;
                }
            }
            let mut row = result(format, operation, archive_bytes, bytes, &samples);
            if operation == "extract" {
                row["peak_memory_bytes"] = json!(peak_memory(
                    &work,
                    &cli,
                    &["extract", archive, "--output", "x-memory", "--json"],
                )?);
                if work.join("x-memory").exists() {
                    fs::remove_dir_all(work.join("x-memory"))?;
                }
            }
            results.push(row);
        }
        fs::remove_file(work.join(archive))?;
    }
    Ok(Measured {
        corpus: corpus_record,
        results,
        cancellation: cancellation(&work, &cli)?,
    })
}

/// Time `test` of a 2 GiB bzip2 stream with a one-second deadline: the
/// latency is how long after the deadline the command exits. A machine
/// that tests it all first records no latency.
fn cancellation(work: &Path, cli: &Path) -> Result<Value> {
    let stream = super::decode_smoke_fixture(CANCEL_STREAM)?;
    fs::write(work.join("zeros.bz2"), stream.repeat(CANCEL_STREAMS))?;
    let limit = CANCEL_AFTER.to_string();
    let arguments = [
        "test",
        "zeros.bz2",
        "--time-limit-seconds",
        &limit,
        "--json",
    ];
    let elapsed = match timed_with_exit(work, cli, &arguments, STOPPED_EXIT) {
        Ok(elapsed) => elapsed,
        Err(_) if timed(work, cli, &arguments).is_ok() => {
            return Ok(json!({"outcome": "finished_before_the_deadline"}));
        }
        Err(error) => return Err(error),
    };
    let report: Value = serde_json::from_slice(&fs::read(work.join("bench.stdout"))?)?;
    if report["data"]["report"]["outcome"] != "incomplete" {
        return Err(format!("the deadline did not stop the test: {report}").into());
    }
    fs::remove_file(work.join("zeros.bz2"))?;
    let deadline = Duration::from_secs(CANCEL_AFTER);
    Ok(json!({
        "outcome": "stopped",
        "deadline_ms": milliseconds(deadline),
        "elapsed_ms": milliseconds(elapsed),
        "latency_ms": milliseconds(elapsed.saturating_sub(deadline)),
        "stopped": report["data"]["report"]["stopped"],
    }))
}

fn result(
    format: &str,
    operation: &str,
    archive_bytes: u64,
    corpus_bytes: u64,
    samples: &[Duration],
) -> Value {
    let mut sorted = samples.to_vec();
    sorted.sort();
    let median = sorted[sorted.len() / 2];
    let throughput = (!matches!(operation, "list" | "preview") && !median.is_zero())
        .then(|| (corpus_bytes as f64 / 1_048_576.0 / median.as_secs_f64() * 10.0).round() / 10.0);
    json!({
        "format": format,
        "operation": operation,
        "archive_bytes": archive_bytes,
        "samples_ms": samples.iter().map(|sample| milliseconds(*sample)).collect::<Vec<_>>(),
        "min_ms": milliseconds(sorted[0]),
        "median_ms": milliseconds(median),
        "throughput_mib_s": throughput,
    })
}

/// The report as markdown for `$GITHUB_STEP_SUMMARY`.
pub(crate) fn summary(report: &Value) -> String {
    let text = |value: &Value| match value {
        Value::Null => "unknown".to_owned(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    let machine = &report["machine"];
    let runner = &machine["runner"];
    let mut out = String::new();
    let _ = writeln!(
        out,
        "### Packaged CLI performance: {}\n",
        text(&report["target"])
    );
    let _ = writeln!(
        out,
        "Runner {} {} ({}), image {} {}, {}{}. CPU {}, {} logical CPUs, {} GiB memory.\n",
        text(&runner["os"]),
        text(&runner["arch"]),
        text(&runner["environment"]),
        text(&runner["image_os"]),
        text(&runner["image_version"]),
        text(&machine["os"]),
        report["translation"]
            .as_str()
            .map(|translation| format!(", under {translation}"))
            .unwrap_or_default(),
        text(&machine["cpu"]),
        text(&machine["logical_cpus"]),
        machine["memory_bytes"]
            .as_u64()
            .map(|bytes| format!("{:.0}", bytes as f64 / 1_073_741_824.0))
            .unwrap_or_else(|| "unknown".to_owned()),
    );
    let corpus = &report["corpus"];
    let _ = writeln!(
        out,
        "Corpus: {} files in {} folders, {:.1} MiB. Median of {} runs (create: one run). Report only; a command over {} s fails.\n",
        text(&corpus["files"]),
        text(&corpus["folders"]),
        corpus["bytes"].as_u64().unwrap_or(0) as f64 / 1_048_576.0,
        text(&report["runs"]),
        text(&report["ceiling_seconds"]),
    );
    out.push_str(
        "| Format | Archive MiB | Create ms | Index (list) ms | One entry (preview) ms | Test ms | Extract ms | Extract MiB/s | Extract peak MiB |\n",
    );
    out.push_str("| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |\n");
    for (format, _) in FORMATS {
        let rows: Vec<&Value> = report["results"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|row| row["format"] == format)
            .collect();
        let median = |operation: &str| {
            rows.iter()
                .find(|row| row["operation"] == operation)
                .map(|row| text(&row["median_ms"]))
                .unwrap_or_default()
        };
        let archive = rows
            .first()
            .and_then(|row| row["archive_bytes"].as_u64())
            .unwrap_or(0);
        let extract = rows.iter().find(|row| row["operation"] == "extract");
        let throughput = extract
            .map(|row| text(&row["throughput_mib_s"]))
            .unwrap_or_default();
        let memory = extract
            .and_then(|row| row["peak_memory_bytes"].as_u64())
            .map(|bytes| format!("{:.1}", bytes as f64 / 1_048_576.0))
            .unwrap_or_else(|| "not measured".to_owned());
        let _ = writeln!(
            out,
            "| {format} | {:.1} | {} | {} | {} | {} | {} | {throughput} | {memory} |",
            archive as f64 / 1_048_576.0,
            median("create"),
            median("list"),
            median("preview"),
            median("test"),
            median("extract"),
        );
    }
    let cancellation = &report["cancellation"];
    let _ = writeln!(
        out,
        "\nCancellation: {}. Not measured: {}.",
        if cancellation["outcome"] == "stopped" {
            format!(
                "`test` of a 2 GiB bzip2 stream stopped {} ms after its {} ms deadline",
                text(&cancellation["latency_ms"]),
                text(&cancellation["deadline_ms"])
            )
        } else {
            "the 2 GiB bzip2 test finished before its deadline, so no latency was measured"
                .to_owned()
        },
        report["not_measured"]
            .as_array()
            .into_iter()
            .flatten()
            .map(text)
            .collect::<Vec<_>>()
            .join(", "),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_corpus_is_fixed_and_bounded() {
        let first = corpus();
        assert_eq!(corpus_digest(&first), corpus_digest(&corpus()));
        let files = first
            .iter()
            .filter(|(_, contents)| contents.is_some())
            .count();
        let bytes: usize = first
            .iter()
            .filter_map(|(_, contents)| contents.as_ref())
            .map(Vec::len)
            .sum();
        assert_eq!(files, NOTES + 2);
        assert!((12 << 20..20 << 20).contains(&bytes), "{bytes}");
        // Every folder precedes its contents, so the writer can create it.
        for (index, (path, _)) in first.iter().enumerate() {
            if let Some((parent, _)) = path.rsplit_once('/') {
                assert!(
                    first[..index]
                        .iter()
                        .any(|(folder, contents)| folder == parent && contents.is_none()),
                    "{path}"
                );
            }
        }
    }

    /// Runs the whole benchmark against a CLI a developer built, named by
    /// `ARCFORGE_BENCH_CLI`, and prints the summary. Without the variable
    /// the test has nothing to run.
    #[test]
    fn the_benchmark_runs_with_a_built_cli() -> Result<()> {
        let Some(cli) = std::env::var_os("ARCFORGE_BENCH_CLI") else {
            return Ok(());
        };
        let root = crate::workspace_root()?;
        let manifest = Manifest::load(&root)?;
        let target = manifest.target(&crate::package::host_target(&root)?)?;
        let bundle = super::super::unpack::Directory::new()?;
        fs::copy(cli, bundle.0.join(target.cli()?))?;
        let measured = run(&bundle.0, target)?;
        println!(
            "{}",
            summary(&json!({
                "target": target.target,
                "machine": machine(),
                "corpus": measured.corpus,
                "runs": RUNS,
                "ceiling_seconds": CEILING.as_secs(),
                "results": measured.results,
                "cancellation": measured.cancellation,
                "not_measured": ["temporary disk use"],
            }))
        );
        Ok(())
    }

    #[test]
    fn the_cancellation_stream_decodes_to_2_gib_of_zeros() -> Result<()> {
        let stream = crate::release::decode_smoke_fixture(CANCEL_STREAM)?;
        // "BZh9", one block and the end-of-stream marker: a whole stream.
        assert!(stream.starts_with(b"BZh9"));
        assert_eq!(stream.len(), 79);
        assert_eq!(CANCEL_STREAMS << 26, 2 << 30);
        Ok(())
    }

    #[test]
    fn the_summary_names_the_runner_and_every_format() {
        let results: Vec<Value> = FORMATS
            .iter()
            .flat_map(|(format, _)| {
                ["create", "list", "preview", "test", "extract"].map(|operation| {
                    result(
                        format,
                        operation,
                        1_048_576,
                        14 << 20,
                        &[Duration::from_millis(250)],
                    )
                })
            })
            .collect();
        let report = json!({
            "target": "x86_64-unknown-linux-gnu",
            "translation": null,
            "machine": {"runner": {"os": "Linux", "arch": "X64", "environment": "github-hosted",
                "image_os": "ubuntu24", "image_version": "20261201.1"},
                "cpu": "AMD EPYC 7763", "logical_cpus": 4, "memory_bytes": 17_179_869_184_u64,
                "os": "Ubuntu 24.04.3 LTS"},
            "corpus": {"files": 1002, "folders": 23, "bytes": 14 << 20},
            "runs": RUNS,
            "ceiling_seconds": 120,
            "results": results,
            "cancellation": {"outcome": "stopped", "deadline_ms": 1000.0, "latency_ms": 12.5},
            "not_measured": ["temporary disk use"],
        });
        let summary = summary(&report);
        assert!(
            summary.contains("stopped 12.5 ms after its 1000.0 ms deadline"),
            "{summary}"
        );
        assert!(
            summary.contains("Not measured: temporary disk use."),
            "{summary}"
        );
        assert!(summary.contains("image ubuntu24 20261201.1"), "{summary}");
        assert!(
            summary.contains("CPU AMD EPYC 7763, 4 logical CPUs, 16 GiB"),
            "{summary}"
        );
        for (format, _) in FORMATS {
            assert!(
                summary.contains(&format!("| {format} | 1.0 | 250.0 | 250.0 | 250.0 | 250.0 | 250.0 | 56.0 | not measured |")),
                "{summary}"
            );
        }
    }
}
