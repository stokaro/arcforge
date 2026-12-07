//! rars as a writer: every format and option it claims, read back by
//! independent implementations and compared with the source tree.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use rars::{ArchiveVersion, Builder, FilterPolicy, WriterResources};
use serde::Serialize;

use crate::util::{Result, Tool, fresh_dir, snapshot};
use crate::{Outcome, Tools, Verdict, compare, read, source};

pub const PASSWORD: &str = "secret";

#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub id: &'static str,
    pub format: Option<ArchiveVersion>,
    pub store: bool,
    pub level: Option<u8>,
    pub solid: bool,
    pub password: bool,
    pub header_encryption: bool,
    pub blake2sp: bool,
    pub filters: bool,
    pub volume_size: Option<usize>,
    pub recovery_percent: Option<u64>,
    pub comment: bool,
    pub locked: bool,
    pub quick_open: bool,
    /// ArcForge's RAR 5 levels rather than rars's ladder.
    pub arcforge_levels: bool,
    pub features: &'static [&'static str],
}

fn plan(id: &'static str, format: ArchiveVersion, features: &'static [&'static str]) -> Plan {
    Plan {
        id,
        format: Some(format),
        features,
        ..Plan::default()
    }
}

/// The writer matrix. Legacy formats are written with each option the
/// writer limits table lists for them; RAR 5 and RAR 7 with all of them.
pub fn plans() -> Vec<Plan> {
    use ArchiveVersion::*;
    let mut plans = Vec::new();
    for (format, name) in [
        (Rar14, "rar14"),
        (Rar15, "rar15"),
        (Rar20, "rar20"),
        (Rar29, "rar29"),
    ] {
        let id = |suffix: &str| -> &'static str {
            Box::leak(format!("w-{name}-{suffix}").into_boxed_str())
        };
        plans.push(Plan {
            store: true,
            ..plan(id("store"), format, &["stored"])
        });
        plans.push(plan(id("compressed"), format, &["compressed"]));
        plans.push(Plan {
            level: Some(5),
            ..plan(id("best"), format, &["compressed", "level-5"])
        });
        plans.push(Plan {
            solid: true,
            ..plan(id("solid"), format, &["compressed", "solid"])
        });
        plans.push(Plan {
            password: true,
            ..plan(id("password"), format, &["compressed", "encrypted"])
        });
        // RAR 1.4 sets hold one member, about 20 KiB packed here.
        let volume = if format == Rar14 { 8 * 1024 } else { 32 * 1024 };
        plans.push(Plan {
            volume_size: Some(volume),
            ..plan(id("volumes"), format, &["compressed", "volumes"])
        });
        plans.push(Plan {
            comment: true,
            ..plan(id("comment"), format, &["compressed", "comment"])
        });
    }
    plans.push(Plan {
        password: true,
        header_encryption: true,
        ..plan(
            "w-rar29-header-encrypted",
            Rar29,
            &["compressed", "encrypted", "header-encrypted"],
        )
    });
    plans.push(Plan {
        filters: true,
        ..plan("w-rar29-filters", Rar29, &["compressed", "filter"])
    });
    for (format, name) in [(Rar50, "rar50"), (Rar70, "rar70")] {
        let id = |suffix: &str| -> &'static str {
            Box::leak(format!("w-{name}-{suffix}").into_boxed_str())
        };
        plans.push(Plan {
            store: true,
            ..plan(id("store"), format, &["stored"])
        });
        plans.push(Plan {
            level: Some(1),
            ..plan(id("fastest"), format, &["compressed", "level-1"])
        });
        plans.push(plan(id("compressed"), format, &["compressed", "level-3"]));
        plans.push(Plan {
            level: Some(5),
            ..plan(id("best"), format, &["compressed", "level-5"])
        });
        plans.push(Plan {
            solid: true,
            ..plan(id("solid"), format, &["compressed", "solid"])
        });
        plans.push(Plan {
            filters: true,
            ..plan(id("filters"), format, &["compressed", "filter"])
        });
        plans.push(Plan {
            password: true,
            ..plan(id("password"), format, &["compressed", "encrypted"])
        });
        plans.push(Plan {
            password: true,
            header_encryption: true,
            ..plan(
                id("header-encrypted"),
                format,
                &["compressed", "encrypted", "header-encrypted"],
            )
        });
        plans.push(Plan {
            blake2sp: true,
            ..plan(id("blake2"), format, &["compressed", "blake2sp"])
        });
        plans.push(Plan {
            volume_size: Some(32 * 1024),
            ..plan(id("volumes"), format, &["compressed", "volumes"])
        });
        plans.push(Plan {
            solid: true,
            volume_size: Some(32 * 1024),
            ..plan(
                id("solid-volumes"),
                format,
                &["compressed", "solid", "volumes"],
            )
        });
        plans.push(Plan {
            recovery_percent: Some(10),
            ..plan(id("recovery"), format, &["compressed", "recovery-record"])
        });
        plans.push(Plan {
            comment: true,
            ..plan(id("comment"), format, &["compressed", "comment"])
        });
        plans.push(Plan {
            locked: true,
            ..plan(id("locked"), format, &["compressed", "locked"])
        });
        // The ids are older than ArcForge's levels, which were rars's
        // rar-like ladder until #629, and stay so recorded results compare.
        for (level, suffix) in [(3, "rar-like-m3"), (5, "rar-like-m5")] {
            plans.push(Plan {
                level: Some(level),
                arcforge_levels: true,
                ..plan(id(suffix), format, &["compressed", "arcforge-levels"])
            });
        }
        plans.push(Plan {
            solid: true,
            arcforge_levels: true,
            ..plan(
                id("rar-like-solid"),
                format,
                &["compressed", "solid", "arcforge-levels"],
            )
        });
        plans.push(Plan {
            quick_open: true,
            ..plan(id("quick-open"), format, &["compressed", "quick-open"])
        });
    }
    plans
}

/// rars writes symlinks for RAR 2.0 and later, in single archives only.
pub fn links(plan: &Plan) -> bool {
    let format = plan.format.expect("plan has a format");
    plan.volume_size.is_none()
        && !matches!(
            format,
            ArchiveVersion::Rar13 | ArchiveVersion::Rar14 | ArchiveVersion::Rar15
        )
}

/// RAR 1.4 volume sets hold one member, as RAR 1.4 wrote them; rars
/// refuses more. That set gets the text file alone.
fn single_input(plan: &Plan) -> bool {
    plan.format == Some(ArchiveVersion::Rar14) && plan.volume_size.is_some()
}

const SINGLE: &str = "text/words.txt";

pub const COMMENT: &str = "ArcForge writer test\n";

/// Write one archive. Returns its files in volume order.
pub fn build(
    plan: &Plan,
    tree: &Path,
    out: &Path,
) -> std::result::Result<Vec<PathBuf>, rars::Error> {
    let format = plan.format.expect("plan has a format");
    let mut builder = Builder::new(format)
        .store(plan.store)
        .compression_level(plan.level)
        .solid(plan.solid)
        .password(plan.password.then(|| PASSWORD.as_bytes().to_vec()))
        .header_encryption(plan.header_encryption)
        .blake2sp(plan.blake2sp)
        .filter_policy(plan.filters.then_some(FilterPolicy::Auto))
        .recovery_percent(plan.recovery_percent)
        .volume_size(plan.volume_size)
        .comment(plan.comment.then(|| COMMENT.as_bytes().to_vec()));
    if plan.arcforge_levels {
        builder = crate::util::arcforge_level(builder, plan.level.unwrap_or(3))?;
    }
    if plan.locked || plan.quick_open {
        builder = builder.archive_metadata(None, plan.locked, plan.quick_open)?;
    }
    if !single_input(plan) {
        let mut top: Vec<_> = fs::read_dir(tree)?.collect::<std::io::Result<_>>()?;
        top.sort_by_key(|entry| entry.file_name());
        for entry in top {
            let name = entry.file_name().to_string_lossy().into_owned();
            builder.add_path(&entry.path(), name.as_bytes())?;
        }
    } else {
        builder.add_path(&tree.join(SINGLE), SINGLE.as_bytes())?;
    }
    if links(plan) {
        builder.add_unix_symlink(
            source::LINK_NAME.as_bytes().to_vec(),
            source::LINK_TARGET.as_bytes().to_vec(),
            false,
            Some(rars::Timestamp::from_unix_seconds(1_715_000_100)),
            Some(0o777),
        )?;
    }
    let first = out.join(format!("{}.rar", plan.id));
    if plan.volume_size.is_some() {
        builder.write_volumes_to_path(&first, true, &WriterResources::default(), None)
    } else {
        builder.write_to_path(&first, None)?;
        Ok(vec![first])
    }
}

#[derive(Serialize)]
pub struct ReaderResult {
    pub verdict: Verdict,
    pub notes: Vec<String>,
    /// Files whose modification time differs by more than the format's
    /// resolution.
    pub time_mismatches: Vec<String>,
}

#[derive(Serialize)]
pub struct Row {
    pub id: &'static str,
    pub features: &'static [&'static str],
    pub written: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub bytes: u64,
    pub volumes: usize,
    pub write_ms: u128,
    /// `Compression:` as official UnRAR lists the first member.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub listed_as: Option<String>,
    /// Archive comment as official UnRAR extracts it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment_matches: Option<bool>,
    /// UnRAR's `Details:` line and the service records it lists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub services: Vec<String>,
    pub readers: BTreeMap<&'static str, ReaderResult>,
}

pub fn run(tools: &Tools, out: &Path) -> Result<Vec<Row>> {
    let work = fresh_dir(&out.join("write"))?;
    let tree = work.join("tree");
    source::materialize(&tree)?;
    let archives = fresh_dir(&work.join("archives"))?;
    let mut rows = Vec::new();
    for plan in plans() {
        let format = plan.format.expect("plan has a format");
        let started = Instant::now();
        let built = build(&plan, &tree, &archives);
        let write_ms = started.elapsed().as_millis();
        let mut row = Row {
            id: plan.id,
            features: plan.features,
            written: built.is_ok(),
            error: built.as_ref().err().map(read::describe),
            bytes: 0,
            volumes: 0,
            write_ms,
            listed_as: None,
            comment_matches: None,
            details: None,
            services: Vec::new(),
            readers: BTreeMap::new(),
        };
        let Ok(paths) = built else {
            println!(
                "{:<34} not written: {}",
                plan.id,
                row.error.as_deref().unwrap_or("")
            );
            rows.push(row);
            continue;
        };
        row.volumes = paths.len();
        row.bytes = paths
            .iter()
            .filter_map(|path| fs::metadata(path).ok())
            .map(|meta| meta.len())
            .sum();
        let password = plan.password.then_some(PASSWORD);
        let (mut expected_entries, expected_times) = source::expected(links(&plan) && cfg!(unix));
        if single_input(&plan) {
            expected_entries.retain(|name, _| name == SINGLE || name == "text");
        }
        let expected = Outcome {
            ok: true,
            error: None,
            entries: expected_entries,
        };
        let legacy = !matches!(format, ArchiveVersion::Rar50 | ArchiveVersion::Rar70);
        let tolerance = if legacy { 2 } else { 0 };
        let mut check =
            |name: &'static str, outcome: Outcome, times: Option<BTreeMap<String, i64>>| {
                let (verdict, notes) = compare(&outcome, &expected);
                let time_mismatches = times
                    .map(|times| time_mismatches(&expected_times, &times, tolerance))
                    .unwrap_or_default();
                row.readers.insert(
                    name,
                    ReaderResult {
                        verdict,
                        notes,
                        time_mismatches,
                    },
                );
            };
        // The candidate reading its own output: recorded, not counted as
        // interoperability.
        let mut own = read::rars_read(&paths, password.map(str::as_bytes));
        if !cfg!(unix) {
            own.entries.remove(source::LINK_NAME);
        }
        check("rars", own, None);
        let dest = work.join("extract");
        if let Some(unrar) = &tools.unrar {
            let (outcome, times) = extract(unrar, &paths[0], password, &dest)?;
            check("unrar", outcome, Some(times));
            let listed = listing(unrar, &paths[0], password)?;
            row.listed_as = listed.compression;
            if plan.comment {
                row.comment_matches = Some(listed.comment.as_deref() == Some(COMMENT.trim_end()));
            }
            row.details = listed.details;
            row.services = listed.services;
        }
        if let Some(sevenzip) = &tools.sevenzip {
            let (outcome, times) = extract(sevenzip, &paths[0], password, &dest)?;
            check("7z", outcome, Some(times));
        }
        if let Some(bsdtar) = &tools.bsdtar
            && password.is_none()
            && paths.len() == 1
        {
            let (outcome, times) = extract(bsdtar, &paths[0], None, &dest)?;
            check("bsdtar", outcome, Some(times));
        }
        println!(
            "{:<34} {:>8} B  {}",
            plan.id,
            row.bytes,
            row.readers
                .iter()
                .map(|(name, result)| format!(
                    "{name}:{:?}{}",
                    result.verdict,
                    if result.time_mismatches.is_empty() {
                        ""
                    } else {
                        "(time)"
                    }
                ))
                .collect::<Vec<_>>()
                .join(" ")
        );
        rows.push(row);
    }
    Ok(rows)
}

fn time_mismatches(
    expected: &BTreeMap<String, i64>,
    found: &BTreeMap<String, i64>,
    tolerance: i64,
) -> Vec<String> {
    expected
        .iter()
        .filter_map(|(name, want)| {
            let got = found.get(name)?;
            ((got - want).abs() > tolerance).then(|| format!("{name}: {got} instead of {want}"))
        })
        .collect()
}

/// Extract with an independent reader and snapshot the result.
pub fn extract(
    tool: &Tool,
    first: &Path,
    password: Option<&str>,
    dest: &Path,
) -> Result<(Outcome, BTreeMap<String, i64>)> {
    fresh_dir(dest)?;
    let mut args: Vec<OsString> = Vec::new();
    match tool.name {
        "unrar" | "rar" => {
            args.extend(["x", "-y", "-o+", "-idq"].map(OsString::from));
            args.push(match password {
                Some(password) => format!("-p{password}").into(),
                None => "-p-".into(),
            });
            args.push(first.into());
            let mut destination = dest.as_os_str().to_owned();
            destination.push(std::path::MAIN_SEPARATOR_STR);
            args.push(destination);
        }
        "7z" => {
            args.extend(["x", "-y", "-bd"].map(OsString::from));
            args.push(format!("-p{}", password.unwrap_or("")).into());
            let mut output = OsString::from("-o");
            output.push(dest);
            args.push(output);
            args.push(first.into());
        }
        "bsdtar" => {
            args.extend(["-x", "-f"].map(OsString::from));
            args.push(first.into());
            args.push("-C".into());
            args.push(dest.into());
        }
        other => return Err(format!("no extraction command for {other}").into()),
    }
    let refs: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
    let run = tool.run(&refs, None)?;
    let (entries, times) = snapshot(dest)?;
    Ok((
        Outcome {
            ok: run.ok(),
            error: (!run.ok()).then(|| format!("exit {:?}: {}", run.status, run.tail())),
            entries,
        },
        times,
    ))
}

/// What official UnRAR's technical listing says about an archive: the
/// compression of the text file, which every format compresses, the comment,
/// the archive details and the service records.
#[derive(Default)]
pub struct Listing {
    /// `Compression:` of the text file, which every format compresses.
    pub compression: Option<String>,
    pub comment: Option<String>,
    /// The `Details:` line: format, solid, recovery record, lock.
    pub details: Option<String>,
    /// Service records, such as QO, RR and CMT.
    pub services: Vec<String>,
}

pub fn listing(unrar: &Tool, first: &Path, password: Option<&str>) -> Result<Listing> {
    let password = match password {
        Some(password) => format!("-p{password}"),
        None => "-p-".into(),
    };
    let run = unrar.run(
        &[OsStr::new("lta"), OsStr::new(&password), first.as_os_str()],
        None,
    )?;
    let lines: Vec<&str> = run.stdout.lines().collect();
    let mut found = Listing {
        comment: lines
            .iter()
            .position(|line| line.trim() == "Archive comment:")
            .map(|start| {
                lines[start + 1..]
                    .iter()
                    .take_while(|line| !line.starts_with("Archive: "))
                    .copied()
                    .collect::<Vec<_>>()
                    .join("\n")
                    .trim()
                    .to_string()
            }),
        ..Listing::default()
    };
    let mut name = "";
    for line in &lines {
        let line = line.trim();
        if let Some(value) = line.strip_prefix("Details: ") {
            found.details.get_or_insert_with(|| value.to_string());
        } else if let Some(value) = line.strip_prefix("Name: ") {
            name = value;
        } else if line == "Type: Service" {
            found.services.push(name.to_string());
        } else if name == "text/words.txt"
            && let Some(value) = line.strip_prefix("Compression: ")
        {
            found.compression.get_or_insert_with(|| value.to_string());
        }
    }
    Ok(found)
}
