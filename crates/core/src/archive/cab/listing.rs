//! The entries of a cabinet set, and what Info says about the set and each
//! file.

use std::collections::HashMap;

use super::super::derived::dos_time;
use super::super::tar::part;
use super::super::{
    ArchiveEntry, ArchiveError, CancellationToken, EntryFacts, EntryId, EntryKind, FilenamePolicy,
    FormatDetail, ModifiedTime, NameProvenance, OpenPhase, OpenProgress, OpenProgressSink,
};
use super::format::{Method, NAME_IS_UTF8, attribute_names};
use super::set::{CabinetSet, SetFile};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The entries of `set`, with names read by `policy`.
pub(super) fn entries(
    set: &CabinetSet,
    policy: &FilenamePolicy,
    (cancel, progress): (&CancellationToken, &OpenProgressSink),
) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    let total = set.files.len() as u64;
    let mut seen: HashMap<String, EntryId> = HashMap::new();
    let mut entries = Vec::with_capacity(set.files.len());
    for (index, file) in set.files.iter().enumerate() {
        if index % 1024 == 0 {
            cancel.check()?;
            progress.report(OpenProgress::entries(
                OpenPhase::Listing,
                index as u64,
                Some(total),
            ));
        }
        let id = index as EntryId;
        let mut entry = entry(set, file, id, policy);
        match seen.get(&entry.name.display) {
            Some(earlier) => entry.warnings.push(format!(
                "The name also occurs at entry {earlier}. Neither replaces the other: extracting both to one folder is refused, so extract them one at a time."
            )),
            None => {
                seen.insert(entry.name.display.clone(), id);
            }
        }
        entries.push(entry);
    }
    cancel.check()?;
    progress.finish(OpenProgress::entries(
        OpenPhase::Listing,
        total,
        Some(total),
    ));
    Ok(entries)
}

fn entry(set: &CabinetSet, file: &SetFile, id: EntryId, policy: &FilenamePolicy) -> ArchiveEntry {
    let record = &file.record;
    let mut name = part::resolve(
        &record.name,
        record.attributes & NAME_IS_UTF8 != 0,
        policy.choice_for(id),
    );
    // Cabinets separate folders with `\`, as Windows does.
    if name.provenance != NameProvenance::EscapedBytes {
        name.display = name.display.replace('\\', "/");
    }
    let folder = &set.folders[file.folder];
    let (dos_seconds, modified) = dos_time(record.date, record.time);
    let size = u64::from(record.size);
    let packed = (folder.method == Method::Stored).then_some(size);
    let mut warnings = Vec::new();
    if let Some(problem) = &file.problem {
        warnings.push(format!("The file cannot be read: {problem}."));
    }
    ArchiveEntry {
        id,
        raw_name_hex: hex(&record.name),
        raw_extra_hex: String::new(),
        raw_comment_hex: String::new(),
        flags: 0,
        raw_local_name_hex: hex(&record.name),
        raw_local_extra_hex: String::new(),
        local_flags: 0,
        compressed_size: packed.unwrap_or(0),
        size,
        compression_method: 0,
        crc32: 0,
        kind: EntryKind::File,
        unix_mode: None,
        posix_permissions: None,
        is_directory: false,
        encrypted: false,
        local_header_offset: record.at,
        modified,
        modified_time: ModifiedTime {
            utc_seconds: None,
            dos_seconds,
        },
        warnings,
        container: EntryFacts {
            size: Some(size),
            packed_size: packed,
            checksums: Vec::new(),
            codec: folder.method.codec().map(Into::into),
        },
        link: None,
        name,
    }
}

/// The cabinets a file's data is stored in, by name, in order.
fn cabinets_of(set: &CabinetSet, file: &SetFile) -> Vec<String> {
    let folder = &set.folders[file.folder];
    let start = u64::from(file.record.offset);
    let end = file.end();
    let first = folder
        .blocks
        .partition_point(|block| block.start + u64::from(block.size) <= start);
    let mut names: Vec<String> = Vec::new();
    for block in folder.blocks[first..]
        .iter()
        .take_while(|block| block.start < end.max(start + 1))
    {
        for piece in &folder.pieces[block.first..block.first + block.count] {
            let name = set.cabinets[piece.cabinet].name();
            if names.last().is_none_or(|last| last != name) {
                names.push(name.to_owned());
            }
        }
    }
    names
}

/// What Info shows for a file.
pub(super) fn file_details(set: &CabinetSet, file: &SetFile) -> Vec<FormatDetail> {
    let record = &file.record;
    let folder = &set.folders[file.folder];
    let mut details = vec![
        FormatDetail::new(
            "Folder",
            format!(
                "{} of {}, {}",
                file.folder + 1,
                set.folders.len(),
                folder.method.label()
            ),
        ),
        FormatDetail::new("Offset in folder", record.offset.to_string()),
        FormatDetail::new("Attributes", attribute_names(record.attributes)),
        FormatDetail::new(
            "Name encoding",
            if record.attributes & NAME_IS_UTF8 != 0 {
                "UTF-8, as the file's attributes say".into()
            } else {
                "Not recorded: the name is read with the archive's name encoding".into()
            },
        ),
    ];
    if set.cabinets.len() > 1 {
        details.insert(
            0,
            FormatDetail::new("Listed in", set.cabinets[file.cabinet].name().to_owned()),
        );
        let stored = cabinets_of(set, file);
        if !stored.is_empty() {
            details.insert(1, FormatDetail::new("Stored in", stored.join(", ")));
        }
    }
    if let Some(problem) = &file.problem {
        details.push(FormatDetail::new("Cannot be read", problem.clone()));
    }
    details
}
