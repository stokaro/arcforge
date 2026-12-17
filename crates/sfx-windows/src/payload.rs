//! Where the 7z archive of a self-extracting program is: right after the
//! program's image, and up to the end of the file.

use std::io::{self, Read, Seek, SeekFrom};

use crate::pe::{self, Image, PeError};

/// The first bytes of every 7z archive.
pub const SIGNATURE: [u8; 6] = [b'7', b'z', 0xbc, 0xaf, 0x27, 0x1c];
/// The bytes of a 7z archive's signature header.
pub const SIGNATURE_HEADER: u64 = 32;

/// The archive in a program's file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Payload {
    /// What the program's headers say.
    pub image: Image,
    /// Where the archive starts in the file: where the image ends.
    pub start: u64,
    /// The archive's length, as its signature header gives it.
    pub len: u64,
}

/// Why a program holds no archive this program extracts.
#[derive(Debug)]
pub enum PayloadError {
    /// The file is not a program, or its headers are damaged.
    Program(PeError),
    /// Nothing follows the program's image.
    NoArchive,
    /// The program is signed. A signature covers the bytes before it, so an
    /// archive added after it would break it, and one before it is not where
    /// this program looks.
    Signed,
    /// The bytes after the image are not a 7z archive.
    NotSevenZip,
    /// The archive's signature header is damaged.
    Damaged(&'static str),
    /// Bytes follow the end of the archive.
    Trailing {
        archive_end: u64,
        length: u64,
    },
    Io(io::Error),
}

impl std::fmt::Display for PayloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Program(error) => error.fmt(f),
            Self::NoArchive => f.write_str("this program holds no archive"),
            Self::Signed => f.write_str(
                "this program is signed, and a self-extracting archive cannot carry a signature",
            ),
            Self::NotSevenZip => f.write_str("the data after this program is not a 7z archive"),
            Self::Damaged(reason) => write!(f, "the archive is damaged: {reason}"),
            Self::Trailing {
                archive_end,
                length,
            } => write!(
                f,
                "{} bytes follow the end of the archive at byte {archive_end}",
                length - archive_end
            ),
            Self::Io(error) => write!(f, "the program cannot be read: {error}"),
        }
    }
}

impl std::error::Error for PayloadError {}

impl From<io::Error> for PayloadError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

fn read_at<R: Read + Seek>(file: &mut R, offset: u64, buffer: &mut [u8]) -> io::Result<()> {
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(buffer)
}

/// Find the archive after the program in `file`. The archive starts where
/// the program's image ends and reaches the end of the file exactly; its
/// start header must match its checksum.
pub fn locate<R: Read + Seek>(file: &mut R) -> Result<Payload, PayloadError> {
    let length = file.seek(SeekFrom::End(0))?;
    let mut head = vec![
        0;
        usize::try_from(length)
            .unwrap_or(usize::MAX)
            .min(pe::HEAD_BYTES)
    ];
    read_at(file, 0, &mut head)?;
    let image = pe::parse(&head, length).map_err(PayloadError::Program)?;
    if image.certificate.is_some() {
        return Err(PayloadError::Signed);
    }
    let start = image.end;
    if start == length {
        return Err(PayloadError::NoArchive);
    }
    if length - start < SIGNATURE_HEADER {
        return Err(PayloadError::NotSevenZip);
    }
    let mut header = [0; SIGNATURE_HEADER as usize];
    read_at(file, start, &mut header)?;
    let len = archive_length(&header)?;
    let archive_end = start
        .checked_add(len)
        .ok_or(PayloadError::Damaged("the next header's end overflows"))?;
    if archive_end > length {
        return Err(PayloadError::Damaged(
            "the archive ends past the end of the file",
        ));
    }
    if archive_end < length {
        return Err(PayloadError::Trailing {
            archive_end,
            length,
        });
    }
    Ok(Payload { image, start, len })
}

/// The length of the 7z archive that starts with `header`, its signature
/// header, from its next header's place and size, once the start header
/// matches its checksum.
pub fn archive_length(header: &[u8; SIGNATURE_HEADER as usize]) -> Result<u64, PayloadError> {
    if header[..6] != SIGNATURE {
        return Err(PayloadError::NotSevenZip);
    }
    if header[6] != 0 {
        return Err(PayloadError::Damaged("the major version is not 0"));
    }
    let crc = u32::from_le_bytes(header[8..12].try_into().expect("four bytes"));
    if crc32fast::hash(&header[12..32]) != crc {
        return Err(PayloadError::Damaged(
            "the start header does not match its checksum",
        ));
    }
    let offset = u64::from_le_bytes(header[12..20].try_into().expect("eight bytes"));
    let size = u64::from_le_bytes(header[20..28].try_into().expect("eight bytes"));
    if size == 0 {
        return Err(PayloadError::Damaged("the archive has no header"));
    }
    SIGNATURE_HEADER
        .checked_add(offset)
        .and_then(|end| end.checked_add(size))
        .ok_or(PayloadError::Damaged("the next header's end overflows"))
}

/// A reader of `len` bytes of `inner` from `start`, as if they were a file
/// of their own: the archive's offsets count from its start.
pub struct Window<R> {
    inner: R,
    start: u64,
    len: u64,
    position: u64,
}

impl<R: Seek> Window<R> {
    pub fn new(mut inner: R, start: u64, len: u64) -> io::Result<Self> {
        inner.seek(SeekFrom::Start(start))?;
        Ok(Self {
            inner,
            start,
            len,
            position: 0,
        })
    }
}

impl<R: Read + Seek> Read for Window<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left = self.len.saturating_sub(self.position);
        let take = buffer
            .len()
            .min(usize::try_from(left).unwrap_or(usize::MAX));
        if take == 0 {
            return Ok(0);
        }
        let count = self.inner.read(&mut buffer[..take])?;
        self.position += count as u64;
        Ok(count)
    }
}

impl<R: Seek> Seek for Window<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::End(delta) => self.len.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.position.checked_add_signed(delta),
        }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek before the archive"))?;
        self.inner.seek(SeekFrom::Start(self.start + target))?;
        self.position = target;
        Ok(target)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    /// The signature header of an archive whose next header of `size` bytes
    /// starts `offset` bytes after it.
    pub(crate) fn signature_header(offset: u64, size: u64) -> [u8; 32] {
        let mut header = [0; 32];
        header[..6].copy_from_slice(&SIGNATURE);
        header[7] = 4;
        header[12..20].copy_from_slice(&offset.to_le_bytes());
        header[20..28].copy_from_slice(&size.to_le_bytes());
        let crc = crc32fast::hash(&header[12..32]);
        header[8..12].copy_from_slice(&crc.to_le_bytes());
        header
    }

    fn sfx(archive: &[u8]) -> Vec<u8> {
        let mut bytes = crate::pe::test_program(0x8664, 0x200, b"7z\xbc\xaf\x27\x1c");
        bytes.extend_from_slice(archive);
        bytes
    }

    #[test]
    fn the_archive_starts_where_the_image_ends_and_reaches_the_end_of_the_file() {
        let mut archive = signature_header(10, 5).to_vec();
        archive.extend_from_slice(&[1; 15]);
        let payload = locate(&mut Cursor::new(sfx(&archive))).unwrap();
        assert_eq!((payload.start, payload.len), (0x600, 47));
    }

    #[test]
    fn a_program_without_a_whole_archive_after_it_is_refused() {
        assert!(matches!(
            locate(&mut Cursor::new(sfx(&[]))),
            Err(PayloadError::NoArchive)
        ));
        assert!(matches!(
            locate(&mut Cursor::new(sfx(
                b"PK\x03\x04 and more than thirty-two bytes"
            ))),
            Err(PayloadError::NotSevenZip)
        ));
        let mut archive = signature_header(10, 5).to_vec();
        archive.extend_from_slice(&[1; 15]);
        let mut longer = archive.clone();
        longer.push(0);
        assert!(matches!(
            locate(&mut Cursor::new(sfx(&longer))),
            Err(PayloadError::Trailing { .. })
        ));
        assert!(matches!(
            locate(&mut Cursor::new(sfx(&archive[..40]))),
            Err(PayloadError::Damaged(_))
        ));
        let mut damaged = archive;
        damaged[14] ^= 1;
        assert!(matches!(
            locate(&mut Cursor::new(sfx(&damaged))),
            Err(PayloadError::Damaged(_))
        ));
    }

    #[test]
    fn a_window_reads_and_seeks_within_its_bytes_only() {
        let mut window = Window::new(Cursor::new(b"0123456789".to_vec()), 3, 4).unwrap();
        let mut read = String::new();
        window.read_to_string(&mut read).unwrap();
        assert_eq!(read, "3456");
        assert_eq!(window.seek(SeekFrom::End(-1)).unwrap(), 3);
        let mut byte = [0];
        window.read_exact(&mut byte).unwrap();
        assert_eq!(&byte, b"6");
        assert!(window.seek(SeekFrom::Current(-10)).is_err());
    }
}
