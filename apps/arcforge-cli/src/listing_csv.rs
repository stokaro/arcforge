use std::io::{self, Write};

use arcforge_core::archive::{ArchiveSnapshot, EntryKind, NameState};

pub fn write_listing(snapshot: &ArchiveSnapshot, output: &mut dyn Write) -> io::Result<()> {
    output.write_all(
        b"entry_id,metadata_revision,kind,size,compressed_size,name_state,path,raw_name_hex\r\n",
    )?;
    for entry in &snapshot.entries {
        let kind = match entry.kind {
            EntryKind::File => "file",
            EntryKind::Directory => "directory",
            EntryKind::Symlink => "symlink",
            EntryKind::Special => "special",
        };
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
            kind,
            entry.size,
            entry.compressed_size,
            name_state
        )?;
        write_quoted(&entry.name.display, output)?;
        write!(output, ",{}\r\n", entry.raw_name_hex)?;
    }
    output.flush()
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
