//! Recovery records: does repair actually restore damaged archives, does
//! official RAR accept rars' records, and is the input kept on failure?

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use rars::{ArchiveReadOptions, ArchiveReader};
use serde::Serialize;

use crate::util::{Result, fresh_dir, sha256_file};
use crate::{Outcome, Tools, Verdict, compare, source, write};

#[derive(Serialize)]
pub struct Row {
    pub id: String,
    pub repaired_by: &'static str,
    pub damage: String,
    pub repair: String,
    /// Official UnRAR extracting the repaired archive, against the source.
    pub verified_by_unrar: Option<Verdict>,
    pub input_unchanged: bool,
    pub pass: bool,
}

/// Overwrite `len` bytes from `fraction` of the file on.
fn damage(input: &Path, output: &Path, fraction: f64, len: usize) -> Result<String> {
    let mut bytes = fs::read(input)?;
    let start = (bytes.len() as f64 * fraction) as usize;
    let end = (start + len).min(bytes.len());
    for byte in &mut bytes[start..end] {
        *byte = !*byte;
    }
    fs::write(output, &bytes)?;
    Ok(format!(
        "{} bytes inverted at offset {start} of {}",
        end - start,
        bytes.len()
    ))
}

fn rars_repair(
    input: &Path,
    output: &Path,
) -> std::result::Result<rars::RecoveryRepairReport, rars::Error> {
    match ArchiveReader::read_path(input) {
        Ok(archive) => {
            archive.repair_recovery_to_path_with_options(output, ArchiveReadOptions::new())
        }
        Err(_) => rars::rar50::repair_inline_recovery_to_path_with_options(
            fs::File::open(input)?,
            output,
            ArchiveReadOptions::new(),
        ),
    }
}

fn verify(tools: &Tools, archive: &Path, work: &Path, link: bool) -> Result<Option<Verdict>> {
    let Some(unrar) = &tools.unrar else {
        return Ok(None);
    };
    let (outcome, _) = write::extract(unrar, archive, None, &work.join("verify"))?;
    let (entries, _) = source::expected(link && cfg!(unix));
    let expected = Outcome {
        ok: true,
        error: None,
        entries,
    };
    Ok(Some(compare(&outcome, &expected).0))
}

pub fn run(tools: &Tools, out: &Path) -> Result<Vec<Row>> {
    let work = fresh_dir(&out.join("repair"))?;
    let tree = work.join("tree");
    source::materialize(&tree)?;
    let mut rows = Vec::new();
    let mut inputs: Vec<(String, PathBuf, bool)> = Vec::new();
    for plan in write::plans()
        .into_iter()
        .filter(|plan| plan.recovery_percent.is_some())
    {
        let paths = write::build(&plan, &tree, &work)?;
        inputs.push((format!("rars {}", plan.id), paths[0].clone(), true));
    }
    let reference = crate::corpus::root().join("corpus/reference/ref-recovery.rar");
    inputs.push(("RAR 7.23 ref-recovery".into(), reference, cfg!(unix)));

    for (name, archive, link) in inputs {
        for (label, fraction, len) in [("within", 0.3, 2048usize), ("beyond", 0.05, usize::MAX / 2)]
        {
            let damaged = work.join(format!("damaged-{label}.rar"));
            let len = if len > 1 << 40 {
                // Two fifths of the archive: more than a 10% record restores.
                fs::metadata(&archive)?.len() as usize * 2 / 5
            } else {
                len
            };
            let description = damage(&archive, &damaged, fraction, len)?;
            let before = sha256_file(&damaged)?;
            let repaired = work.join(format!("repaired-{label}.rar"));
            let _ = fs::remove_file(&repaired);
            let result = rars_repair(&damaged, &repaired);
            let input_unchanged = sha256_file(&damaged)? == before;
            let (repair, verified) = match &result {
                Ok(report) => (
                    format!("{report:?}"),
                    verify(tools, &repaired, &work, link)?,
                ),
                Err(error) => (crate::read::describe(error), None),
            };
            let pass = match label {
                "within" => {
                    verified == Some(Verdict::Agree) || (verified.is_none() && result.is_ok())
                }
                _ => result.is_err() && !repaired.exists(),
            } && input_unchanged;
            println!(
                "{name:<32} {label:<7} rars  {}",
                if pass { "pass" } else { "FAIL" }
            );
            rows.push(Row {
                id: format!("{name}, damage {label} the record's capacity"),
                repaired_by: "rars",
                damage: description.clone(),
                repair,
                verified_by_unrar: verified,
                input_unchanged,
                pass,
            });

            // Official RAR repairing rars' archives shows the record itself
            // is what RAR expects.
            if label == "within"
                && name.starts_with("rars")
                && let Some(rar) = &tools.rar
            {
                let rar_work = fresh_dir(&work.join("rar-repair"))?;
                let copy = rar_work.join("damaged.rar");
                fs::copy(&damaged, &copy)?;
                let run = rar.run(
                    &[
                        OsStr::new("r"),
                        OsStr::new("-y"),
                        OsStr::new("-idq"),
                        copy.as_os_str(),
                    ],
                    Some(&rar_work),
                )?;
                let fixed = fs::read_dir(&rar_work)?
                    .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                    .find(|path| path != &copy && path.extension() == Some(OsStr::new("rar")));
                let verified = match &fixed {
                    Some(fixed) => verify(tools, fixed, &work, link)?,
                    None => None,
                };
                let pass = verified == Some(Verdict::Agree);
                println!(
                    "{name:<32} {label:<7} rar   {}",
                    if pass { "pass" } else { "FAIL" }
                );
                rows.push(Row {
                    id: format!("{name}, damage within the record's capacity"),
                    repaired_by: "official RAR",
                    damage: description,
                    repair: format!("exit {:?}: {}", run.status, run.tail()),
                    verified_by_unrar: verified,
                    input_unchanged: true,
                    pass,
                });
            }
        }
    }
    Ok(rows)
}
