//! Native Finder selections for the Mac creation report.

use super::{CreateReport, CreationPlan, Order, Path, PathBuf};
use arcforge_core::archive::CreateOptions;
use std::collections::BTreeMap;

pub(super) fn all_parts(report: &CreateReport, path: &Path) -> Vec<PathBuf> {
    let mut files = if report.volumes.is_empty() {
        vec![path.to_owned()]
    } else {
        report.volumes.clone()
    };
    files.extend_from_slice(&report.recovery_volumes);
    files
}

/// Match by the planned opening file, never by position. The writer may
/// skip an unavailable input and still save the archives that follow it.
/// A report's display string is never converted back to a native path.
pub(super) fn saved_files(
    order: Option<&Order>,
    reports: Vec<CreateReport>,
    mut reveal: bool,
    stopped: bool,
) -> (Vec<String>, Vec<PathBuf>) {
    let mut planned = BTreeMap::new();
    if let Some(order) = order
        && let CreationPlan::Separate(batch) = &order.inputs
    {
        for archive in batch.archives() {
            let Some(name) = &archive.filename else {
                continue;
            };
            let destination = order.folder().join(name);
            let opening = opening_file(&order.options, &destination);
            let source = archive
                .inputs
                .preview()
                .items
                .iter()
                .find_map(|item| item.source.as_deref());
            planned.insert(opening.display().to_string(), (destination, source));
        }
    }
    let mut rows = Vec::new();
    let mut files = Vec::new();
    let mut matched = true;
    for report in reports {
        let planned_file = planned.remove(&report.destination);
        if let (Some((destination, _)), Some(order)) = (&planned_file, order) {
            reveal &= matches_output(&order.options, destination, &report);
        }
        if report.volumes.is_empty() {
            rows.push(report.destination);
        } else {
            rows.extend(report.volumes.iter().map(|file| file.display().to_string()));
        }
        rows.extend(
            report
                .recovery_volumes
                .iter()
                .map(|file| file.display().to_string()),
        );
        let Some((destination, _)) = planned_file else {
            matched = false;
            continue;
        };
        if report.volumes.is_empty() {
            files.push(destination);
        }
        files.extend(report.volumes);
    }
    if stopped && matched {
        for (_, source) in planned.values() {
            if let Some(source) = source {
                rows.push(format!("Not saved · {}", source.display()));
            }
        }
    }
    if !reveal || !matched {
        files.clear();
    }
    (rows, files)
}

// For ZIP batches the last native part opens the set. For numbered
// batches the first part does. Both are part 1 in a one-part set.
fn opening_file(options: &CreateOptions, destination: &Path) -> PathBuf {
    options
        .volume_name(destination, 1, 1)
        .unwrap_or_else(|| destination.to_owned())
}

pub(crate) fn matches_output(
    options: &CreateOptions,
    destination: &Path,
    report: &CreateReport,
) -> bool {
    if !report.recovery_volumes.is_empty()
        || options.volumes().is_some() == report.volumes.is_empty()
        || opening_file(options, destination).to_string_lossy() != report.destination
    {
        return false;
    }
    let total = report.volumes.len() as u64;
    report
        .volumes
        .iter()
        .zip(1..)
        .all(|(file, index)| options.volume_name(destination, index, total).as_ref() == Some(file))
}
