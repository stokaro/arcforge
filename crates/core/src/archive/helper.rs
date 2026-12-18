//! Archive formats read through a separate program (#76).
//!
//! The first and only backend is libarchive's `bsdtar`, for LHA and LZH
//! archives, which ArcForge does not read itself. The program never writes
//! a file and never sees a name on its command line: it reads the archive
//! on its standard input and writes the same members as a PAX TAR to its
//! standard output. ArcForge copies that TAR into a private file of the
//! source layer, under the open's limits, and reads the copy with its own
//! TAR reader, so listing, previews, hashes and extraction, with its
//! placement rules, are ArcForge's.
//!
//! libarchive checks an LHA member's CRC-16 when it extracts the member,
//! not when it copies the member into another archive, where damaged data
//! passes without an error. A second run therefore extracts every file to
//! standard output, where a failed check ends it with an error, and the
//! SHA-256 of that output must equal the SHA-256 of the files' data in the
//! TAR. A damaged archive does not open.
//!
//! docs/decisions/archive-helpers.md records why libarchive and not
//! 7-Zip, and the limits of what the program is trusted with.

mod lha;
mod program;
mod run;
pub(crate) mod tar_data;
#[cfg(test)]
mod tests;

use std::ffi::OsStr;
use std::io::{Read, Write};
use std::time::Instant;

use sha2::{Digest, Sha256};

pub(crate) use lha::HelperProvider;

/// What ArcForge reads itself from an LHA archive's member headers, to
/// show beside what the TAR copy carries: the method and compressed size
/// of each member, and the archive's facts for Info.
pub(crate) struct LhaFacts {
    members: Option<Vec<lha::Member>>,
    pub details: Vec<super::FormatDetail>,
}

impl LhaFacts {
    /// Read the headers of `archive`, `length` bytes long, which has at
    /// most `most` members, and describe how `program` read it.
    pub(crate) fn read(
        archive: &mut (impl Read + std::io::Seek),
        length: u64,
        most: usize,
        program: &Program,
    ) -> Self {
        let members = lha::members(archive, length, most);
        let mut details = vec![super::FormatDetail::new(
            "Read with",
            format!(
                "libarchive {}, through {}",
                program.libarchive,
                program.path.display()
            ),
        )];
        if let Some(members) = &members {
            let mut levels: Vec<u8> = members.iter().map(|member| member.level).collect();
            levels.sort_unstable();
            levels.dedup();
            let levels: Vec<String> = levels.iter().map(u8::to_string).collect();
            details.push(super::FormatDetail::new("Header levels", levels.join(", ")));
            let mut methods: Vec<&str> = members
                .iter()
                .filter_map(|member| member.codec.as_deref())
                .collect();
            methods.sort_unstable();
            methods.dedup();
            if !methods.is_empty() {
                let methods: Vec<String> =
                    methods.iter().map(|method| format!("-{method}-")).collect();
                details.push(super::FormatDetail::new("Methods", methods.join(", ")));
            }
        }
        details.push(super::FormatDetail::new(
            "Checked",
            "Every member's CRC-16, by libarchive when the archive opened".into(),
        ));
        Self { members, details }
    }

    /// Give each listed entry the method and the compressed size its member
    /// header records, when the headers match the listing one for one.
    /// Otherwise the entries keep no method and no packed size: the TAR
    /// copy's own say nothing about the archive.
    pub(crate) fn describe(&self, entries: &mut [super::ArchiveEntry]) {
        let matched = self
            .members
            .as_ref()
            .filter(|members| members.len() == entries.len());
        for (index, entry) in entries.iter_mut().enumerate() {
            let member = matched.map(|members| &members[index]);
            entry.container.codec = member.and_then(|member| member.codec.clone());
            entry.container.packed_size = member.map(|member| member.packed);
            entry.compressed_size = member.map_or(0, |member| member.packed);
        }
    }
}
pub use program::{PROGRAM_VARIABLE, Program};
pub(crate) use program::{known_missing_reason, missing_reason, program};
pub(crate) use run::Input;
use run::{Budget, Ended, run};
use tar_data::{Listed, TarData};

use super::{ArchiveError, CancellationToken};

/// The provider ID of the formats read through libarchive.
pub(crate) const PROVIDER: &str = "libarchive-helper";

/// Read an archive from standard input and write its members as a PAX TAR
/// to standard output. No file name and no option comes from the archive.
/// `-P` keeps every name as the archive has it, with a leading `/` or a
/// `..`: the copy lists what the archive holds, and the shared extraction
/// policy, not the program, decides what may be written.
pub(crate) const CONVERT_ARGUMENTS: [&str; 7] = ["-c", "-P", "-f", "-", "--format", "pax", "@-"];
/// Read an archive from standard input and extract every file's data to
/// standard output, checking the format's own checks. Nothing is written
/// to disk; `-P` keeps the names as the conversion does.
pub(crate) const VERIFY_ARGUMENTS: [&str; 5] = ["-x", "-O", "-P", "-f", "-"];

/// When a run must end, and who can cancel it.
pub(crate) struct Limits<'a> {
    pub cancel: &'a CancellationToken,
    pub deadline: Option<Instant>,
    pub time_limit: &'a str,
}

/// Convert the archive `input` gives into a TAR written to `copy`, then
/// extract it again and compare. `input` is called once for each run and
/// must give the archive from its start each time.
pub(crate) fn copy_checked<R: Read>(
    program: &Program,
    mut input: impl FnMut() -> Result<Input<R>, ArchiveError>,
    copy: &mut dyn Write,
    limits: &Limits<'_>,
) -> Result<Listed, ArchiveError> {
    let budget = |max_output, output_limit| Budget {
        cancel: limits.cancel,
        deadline: limits.deadline,
        time_limit: limits.time_limit,
        max_input: u64::MAX,
        input_limit: "helper input",
        max_output,
        output_limit,
    };
    let mut data = TarData::new(copy);
    let ended = run(
        &program.path,
        &CONVERT_ARGUMENTS.map(OsStr::new),
        input()?,
        &mut data,
        &budget(u64::MAX, "helper output"),
    )?;
    succeeded(&ended)?;
    let (_, listed) = data.finish()?;
    let mut extracted = Hashing::default();
    let ended = run(
        &program.path,
        &VERIFY_ARGUMENTS.map(OsStr::new),
        input()?,
        &mut extracted,
        // More than the copy's files hold is already a difference.
        &budget(listed.data.saturating_add(1), "checked helper output"),
    )
    .map_err(|error| match error {
        ArchiveError::LimitExceeded(limit) if limit == "checked helper output" => differs(),
        other => other,
    })?;
    succeeded(&ended)?;
    if extracted.length != listed.data || extracted.digest.finalize()[..] != listed.digest[..] {
        return Err(differs());
    }
    Ok(listed)
}

fn differs() -> ArchiveError {
    ArchiveError::InvalidArchive(
        "libarchive extracted other data than it listed; the archive is read only when both agree"
            .into(),
    )
}

/// How `tar.exe` of libarchive 3.8.9 ends when it copies an entry whose name
/// the system code page cannot hold: libarchive gives no name for it, and
/// `tar.exe` uses it without a check. No option or variable avoids that.
const ACCESS_VIOLATION: i32 = 0xC000_0005_u32.cast_signed();

/// A run that ended with status 0 and reported nothing but names it could
/// not translate, which it keeps as their bytes.
fn succeeded(ended: &Ended) -> Result<(), ArchiveError> {
    let reported: Vec<&str> = ended
        .errors
        .lines()
        .map(|line| line.strip_prefix("bsdtar: ").unwrap_or(line).trim())
        .filter(|line| !line.is_empty() && !untranslated_name(line))
        .collect();
    if ended.status.success() && reported.is_empty() {
        return Ok(());
    }
    if cfg!(windows) && ended.status.code() == Some(ACCESS_VIOLATION) {
        return Err(ArchiveError::Unsupported(
            "Windows' tar.exe stopped while reading this archive, as it does when a file name \
             has characters outside this system's code page, such as a Japanese name on an \
             English system."
                .into(),
        ));
    }
    let reason = reported
        .iter()
        .find(|line| !line.starts_with("Error exit delayed"))
        .copied()
        .unwrap_or("no reason given");
    // A method libarchive does not decode is not damage.
    if reason.contains("Unsupported") {
        return Err(ArchiveError::Unsupported(format!(
            "libarchive does not read a member of this archive: {reason}"
        )));
    }
    Err(ArchiveError::InvalidArchive(format!(
        "libarchive could not read the archive ({}): {reason}",
        ended.status
    )))
}

/// libarchive's warning for a name it keeps as raw bytes, because they are
/// not text in the expected encoding.
fn untranslated_name(line: &str) -> bool {
    ["pathname", "linkname", "uname", "gname"]
        .iter()
        .any(|field| line.contains(&format!("Can't translate {field} ")))
}

#[derive(Default)]
struct Hashing {
    digest: Sha256,
    length: u64,
}

impl Write for Hashing {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.digest.update(bytes);
        self.length += bytes.len() as u64;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
