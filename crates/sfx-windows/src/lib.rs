//! The program at the start of a self-extracting 7z archive that ArcForge
//! creates for Windows (#120).
//!
//! The archive follows the program's image in its file, where Windows does
//! not load it. The program finds it there from its own PE headers, checks
//! every entry before it writes anything, and extracts regular files and
//! folders into a new folder, checking each file's size and checksum as it
//! writes it. It does nothing else: it starts no file it extracts, runs no
//! command an archive names and changes no setting.
//!
//! The logic is portable and tested on every host; ArcForge ships the
//! program only in its Windows packages. `arcforge-core` uses [`pe`] and
//! [`payload`] to put an archive where the program looks for it, and checks
//! the result with them.

pub mod archive;
pub mod command;
pub mod names;
pub mod payload;
pub mod pe;

use std::fs::File;
use std::io::Write;
use std::path::Path;

pub use archive::{Archive, Failure, Summary};
use command::Action;

/// The licenses of this program and of the code it includes, which travel
/// with every self-extracting archive.
pub const LICENSES: &str = include_str!("../LICENSES.txt");

/// The 7z methods this program decodes: storing, LZMA and LZMA2, and the
/// filters that come with them. It is built without the other codecs and
/// without AES, so an archive for it uses only these.
pub const METHODS: [sevenz_rust2::EncoderMethod; 12] = {
    use sevenz_rust2::EncoderMethod as Method;
    [
        Method::COPY,
        Method::LZMA,
        Method::LZMA2,
        Method::BCJ_X86_FILTER,
        Method::BCJ_PPC_FILTER,
        Method::BCJ_IA64_FILTER,
        Method::BCJ_ARM_FILTER,
        Method::BCJ_ARM64_FILTER,
        Method::BCJ_ARM_THUMB_FILTER,
        Method::BCJ_SPARC_FILTER,
        Method::BCJ_RISCV_FILTER,
        Method::DELTA_FILTER,
    ]
};

/// Whether this program decodes the 7z method with the ID `id`.
pub fn decodes(id: &[u8]) -> bool {
    METHODS.iter().any(|method| method.id() == id)
}

/// Run `action` on the archive after `program`, the path of this program,
/// whose name without its extension is `stem`. Results go to `out`. The
/// exit code is the result: 0 when the run succeeds, else the failure's.
pub fn run(
    program: &Path,
    stem: &str,
    action: &Action,
    out: &mut dyn Write,
) -> Result<Summary, Failure> {
    let file = File::open(program)
        .map_err(|error| Failure::Archive(format!("this program cannot be read: {error}")))?;
    let mut archive = Archive::open(file)?;
    let output = |error: std::io::Error| Failure::Output(error.to_string());
    match action {
        Action::List => {
            let summary = archive.list(out)?;
            writeln!(
                out,
                "{} files, {} folders, {} bytes",
                archive::grouped(summary.files),
                archive::grouped(summary.folders),
                archive::grouped(summary.bytes)
            )
            .map_err(output)?;
            Ok(summary)
        }
        Action::Test => {
            let summary = archive.test()?;
            writeln!(
                out,
                "Tested {} files, {} bytes: every file matches its checksum.",
                archive::grouped(summary.files),
                archive::grouped(summary.bytes)
            )
            .map_err(output)?;
            Ok(summary)
        }
        Action::Extract { parent } => {
            let beside = program.parent().unwrap_or(Path::new("."));
            let parent = parent.as_deref().unwrap_or(beside);
            let summary = archive.extract(parent, archive::folder_name(stem))?;
            writeln!(
                out,
                "Extracted {} files and {} folders, {} bytes, into {}",
                archive::grouped(summary.files),
                archive::grouped(summary.folders),
                archive::grouped(summary.bytes),
                summary.folder.as_deref().unwrap_or(parent).display()
            )
            .map_err(output)?;
            Ok(summary)
        }
    }
}
