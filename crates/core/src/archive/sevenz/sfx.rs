//! Self-extracting 7z archives for Windows (#120): the program the Windows
//! package carries, `arcforge-sfx.exe`, then a 7z archive it can decode.
//!
//! The program is copied as it is, so it must be bare: a Windows console
//! program for x64 or Arm64, unsigned, with nothing after its image. The
//! archive starts right after it, where the program looks for it.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use arcforge_sfx::pe::{self, Machine};
use sha2::{Digest, Sha256};

use super::super::SelfExtractingReport;
use super::ArchiveError;

/// The program's file name in the Windows package.
pub(in crate::archive) const PROGRAM: &str = "arcforge-sfx.exe";
const X64_PROGRAM: &str = "arcforge-sfx-x64.exe";

/// More than the program will ever be: a larger file is not the program.
const MAX_PROGRAM_BYTES: u64 = 16 << 20;

/// The program, read and checked.
pub(super) struct Program {
    pub(super) bytes: Vec<u8>,
    name: &'static str,
    architecture: &'static str,
}

impl Program {
    pub(super) fn len(&self) -> u64 {
        self.bytes.len() as u64
    }

    pub(super) fn report(&self) -> Box<SelfExtractingReport> {
        Box::new(SelfExtractingReport {
            program: self.name.into(),
            architecture: self.architecture.into(),
            program_bytes: self.len(),
            program_sha256: format!("{:x}", Sha256::digest(&self.bytes)),
            archive_offset: self.len(),
        })
    }
}

#[cfg(test)]
thread_local! {
    /// The program a test creates archives with, on any host.
    static TEST_PROGRAM: std::cell::RefCell<Option<(PathBuf, &'static str)>> = const { std::cell::RefCell::new(None) };
}

/// Create archives with the program at `path` while `run` runs, on this
/// thread.
#[cfg(test)]
pub(in crate::archive) fn with_program<T>(
    path: &Path,
    native: &'static str,
    run: impl FnOnce() -> T,
) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_PROGRAM.with(|program| program.borrow_mut().take());
        }
    }
    TEST_PROGRAM.with(|program| *program.borrow_mut() = Some((path.to_owned(), native)));
    let _reset = Reset;
    run()
}

/// Where the program is: next to the running ArcForge, in its Windows
/// package. Other packages have none.
fn location() -> Result<(PathBuf, &'static str), ArchiveError> {
    #[cfg(test)]
    if let Some(path) = TEST_PROGRAM.with(|program| program.borrow().clone()) {
        return Ok(path);
    }
    if !cfg!(windows) {
        return Err(ArchiveError::Unsupported(
            "self-extracting archives run on Windows, and only ArcForge for Windows carries the program that starts them".into(),
        ));
    }
    let executable = std::env::current_exe().map_err(|error| {
        ArchiveError::Unsupported(format!(
            "ArcForge cannot tell where it is installed, so it cannot find {PROGRAM}: {error}"
        ))
    })?;
    Ok((executable.with_file_name(PROGRAM), std::env::consts::ARCH))
}

/// The program, read from the package and checked: a refusal names what
/// is wrong with it.
pub(super) fn program(x64: bool) -> Result<Program, ArchiveError> {
    let (path, native) = location()?;
    read_program(path, native, x64)
}

fn read_program(native_path: PathBuf, native: &str, x64: bool) -> Result<Program, ArchiveError> {
    let (path, name, expected) = if x64 && native == "aarch64" {
        (
            native_path.with_file_name(X64_PROGRAM),
            X64_PROGRAM,
            "x86_64",
        )
    } else {
        (native_path, PROGRAM, native)
    };
    let refused = |reason: &str| {
        ArchiveError::Unsupported(format!(
            "{name}, the program that starts a self-extracting archive, {reason}; reinstall ArcForge"
        ))
    };
    let mut file = File::open(&path).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => refused(&format!("is missing from {}", parent(&path))),
        _ => refused(&format!("cannot be read: {error}")),
    })?;
    let mut bytes = Vec::new();
    (&mut file)
        .take(MAX_PROGRAM_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| refused(&format!("cannot be read: {error}")))?;
    let architecture = check(&bytes).map_err(refused)?;
    if architecture != expected {
        let cpu = if expected == "aarch64" {
            "Arm64"
        } else {
            "x64"
        };
        return Err(refused(&format!("is not for {cpu} Windows")));
    }
    Ok(Program {
        name,
        bytes,
        architecture,
    })
}

fn parent(path: &Path) -> String {
    path.parent().map_or_else(
        || path.display().to_string(),
        |parent| parent.display().to_string(),
    )
}

/// The program's processor, as a Rust target names it, when `bytes` is a
/// program ArcForge can put an archive after; else what is wrong.
fn check(bytes: &[u8]) -> Result<&'static str, &'static str> {
    let length = bytes.len() as u64;
    if length > MAX_PROGRAM_BYTES {
        return Err("is too large to be the program");
    }
    let head = &bytes[..bytes.len().min(pe::HEAD_BYTES)];
    let image = pe::parse(head, length).map_err(|_| "is not a Windows program")?;
    let architecture = match image.machine {
        Machine::X86_64 => "x86_64",
        Machine::Aarch64 => "aarch64",
        _ => return Err("is not for x64 or Arm64 Windows"),
    };
    if !image.console {
        return Err("is not a console program");
    }
    if image.certificate.is_some() {
        return Err("is signed, and an archive after a signature breaks it");
    }
    if image.end != length {
        return Err("already has data after its image");
    }
    Ok(architecture)
}

/// Why a self-extracting archive cannot have `destination` as its name.
pub(in crate::archive) fn check_destination(destination: &Path) -> Result<(), ArchiveError> {
    if destination
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
    {
        Ok(())
    } else {
        Err(ArchiveError::Unsupported(
            "a self-extracting archive is a program: its name must end in .exe".into(),
        ))
    }
}

/// Check the new file after it is written, as the program will when it
/// runs: it starts with `program`, and the 7z archive is where the
/// program looks for it, of `archive` bytes, with nothing after it.
pub(super) fn verify(
    file: &mut File,
    program: &Program,
    archive: u64,
) -> Result<u64, ArchiveError> {
    let mismatch = |what: &str| {
        ArchiveError::Io(format!(
            "the new self-extracting archive does not match {what}"
        ))
    };
    file.seek(SeekFrom::Start(0))?;
    let mut written = vec![0; program.bytes.len()];
    file.read_exact(&mut written)?;
    if written != program.bytes {
        return Err(mismatch("the program it starts with"));
    }
    let payload = arcforge_sfx::payload::locate(&mut *file)
        .map_err(|error| mismatch(&format!("the program's view of it: {error:?}")))?;
    if payload.start != program.len() || payload.len != archive {
        return Err(mismatch("where the program finds its archive"));
    }
    // The program's own checks of the entries, which a file system that
    // tells case apart, or names Windows rejects, can fail: such an archive
    // would refuse to extract on the PC it is made for.
    // The size of the 7z next header, which that check reads too.
    file.seek(SeekFrom::Start(payload.start + 20))?;
    let mut size = [0; 8];
    file.read_exact(&mut size)?;
    let next_header = u64::from_le_bytes(size);
    file.seek(SeekFrom::Start(0))?;
    if let Err(failure) = arcforge_sfx::Archive::open(&mut *file) {
        return Err(ArchiveError::Unsupported(format!(
            "the self-extracting program would refuse this archive on Windows: {}",
            failure.message()
        )));
    }
    // The program, the start of its image and the 7z start header, each
    // read again by the program's check, and the next header it parses.
    let head = (pe::HEAD_BYTES as u64).min(program.len());
    Ok(program.len() + 2 * (head + 32) + 8 + next_header)
}

/// Whether the program decodes every coder of every block of `archive`.
pub(super) fn decodes(archive: &sevenz_rust2::Archive) -> bool {
    archive.blocks.iter().all(|block| {
        block
            .coders
            .iter()
            .all(|coder| arcforge_sfx::decodes(coder.encoder_method_id()))
    })
}

/// A writer that puts the archive `base` bytes into the file, after the
/// program: the 7z writer seeks to its own offsets, from the archive's
/// start.
pub(super) struct Offset<W> {
    inner: W,
    base: u64,
}

impl<W> Offset<W> {
    pub(super) fn new(inner: W, base: u64) -> Self {
        Self { inner, base }
    }

    pub(super) fn into_inner(self) -> W {
        self.inner
    }
}

impl<W: Write> Write for Offset<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.inner.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl<W: Seek> Seek for Offset<W> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let position = match position {
            SeekFrom::Start(at) => SeekFrom::Start(self.base.checked_add(at).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "the archive offset overflows")
            })?),
            relative => relative,
        };
        self.inner
            .seek(position)?
            .checked_sub(self.base)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "a seek before the archive"))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn only_a_bare_unsigned_console_program_for_x64_or_arm64_is_taken() {
        let program = pe::test_program(0x8664, 0x200, b"code");
        assert_eq!(check(&program), Ok("x86_64"));
        assert_eq!(
            check(&pe::test_program(0xaa64, 0x200, b"code")),
            Ok("aarch64")
        );
        assert_eq!(
            check(&pe::test_program(0x014c, 0x200, b"code")),
            Err("is not for x64 or Arm64 Windows")
        );
        let mut overlay = program.clone();
        overlay.push(0);
        assert_eq!(check(&overlay), Err("already has data after its image"));
        assert_eq!(check(b"MZ not a program"), Err("is not a Windows program"));
    }

    /// The planner already refuses names Windows rejects and joins names
    /// as case folding does, so this check is the second line: an archive
    /// whose entries the program refuses, here two names that are one file
    /// on Windows, fails with the program's reason.
    #[test]
    fn an_archive_whose_entries_the_program_refuses_fails_the_check() {
        struct Remove(PathBuf);
        impl Drop for Remove {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let path = Remove(
            std::env::temp_dir().join(format!("arcforge-sfx-check-{}.exe", std::process::id())),
        );
        let program = Program {
            name: PROGRAM,
            bytes: pe::test_program(0x8664, 0x600, b"stub"),
            architecture: "x86_64",
        };
        let mut file = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path.0)
            .unwrap();
        file.write_all(&program.bytes).unwrap();
        let mut writer =
            sevenz_rust2::ArchiveWriter::new(Offset::new(file, program.len())).unwrap();
        writer.set_content_methods(vec![sevenz_rust2::EncoderConfiguration::new(
            sevenz_rust2::EncoderMethod::COPY,
        )]);
        for (name, data) in [
            ("Makefile", b"all:\n".as_slice()),
            ("makefile", b"clean:\n"),
        ] {
            writer
                .push_archive_entry(sevenz_rust2::ArchiveEntry::new_file(name), Some(data))
                .unwrap();
        }
        let mut file = writer.finish().unwrap().into_inner();
        let archive = file.metadata().unwrap().len() - program.len();
        match verify(&mut file, &program, archive) {
            Err(ArchiveError::Unsupported(reason)) => {
                assert!(reason.contains("would refuse"), "{reason}");
                assert!(reason.contains("akefile"), "{reason}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_offset_writer_keeps_the_archive_offsets_after_the_program() {
        let mut inner = Cursor::new(b"PROGRAM".to_vec());
        inner.seek(SeekFrom::End(0)).unwrap();
        let mut writer = Offset::new(inner, 7);
        assert_eq!(writer.stream_position().unwrap(), 0);
        writer.seek(SeekFrom::Start(4)).unwrap();
        writer.write_all(b"data").unwrap();
        assert_eq!(writer.stream_position().unwrap(), 8);
        writer.seek(SeekFrom::Start(0)).unwrap();
        writer.write_all(b"head").unwrap();
        let bytes = writer.into_inner().into_inner();
        assert_eq!(bytes, b"PROGRAMheaddata");
        let mut before = Offset::new(Cursor::new(vec![0; 8]), 4);
        assert!(before.seek(SeekFrom::Current(-6)).is_err());
    }
}
