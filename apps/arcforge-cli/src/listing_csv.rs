use std::io::{self, Write};

use arcforge_core::archive::{ArchiveEntry, ArchiveSnapshot, EntryKind, NameState};

use super::Output;

/// The command's result for a CSV that was written to standard output. A
/// reader that stops early, such as `head`, is not a failure.
pub fn output(written: io::Result<()>) -> Output {
    match written {
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => Output {
            code: 1,
            text: format!("arcforge-cli: CSV output failed: {error}\n"),
        },
        _ => Output {
            code: 0,
            text: String::new(),
        },
    }
}

pub fn kind(entry: &ArchiveEntry) -> &'static str {
    match entry.kind {
        EntryKind::File => "file",
        EntryKind::Directory => "directory",
        EntryKind::Symlink => "symlink",
        EntryKind::Special => "special",
    }
}

/// What a filter takes: the entries with the matched folder that brought
/// each in, if one did.
pub fn write_affected<'a>(
    snapshot: &ArchiveSnapshot,
    rows: impl Iterator<Item = (&'a ArchiveEntry, Option<&'a str>)>,
    output: &mut dyn Write,
) -> io::Result<()> {
    let mut output = io::BufWriter::new(output);
    output.write_all(b"entry_id,metadata_revision,kind,size,folder,path,raw_name_hex\r\n")?;
    for (entry, folder) in rows {
        write!(
            output,
            "{},{},{},{},",
            entry.id,
            snapshot.metadata_revision,
            kind(entry),
            optional(entry.recorded_size()),
        )?;
        if let Some(folder) = folder {
            write_quoted(folder, &mut output)?;
        }
        output.write_all(b",")?;
        write_quoted(&entry.name.display, &mut output)?;
        write!(output, ",{}\r\n", entry.raw_name_hex)?;
    }
    output.flush()
}

pub fn write_listing(snapshot: &ArchiveSnapshot, output: &mut dyn Write) -> io::Result<()> {
    output.write_all(
        b"entry_id,metadata_revision,kind,size,compressed_size,name_state,path,raw_name_hex\r\n",
    )?;
    for entry in &snapshot.entries {
        let name_state = match entry.name.state {
            NameState::Resolved => "resolved",
            NameState::Provisional => "provisional",
            NameState::Conflict => "conflict",
            NameState::Invalid => "invalid",
        };
        write!(
            output,
            "{},{},{},{},{},{},",
            entry.id,
            snapshot.metadata_revision,
            kind(entry),
            optional(entry.recorded_size()),
            optional(entry.recorded_packed_size()),
            name_state
        )?;
        write_quoted(&entry.name.display, output)?;
        write!(output, ",{}\r\n", entry.raw_name_hex)?;
    }
    output.flush()
}

/// An unknown value is an empty field, never zero.
fn optional(value: Option<u64>) -> String {
    value.map(|value| value.to_string()).unwrap_or_default()
}

fn write_quoted(value: &str, output: &mut dyn Write) -> io::Result<()> {
    output.write_all(b"\"")?;
    for (index, part) in value.split('"').enumerate() {
        if index > 0 {
            output.write_all(b"\"\"")?;
        }
        output.write_all(part.as_bytes())?;
    }
    output.write_all(b"\"")
}
