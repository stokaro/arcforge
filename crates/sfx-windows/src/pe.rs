//! The parts of a Windows program's PE headers that say where its image
//! ends in its file. Windows maps the headers and the raw data of each
//! section; the bytes after the last of them, the overlay, are not part of
//! the program, and a self-extracting archive keeps its archive there.

/// The most bytes of a program's start that hold its headers and section
/// table. A program whose table reaches past them is refused.
pub const HEAD_BYTES: usize = 64 * 1024;

const IMAGE_FILE_MACHINE_I386: u16 = 0x014c;
const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
const IMAGE_FILE_MACHINE_ARM64: u16 = 0xaa64;
const PE32: u16 = 0x10b;
const PE32_PLUS: u16 = 0x20b;
const IMAGE_SUBSYSTEM_WINDOWS_CUI: u16 = 3;
/// The index of the certificate table among the data directories.
const CERTIFICATE_TABLE: usize = 4;

/// The processor a program is built for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Machine {
    X86,
    X86_64,
    Aarch64,
    Other(u16),
}

impl Machine {
    fn from_field(field: u16) -> Self {
        match field {
            IMAGE_FILE_MACHINE_I386 => Self::X86,
            IMAGE_FILE_MACHINE_AMD64 => Self::X86_64,
            IMAGE_FILE_MACHINE_ARM64 => Self::Aarch64,
            other => Self::Other(other),
        }
    }

    /// The architecture as Rust names it, as in a target triple.
    pub fn name(self) -> &'static str {
        match self {
            Self::X86 => "x86",
            Self::X86_64 => "x86_64",
            Self::Aarch64 => "aarch64",
            Self::Other(_) => "unknown",
        }
    }
}

/// What the headers of a program say about its file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Image {
    pub machine: Machine,
    /// Where the program's image ends in its file: after its headers and
    /// the raw data of every section.
    pub end: u64,
    /// The certificate table's offset and size in the file, when the
    /// program is signed.
    pub certificate: Option<(u64, u64)>,
    /// The program runs in a console window.
    pub console: bool,
}

/// Why the start of a file is not a program whose image can be told.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeError {
    /// The file does not start as a Windows program does.
    NotAProgram,
    /// The headers are there, but a field is out of range.
    Damaged(&'static str),
}

impl std::fmt::Display for PeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAProgram => f.write_str("the file is not a Windows program"),
            Self::Damaged(field) => write!(f, "the program's headers are damaged: {field}"),
        }
    }
}

impl std::error::Error for PeError {}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Read the headers in `head`, the first bytes of a file of `length`
/// bytes. `head` holds the whole file or at least [`HEAD_BYTES`] of it.
pub fn parse(head: &[u8], length: u64) -> Result<Image, PeError> {
    if !head.starts_with(b"MZ") {
        return Err(PeError::NotAProgram);
    }
    let header = u32_at(head, 0x3c).ok_or(PeError::NotAProgram)? as usize;
    if head.get(header..header + 4) != Some(&b"PE\0\0"[..]) {
        return Err(PeError::NotAProgram);
    }
    let missing = PeError::Damaged("the headers end before their fields");
    let coff = header + 4;
    let machine = Machine::from_field(u16_at(head, coff).ok_or(missing)?);
    let sections = usize::from(u16_at(head, coff + 2).ok_or(missing)?);
    let optional_size = usize::from(u16_at(head, coff + 16).ok_or(missing)?);
    let optional = coff + 20;
    let (directories, count_at) = match u16_at(head, optional).ok_or(missing)? {
        PE32 => (optional + 96, optional + 92),
        PE32_PLUS => (optional + 112, optional + 108),
        _ => return Err(PeError::Damaged("the optional header has no known magic")),
    };
    let headers_end = u64::from(u32_at(head, optional + 60).ok_or(missing)?);
    let console = u16_at(head, optional + 68).ok_or(missing)? == IMAGE_SUBSYSTEM_WINDOWS_CUI;
    let count = u32_at(head, count_at).ok_or(missing)? as usize;
    if directories + 8 * count.min(16) > optional + optional_size {
        return Err(PeError::Damaged(
            "the data directories reach past the optional header",
        ));
    }
    let certificate = if count > CERTIFICATE_TABLE {
        let at = directories + 8 * CERTIFICATE_TABLE;
        let offset = u64::from(u32_at(head, at).ok_or(missing)?);
        let size = u64::from(u32_at(head, at + 4).ok_or(missing)?);
        (size != 0).then_some((offset, size))
    } else {
        None
    };
    let table = optional + optional_size;
    let table_end = table + 40 * sections;
    if table_end > head.len() || table_end as u64 > headers_end {
        return Err(PeError::Damaged(
            "the section table reaches past the program's headers",
        ));
    }
    let mut end = headers_end;
    for index in 0..sections {
        let section = table + 40 * index;
        let size = u64::from(u32_at(head, section + 16).ok_or(missing)?);
        let offset = u64::from(u32_at(head, section + 20).ok_or(missing)?);
        if size != 0 {
            end = end.max(offset + size);
        }
    }
    if end > length {
        return Err(PeError::Damaged(
            "a section reaches past the end of the file",
        ));
    }
    if let Some((offset, size)) = certificate
        && (offset < end || offset + size > length)
    {
        return Err(PeError::Damaged(
            "the certificate table is not between the image and the end of the file",
        ));
    }
    Ok(Image {
        machine,
        end,
        certificate,
        console,
    })
}

/// A small program for tests: the headers of a 64-bit console program for
/// `machine` with one section of `section` raw bytes, filled with `fill`.
/// Its image ends at `0x400 + section`, rounded up to 0x200.
#[doc(hidden)]
pub fn test_program(machine: u16, section: usize, fill: &[u8]) -> Vec<u8> {
    let raw = section.div_ceil(0x200) * 0x200;
    let mut bytes = vec![0; 0x400 + raw];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[0x3c..0x40].copy_from_slice(&0x80_u32.to_le_bytes());
    bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
    let coff = 0x84;
    bytes[coff..coff + 2].copy_from_slice(&machine.to_le_bytes());
    bytes[coff + 2..coff + 4].copy_from_slice(&1_u16.to_le_bytes());
    bytes[coff + 16..coff + 18].copy_from_slice(&0xf0_u16.to_le_bytes());
    let optional = coff + 20;
    bytes[optional..optional + 2].copy_from_slice(&PE32_PLUS.to_le_bytes());
    bytes[optional + 60..optional + 64].copy_from_slice(&0x400_u32.to_le_bytes());
    bytes[optional + 68..optional + 70].copy_from_slice(&IMAGE_SUBSYSTEM_WINDOWS_CUI.to_le_bytes());
    bytes[optional + 108..optional + 112].copy_from_slice(&16_u32.to_le_bytes());
    let section_header = optional + 0xf0;
    bytes[section_header..section_header + 5].copy_from_slice(b".text");
    bytes[section_header + 16..section_header + 20].copy_from_slice(&(raw as u32).to_le_bytes());
    bytes[section_header + 20..section_header + 24].copy_from_slice(&0x400_u32.to_le_bytes());
    for (index, byte) in bytes[0x400..0x400 + section].iter_mut().enumerate() {
        *byte = fill.get(index % fill.len().max(1)).copied().unwrap_or(0x90);
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_image_ends_after_the_raw_data_of_its_last_section() {
        let program = test_program(IMAGE_FILE_MACHINE_AMD64, 0x300, b"\x90");
        let image = parse(&program, program.len() as u64).unwrap();
        assert_eq!(image.end, 0x800);
        assert_eq!(image.machine, Machine::X86_64);
        assert!(image.console);
        assert_eq!(image.certificate, None);
        // Bytes after the image do not move its end.
        let mut longer = program.clone();
        longer.extend_from_slice(b"overlay");
        assert_eq!(parse(&longer, longer.len() as u64).unwrap().end, 0x800);
    }

    #[test]
    fn a_signed_program_reports_its_certificate_table() {
        let mut program = test_program(IMAGE_FILE_MACHINE_ARM64, 0x200, b"\x90");
        let directory = 0x84 + 20 + 112 + 8 * CERTIFICATE_TABLE;
        program[directory..directory + 4].copy_from_slice(&0x600_u32.to_le_bytes());
        program[directory + 4..directory + 8].copy_from_slice(&0x10_u32.to_le_bytes());
        program.extend_from_slice(&[0; 0x10]);
        let image = parse(&program, program.len() as u64).unwrap();
        assert_eq!(image.machine, Machine::Aarch64);
        assert_eq!(image.certificate, Some((0x600, 0x10)));
    }

    #[test]
    fn other_files_and_damaged_headers_are_refused() {
        assert_eq!(parse(b"7z\xbc\xaf\x27\x1c", 6), Err(PeError::NotAProgram));
        assert_eq!(parse(b"MZ", 2), Err(PeError::NotAProgram));
        let program = test_program(IMAGE_FILE_MACHINE_AMD64, 0x200, b"\x90");
        // The section's data reaches past the end of a shorter file.
        assert!(matches!(
            parse(&program[..0x500], 0x500),
            Err(PeError::Damaged(_))
        ));
        let mut wide = program.clone();
        wide[0x86..0x88].copy_from_slice(&2000_u16.to_le_bytes());
        assert!(matches!(
            parse(&wide, wide.len() as u64),
            Err(PeError::Damaged(_))
        ));
        let mut unknown = program;
        unknown[0x98..0x9a].copy_from_slice(&0x107_u16.to_le_bytes());
        assert!(matches!(
            parse(&unknown, unknown.len() as u64),
            Err(PeError::Damaged(_))
        ));
    }
}
