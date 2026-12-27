//! Bounded structural detection (#53).
//!
//! Detection reads a source's first bytes and, when they are not an
//! archive, a bounded amount more to find archives inside it. It returns
//! every valid interpretation with its evidence, in a deterministic order,
//! and which one opens by default.
//!
//! The rules:
//!
//! - A signature at the start of the source decides its interpretation.
//!   Nothing found inside such a source can replace it: an archive whose
//!   data holds another format's magic is still that archive.
//! - A format without a signature is recognized by name only when no
//!   signature matches.
//! - A compressed stream whose start decodes to another format's
//!   signature, such as a TAR inside gzip, opens as that format by
//!   default, and the stream itself stays an alternative.
//! - An archive whose first members are those of a package, such as a
//!   Debian package in an `ar` archive, opens as the package by default,
//!   and the archive itself stays an alternative.
//! - Inside a program (a self-extracting archive) or other content, an
//!   archive counts only when its structure checks out: a ZIP end record
//!   that ends the file, or stands before the signature of a Windows
//!   program, and agrees with its central directory and first local header,
//!   or a RAR archive whose headers pass their checksums.
//!   Magic bytes alone, as a program holds them as constants, are never
//!   an interpretation.
//! - A supported program keeps its outer view and offers checked
//!   archives through Open As. A stub without a readable section view
//!   (including a sectionless ELF) opens a single checked payload. With
//!   several payloads or other outer content the caller must choose.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;

use serde::Serialize;

use super::super::diagnosis::program_kind;
use super::super::package::PackageFormat;
use super::super::program as program_parts;
use super::super::provider::BudgetReader;
use super::super::registry::{
    ProgramArchive, ProgramSearch, ProviderRegistry, RegisteredProvider, SignatureRank,
};
use super::super::self_extracting::{self, archive_starts, old_program};
use super::super::{ArchiveError, ArchiveLimits, OpenProgressSink};
use super::{ReadMeter, ReadSource, SourceCursor, SourceSlice, TraversalBudget};
use crate::{BuildVariant, EditionFeature};

/// The format of the archives of which a program can have several.
pub(super) const CABINET: &str = "cab";

/// Bytes read from the start of a source to recognize it.
pub(in crate::archive) const PROBE_BYTES: usize = 512;
/// A ZIP end record is in the last 22 bytes plus at most a 64 KiB comment.
const ZIP_TAIL: u64 = 22 + u16::MAX as u64;
/// The most zeros that signing puts before the certificates, which start at a
/// multiple of 8.
const SIGNATURE_PADDING: u64 = 7;
/// How many zeros behind a ZIP in a script are passed, and how much other data.
const ZIP_PADDING: u64 = 64 << 20;
const ZIP_OTHER_DATA: u64 = 1 << 20;
/// End-record candidates checked before the tail is taken for no ZIP.
const ZIP_CANDIDATES: usize = 16;
/// The most a search after a program may hold in memory at once.
const PROGRAM_SCAN_MEMORY: u64 = 8 << 20;

/// How an interpretation was established.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// A headerless format or raw view that requires an explicit choice.
    Explicit,
    /// The format's signature at the start of the source.
    Signature,
    /// No signature matched; the provider recognized the name, as for a
    /// Brotli stream, or the whole index, as for a Zanzarah PAK.
    Name,
    /// An archive inside the source whose structure was checked.
    Structure,
    /// A compressed stream recognized by its signature or name, whose
    /// first decoded bytes are this format's signature: a TAR inside gzip.
    Payload,
    /// An archive recognized by its signature, whose first members make it
    /// this format: a Debian package in an `ar` archive.
    Contents,
}

/// How the registry hands an interpretation to its provider.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(in crate::archive) enum Route {
    /// Open the bytes `offset..offset + length`.
    #[default]
    Window,
    /// Open a checked ZIP window. A second ZIP in the comment can have
    /// the very same end, so keep the selected end record, too. The offsets
    /// of a ZIP made with a program or a script in front can count from the
    /// start of the file: the window starts there, and `first_entry` is where
    /// the ZIP does. Else it is 0.
    ZipWindow {
        directory_end: u64,
        first_entry: u64,
    },
    /// The provider opens the archive after the program itself: from
    /// `start`, where its search during detection found it, or by
    /// searching again, as for a self-extracting RAR whose position needs
    /// its password.
    AfterProgram { start: Option<u64> },
}

/// One valid way to read a source.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Interpretation {
    /// Stable for the same bytes: the format and where it starts, such as
    /// `zip@0` or `rar@73728`. `--open-as` and Open As name it.
    pub id: String,
    /// The format ID, as in the support records.
    pub format: String,
    /// The format's name for people.
    pub label: String,
    pub provider: String,
    /// Where the archive starts in the source.
    pub offset: u64,
    /// How many bytes it occupies.
    pub length: u64,
    pub confidence: Confidence,
    /// What was found, in words.
    pub evidence: String,
    #[serde(skip)]
    pub(in crate::archive) route: Route,
}

impl Interpretation {
    /// Whether the interpretation reads the whole source from its start.
    pub fn is_whole(&self, source_length: u64) -> bool {
        self.offset == 0 && self.length == source_length
    }

    /// Whether the source has a program or other data before the archive.
    pub(in crate::archive) fn starts_after_program(&self) -> bool {
        self.offset != 0
            || match self.route {
                Route::Window => false,
                Route::ZipWindow { first_entry, .. } => first_entry != 0,
                Route::AfterProgram { .. } => true,
            }
    }

    /// The format family the ID starts with: the part before the first `-`
    /// or `@`, such as `tar` for `tar-pax@0` and `zip` for `zip@4096`.
    pub fn family(&self) -> &str {
        self.id.split(['-', '@']).next().unwrap_or(self.id.as_str())
    }

    /// A short phrase for menus and alerts: "ZIP archive after the
    /// program".
    pub fn description(&self) -> String {
        self.described_as(&self.label)
    }

    /// [`Self::description`] with another format name, such as the TAR
    /// variant the whole archive turned out to use where its first header
    /// suggested another.
    pub fn described_as(&self, label: &str) -> String {
        match self.confidence {
            Confidence::Explicit => label.to_owned(),
            #[cfg(not(arcforge_variant = "unpacker-free"))]
            Confidence::Signature
                if self.provider == super::super::views::PROVIDER
                    || self.provider == super::super::views::disk::PROVIDER =>
            {
                label.to_owned()
            }
            Confidence::Contents if self.offset != 0 => label.to_owned(),
            Confidence::Signature
            | Confidence::Name
            | Confidence::Payload
            | Confidence::Contents => {
                let package =
                    PackageFormat::from_id(&self.format).is_some_and(PackageFormat::is_package);
                format!("{label} {}", if package { "package" } else { "archive" })
            }
            #[cfg(not(arcforge_variant = "unpacker-free"))]
            Confidence::Structure
                if self.offset > 0 && self.provider == super::super::views::disk::PROVIDER =>
            {
                format!("{label} at byte {}", group_digits(self.offset))
            }
            Confidence::Structure => {
                let start = match self.route {
                    Route::ZipWindow { first_entry, .. } => self.offset + first_entry,
                    _ => self.offset,
                };
                if start == 0 {
                    format!("{label} archive inside the file")
                } else {
                    format!("{label} archive at byte {}", group_digits(start))
                }
            }
        }
    }
}

/// Everything detection found in one source.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Detection {
    pub length: u64,
    /// What the start of the source is when it is a program.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<&'static str>,
    /// Every valid interpretation: by offset, then by how it was found,
    /// then by ID.
    pub interpretations: Vec<Interpretation>,
    /// The index of the interpretation that opens when none is chosen.
    pub default: Option<usize>,
}

impl Detection {
    /// The interpretation `choice` names, ignoring case: its ID, or a format
    /// ID, label or provider ID that names exactly one interpretation, or,
    /// when none of those match, a format family (`tar` for `tar-pax@0`)
    /// that names exactly one. Several matches list those to choose from.
    pub fn find(&self, choice: &str) -> Result<&Interpretation, ArchiveError> {
        if let Some(found) = self
            .interpretations
            .iter()
            .find(|item| item.id.eq_ignore_ascii_case(choice))
        {
            return Ok(found);
        }
        let mut matching: Vec<_> = self
            .interpretations
            .iter()
            .filter(|item| {
                item.format.eq_ignore_ascii_case(choice)
                    || item.label.eq_ignore_ascii_case(choice)
                    || item.provider.eq_ignore_ascii_case(choice)
            })
            .collect();
        if matching.is_empty() {
            matching = self
                .interpretations
                .iter()
                .filter(|item| item.family().eq_ignore_ascii_case(choice))
                .collect();
        }
        match matching.as_slice() {
            [one] => Ok(one),
            [] if self.interpretations.is_empty() => Err(ArchiveError::Unsupported(format!(
                "“{choice}” does not name a way to read this file; ArcForge found no archive in it"
            ))),
            [] => Err(ArchiveError::InterpretationRequired {
                interpretations: self.interpretations.clone(),
                choice: Some(choice.to_owned()),
            }),
            _ => Err(ArchiveError::InterpretationRequired {
                interpretations: matching.into_iter().cloned().collect(),
                choice: Some(choice.to_owned()),
            }),
        }
    }

    /// The interpretations other than `chosen`.
    pub fn alternatives(&self, chosen: &Interpretation) -> Vec<Interpretation> {
        self.interpretations
            .iter()
            .filter(|item| item.id != chosen.id)
            .cloned()
            .collect()
    }
}

/// Detect the interpretations of `source`, whose file name is `name`,
/// reading through `budget`. Reads at most 512 bytes at the start, the
/// last 64 KiB and a few headers; and, after a program, what each
/// provider's search reads within its limits.
pub fn detect(
    registry: &ProviderRegistry,
    source: &Arc<dyn ReadSource>,
    name: &str,
    budget: &TraversalBudget,
    limits: &ArchiveLimits,
) -> Result<Detection, ArchiveError> {
    detect_with_progress(
        registry,
        source,
        name,
        budget,
        limits,
        &OpenProgressSink::default(),
    )
}

/// [`detect`], with a search after a program that reads more than 1 MiB
/// reported to `progress` as Detecting.
pub(in crate::archive) fn detect_with_progress(
    registry: &ProviderRegistry,
    source: &Arc<dyn ReadSource>,
    name: &str,
    budget: &TraversalBudget,
    limits: &ArchiveLimits,
    progress: &OpenProgressSink,
) -> Result<Detection, ArchiveError> {
    budget.check()?;
    let length = source.len();
    let mut cursor = SourceCursor::new(Arc::clone(source), budget);
    let _memory = budget.reserve_memory(PROBE_BYTES as u64)?;
    let mut prefix = vec![0; PROBE_BYTES.min(usize::try_from(length).unwrap_or(PROBE_BYTES))];
    cursor.read_exact(&mut prefix)?;
    let mut interpretations = Vec::new();
    let mut prefer_embedded = false;
    let mut first_chunk = false;
    let mut ranks = Vec::new();
    for provider in registry.providers() {
        let mut extra = None;
        // A Btrfs probe just past 64 KiB must not evict the host's first
        // read-ahead block before the optical and ext probes can use it.
        // Read in offset order, but let the last match in provider order
        // win, including the trailer of a wrapper around a file system.
        let mut probes: Vec<_> = provider
            .adapter
            .signatures_at(&prefix)
            .into_iter()
            .chain(provider.adapter.trailer_signature(length))
            .enumerate()
            .collect();
        probes.sort_unstable_by_key(|(_, probe)| probe.offset);
        let mut priority = 0;
        for (index, probe) in probes {
            if !(1..=PROBE_BYTES).contains(&probe.length)
                || probe.offset > length
                || probe.length as u64 > length - probe.offset
            {
                continue;
            }
            let mut buffer = [0u8; PROBE_BYTES];
            let bytes = &mut buffer[..probe.length];
            if read_at(&mut cursor, probe.offset, bytes)?
                && index >= priority
                && let Some(id) = (probe.identify)(bytes)
            {
                priority = index;
                extra = Some(id);
            }
        }
        if let Some(id) = extra {
            let granted = budget.provider_limits(limits)?;
            let meter = ReadMeter::for_listing(budget);
            let cancel = budget.cancellation();
            let found = provider
                .adapter
                .settle(id, source, &meter, &granted, cancel);
            budget.charge_read(meter.total())?;
            budget.check()?;
            // Opening the source reports what is wrong with it.
            extra = found.ok().flatten().or(extra);
        }
        first_chunk |= extra.is_some_and(|id| provider.adapter.embeds_first_stream(id));
        if extra.is_some() || provider.adapter.recognizes(&prefix) {
            prefer_embedded |= provider.adapter.prefer_embedded_archive(&prefix);
            ranks.push(provider.adapter.signature_rank(&prefix));
            interpretations.push(whole(
                provider,
                extra.map_or_else(
                    || provider.format_of(name, &prefix),
                    |id| provider.named(id.into()),
                ),
                length,
                Confidence::Signature,
                if extra.is_some() {
                    "a signature in the file header or trailer"
                } else {
                    "its signature at the start of the file"
                },
            ));
        }
    }
    let highest = ranks.iter().max().copied().unwrap_or(SignatureRank::Usual);
    let mut rank = ranks.into_iter();
    interpretations.retain(|_| rank.next() == Some(highest));
    if first_chunk {
        interpretations.retain(|i| i.provider != super::super::stream::STREAM_PROVIDER);
    }
    if interpretations.is_empty() {
        let granted = budget.provider_limits(limits)?;
        let meter = ReadMeter::for_listing(budget);
        for provider in registry.providers() {
            let found = provider.adapter.recognizes_index(
                name,
                &prefix,
                source,
                &meter,
                &granted,
                budget.cancellation(),
            );
            let id = match found {
                Ok(Some(id)) => id,
                // An index past a limit is not one that ArcForge could open.
                Ok(None)
                | Err(ArchiveError::LimitExceeded(_) | ArchiveError::InvalidArchive(_)) => continue,
                Err(error) => return Err(error),
            };
            interpretations.push(whole(
                provider,
                provider.named(id.into()),
                length,
                Confidence::Name,
                "its whole index, as the format has no signature",
            ));
        }
        budget.charge_read(meter.total())?;
        budget.check()?;
    }
    if interpretations.is_empty() {
        for provider in registry.providers() {
            if provider.adapter.recognizes_name(name, &prefix) {
                interpretations.push(whole(
                    provider,
                    provider.format_of(name, &prefix),
                    length,
                    Confidence::Name,
                    "its name, as the format has no signature",
                ));
            }
        }
    }
    payloads(
        registry,
        source,
        name,
        &prefix,
        length,
        budget,
        limits,
        &mut interpretations,
    )?;
    packages(
        registry,
        source,
        name,
        &prefix,
        length,
        budget,
        limits,
        &mut interpretations,
    )?;
    let program = program_kind(&prefix);
    // An archive at the start of the file decides it: nothing found inside
    // replaces that interpretation.
    // An executable view can coexist with a checked SFX interpretation.
    if program.is_some()
        || !interpretations
            .iter()
            .any(|item| item.confidence == Confidence::Signature)
    {
        let signature = match program {
            Some(_) if prefix.starts_with(b"MZ") => signature(source, budget, limits)?,
            _ => None,
        };
        interpretations.extend(zip_inside(
            registry,
            &mut cursor,
            (length, signature),
            (program, program.is_none() && opens_as_zip(&prefix)),
            budget,
        )?);
        // A shell script can carry an installer's files as a program does.
        // It is no program for the rules about archives inside.
        // An old program that says so only by its name or two bytes is one
        // when nothing else is in the file.
        let old = || {
            interpretations
                .is_empty()
                .then(|| old_program(name, &prefix))
                .flatten()
        };
        let carrier = program
            .or_else(|| prefix.starts_with(b"#!").then_some("a shell script"))
            .or_else(old);
        if let Some(kind) = carrier {
            programs(
                registry,
                source,
                &prefix,
                (kind, length),
                (budget, limits, progress),
                &mut interpretations,
            )?;
        }
        if interpretations.is_empty() {
            for start in archive_starts(&prefix, source.as_ref(), budget)? {
                interpretations =
                    behind_script(registry, (source, start), name, (budget, limits, progress))?;
                if !interpretations.is_empty() {
                    break;
                }
            }
        }
    }
    let every_format = BuildVariant::CURRENT.has(EditionFeature::EveryFormat);
    if !every_format {
        interpretations.retain(allowed_in_the_unpacker);
    }
    // More than one signature or name match opens nothing without a
    // choice, as before, and the error now lists the choices.
    interpretations.sort_by(|left, right| {
        (left.offset, left.confidence, &left.id).cmp(&(right.offset, right.confidence, &right.id))
    });
    interpretations.dedup_by(|later, earlier| later.id == earlier.id);
    let count = |confidence| {
        interpretations
            .iter()
            .filter(|item| item.confidence == confidence)
            .count()
    };
    let position = |confidence| {
        interpretations
            .iter()
            .position(|item| item.confidence == confidence)
    };
    let default = match (
        count(Confidence::Signature),
        count(Confidence::Name),
        count(Confidence::Structure),
    ) {
        // What the one compressed stream holds, rather than the stream.
        (1, _, _) | (0, 1, _) if count(Confidence::Payload) == 1 => position(Confidence::Payload),
        // ArcForge Unpacker Free keeps the TAR without the gzip stream
        // around it.
        (0, 0, 0) if count(Confidence::Payload) == 1 && !every_format => {
            position(Confidence::Payload)
        }
        // The package the one archive is, rather than the archive.
        (1, _, _) if count(Confidence::Contents) == 1 => position(Confidence::Contents),
        (1, _, 1) if prefer_embedded => position(Confidence::Structure),
        (1, _, _) => position(Confidence::Signature),
        (0, 1, _) => position(Confidence::Name),
        // The installer that a program without a view of its own is, such as
        // a 16-bit one, rather than the ZIP that it packs its files in.
        (0, 0, _) if count(Confidence::Contents) == 1 => position(Confidence::Contents),
        (0, 0, 1) if program.is_some() || opens_as_zip(&prefix) => position(Confidence::Structure),
        _ => None,
    };
    // Add whole-image views only for a provider that actually recognized
    // this input. They cannot affect the default or hide one another.
    for provider in registry.providers() {
        let Some(recognized) = interpretations
            .iter()
            .find(|i| i.provider == provider.descriptor.id && i.confidence == Confidence::Signature)
            .map(|i| i.format.clone())
        else {
            continue;
        };
        for view in provider.adapter.views(&recognized) {
            let Some(format) = provider
                .descriptor
                .variants
                .iter()
                .find(|f| f.id == view.format)
            else {
                continue;
            };
            if let Some(check) = view.check {
                let granted = budget.provider_limits(limits)?;
                let meter = ReadMeter::for_listing(budget);
                let found = check(Arc::clone(source), &meter, &granted, budget.cancellation());
                budget.charge_read(meter.total())?;
                budget.check()?;
                match found {
                    // A limit leaves the answer open. The view then reports
                    // it when it is chosen.
                    Ok(true)
                    | Err(ArchiveError::LimitExceeded(_) | ArchiveError::MemoryNeeded { .. }) => {}
                    Err(error @ (ArchiveError::Io(_) | ArchiveError::SourceChanged)) => {
                        return Err(error);
                    }
                    Ok(false) | Err(_) => continue,
                }
            }
            interpretations.push(Interpretation {
                id: format!("{}@0", format.id),
                format: format.id.clone(),
                label: format.label.clone(),
                provider: provider.descriptor.id.clone(),
                offset: 0,
                length,
                confidence: Confidence::Explicit,
                evidence: view.evidence.into(),
                route: Route::Window,
            });
        }
    }
    budget.check()?;
    Ok(Detection {
        length,
        program,
        interpretations,
        default,
    })
}

/// Whether a file that starts with `prefix` is a ZIP with something in front
/// for the program that reads it: a script that Python or a shell runs, a
/// Chrome extension, or a module of a JDK.
fn opens_as_zip(prefix: &[u8]) -> bool {
    [b"#!".as_slice(), b"Cr24", b"JM\x01\x00"]
        .iter()
        .any(|start| prefix.starts_with(start))
}

/// What ArcForge Unpacker Free opens, whatever the file is called and
/// wherever it is: a ZIP, and a TAR that a compressed stream holds, which is
/// always gzip as it decodes no other. The stream on its own and a raw TAR
/// are recognized and refused. Every open, Open As and an archive inside
/// another one included, chooses among these.
fn allowed_in_the_unpacker(found: &Interpretation) -> bool {
    match found.confidence {
        Confidence::Payload => found.provider == super::super::tar::TAR_PROVIDER,
        Confidence::Explicit | Confidence::Contents => false,
        Confidence::Signature | Confidence::Name | Confidence::Structure => {
            matches!(found.format.as_str(), "zip" | "zip64")
        }
    }
}

fn whole(
    provider: &super::super::registry::RegisteredProvider,
    (format, label): (String, String),
    length: u64,
    confidence: Confidence,
    evidence: &str,
) -> Interpretation {
    Interpretation {
        id: format!("{format}@0"),
        format,
        label,
        provider: provider.descriptor.id.clone(),
        offset: 0,
        length,
        confidence,
        evidence: format!("Recognized by {evidence}."),
        route: Route::Window,
    }
}

/// What the one compressed stream the source was recognized as holds, by
/// its signature or name, when exactly one other provider recognizes its
/// first decoded bytes. Decoding reads the start of the source through the
/// budget.
#[allow(clippy::too_many_arguments)]
fn payloads(
    registry: &ProviderRegistry,
    source: &Arc<dyn ReadSource>,
    name: &str,
    prefix: &[u8],
    length: u64,
    budget: &TraversalBudget,
    limits: &ArchiveLimits,
    interpretations: &mut Vec<Interpretation>,
) -> Result<(), ArchiveError> {
    let [outer] = interpretations.as_slice() else {
        return Ok(());
    };
    if !matches!(outer.confidence, Confidence::Signature | Confidence::Name) {
        return Ok(());
    }
    let Some(stream) = registry.provider(&outer.provider) else {
        return Ok(());
    };
    let _memory = budget.reserve_memory(PROBE_BYTES as u64)?;
    let mut cursor = SourceCursor::new(Arc::clone(source), budget);
    let granted = budget.provider_limits(limits)?;
    let Some(decoded) = stream.adapter.decoded_prefix(
        name,
        prefix,
        &mut cursor,
        PROBE_BYTES,
        &granted,
        budget.cancellation(),
    )?
    else {
        return Ok(());
    };
    let inner: Vec<_> = registry
        .providers()
        .filter(|other| {
            other.descriptor.id != stream.descriptor.id
                && other.adapter.recognizes_payload(name, &decoded)
        })
        .collect();
    let [inner] = inner.as_slice() else {
        return Ok(());
    };
    let evidence = format!("the first block its {} decodes to", outer.label);
    interpretations.push(whole(
        inner,
        inner.format_of(name, &decoded),
        length,
        Confidence::Payload,
        &evidence,
    ));
    Ok(())
}

/// What the one archive the source was recognized as holds, when its first
/// members make it another provider's format.
#[allow(clippy::too_many_arguments)]
fn packages(
    registry: &ProviderRegistry,
    source: &Arc<dyn ReadSource>,
    name: &str,
    prefix: &[u8],
    length: u64,
    budget: &TraversalBudget,
    limits: &ArchiveLimits,
    interpretations: &mut Vec<Interpretation>,
) -> Result<(), ArchiveError> {
    let [outer] = interpretations.as_slice() else {
        return Ok(());
    };
    if outer.confidence != Confidence::Signature {
        return Ok(());
    }
    let mut found = Vec::new();
    for provider in registry.providers() {
        if provider.descriptor.id == outer.provider {
            continue;
        }
        let mut cursor = SourceCursor::new(Arc::clone(source), budget);
        let granted = budget.provider_limits(limits)?;
        if let Some(evidence) = provider.adapter.recognizes_contents(
            prefix,
            &mut cursor,
            &granted,
            budget.cancellation(),
        )? {
            found.push(whole(
                provider,
                provider.format_of(name, prefix),
                length,
                Confidence::Contents,
                evidence,
            ));
        }
    }
    if found.len() == 1 {
        interpretations.append(&mut found);
    }
    Ok(())
}

/// Whether [`detect`] searches all of `source` for what a program or a script
/// carries. It does that only in a file.
pub(super) fn is_searched(source: &Arc<dyn ReadSource>, name: &str) -> Result<bool, ArchiveError> {
    let mut prefix = [0; PROBE_BYTES];
    let mut filled = 0;
    while filled < prefix.len() {
        match source.read_at(filled as u64, &mut prefix[filled..])? {
            0 => break,
            count => filled += count,
        }
    }
    let prefix = &prefix[..filled];
    Ok(program_kind(prefix).is_some()
        || prefix.starts_with(b"#!")
        || old_program(name, prefix).is_some())
}

/// The archives after a program: those that providers find, each by its own
/// bounded search under the traversal's remaining limits, and those that the
/// one search for old formats finds.
#[allow(clippy::too_many_arguments)]
fn programs(
    registry: &ProviderRegistry,
    source: &Arc<dyn ReadSource>,
    prefix: &[u8],
    (kind, length): (&str, u64),
    (budget, limits, progress): (&TraversalBudget, &ArchiveLimits, &OpenProgressSink),
    interpretations: &mut Vec<Interpretation>,
) -> Result<(), ArchiveError> {
    let cancel = budget.cancellation();
    let search = |locate: &dyn Fn(&File, &ArchiveLimits) -> Result<ProgramSearch, ArchiveError>| {
        let Some(host) = source.host_window() else {
            return Ok(ProgramArchive::None);
        };
        let host = host?;
        // The search takes a whole file; a window of one is read as the file
        // it is only when it is the whole file.
        if host.window.start() != 0
            || host.window.len() != length
            || host.file.metadata()?.len() != length
        {
            return Ok(ProgramArchive::None);
        }
        let _memory = budget.reserve_memory(PROGRAM_SCAN_MEMORY.min(length))?;
        let granted = budget.provider_limits(limits)?;
        match locate(&host.file, &granted) {
            Ok(found) => {
                budget.charge_read(found.bytes_read)?;
                Ok(found.archive)
            }
            Err(error) => {
                // The search cannot say what it read: charge all it could.
                budget.charge_read(granted.max_read_bytes)?;
                Err(error)
            }
        }
    };
    for provider in registry.providers() {
        if provider.adapter.recognizes_after_program(prefix) {
            let archive = search(&|file, limits| {
                provider
                    .adapter
                    .locate_after_program(file, limits, cancel, progress)
            })?;
            interpretations.extend(after_program(provider, archive, kind, length)?);
        }
    }
    if self_extracting::can_follow(prefix) {
        let archive = search(&|file, limits| self_extracting::locate(file, limits, cancel))?;
        let kind = self_extracting::dos_or_os2(prefix, source.as_ref())?.unwrap_or(kind);
        // An installer or another archive that starts before it can hold it,
        // or has it behind its own end. One that starts here is the same.
        let starts_first = |start| {
            interpretations.iter().any(|item| {
                matches!(
                    item.confidence,
                    Confidence::Contents | Confidence::Structure
                ) && item.offset <= start
            })
        };
        if let ProgramArchive::Contents { format, start } = archive
            && !starts_first(start)
            && let Some(provider) = registry
                .providers()
                .find(|provider| provider.descriptor.variants.iter().any(|v| v.id == format))
        {
            interpretations.extend(after_program(provider, archive, kind, length)?);
            if format == CABINET {
                let granted = budget.provider_limits(limits)?;
                let (next, bytes_read) =
                    self_extracting::next_cabinets(source, start, &granted, cancel)?;
                budget.charge_read(bytes_read)?;
                for start in next {
                    let archive = ProgramArchive::Contents { format, start };
                    let next = after_program(provider, archive, kind, length)?;
                    interpretations.extend(next.map(|next| Interpretation {
                        confidence: Confidence::Structure,
                        ..next
                    }));
                }
            }
        }
    }
    Ok(())
}

/// What the script of makeself has behind its last line, at `start`.
fn behind_script(
    registry: &ProviderRegistry,
    (source, start): (&Arc<dyn ReadSource>, u64),
    name: &str,
    (budget, limits, progress): (&TraversalBudget, &ArchiveLimits, &OpenProgressSink),
) -> Result<Vec<Interpretation>, ArchiveError> {
    let rest = SourceSlice::new(Arc::clone(source), start, source.len() - start)?;
    let rest: Arc<dyn ReadSource> = Arc::new(rest);
    // One script in another one could go on for ever.
    let mut first = [0; 2];
    if rest.read_at(0, &mut first)? < 2 || first == *b"#!" {
        return Ok(Vec::new());
    }
    let found = detect_with_progress(registry, &rest, name, budget, limits, progress)?;
    let default = found.default;
    let found = found.interpretations.into_iter().enumerate();
    Ok(found
        .filter(|(_, item)| {
            item.offset == 0
                && item.route == Route::Window
                && item.confidence != Confidence::Explicit
        })
        .map(|(index, item)| Interpretation {
            id: format!("{}@{start}", item.format),
            offset: start,
            confidence: if default == Some(index) {
                Confidence::Contents
            } else {
                Confidence::Structure
            },
            evidence: format!(
                "{} at byte {}, behind the script of a makeself installer.",
                item.label,
                group_digits(start)
            ),
            ..item
        })
        .collect())
}

/// How the archive that a search found after a program of `kind` opens.
fn after_program(
    provider: &RegisteredProvider,
    archive: ProgramArchive,
    kind: &str,
    length: u64,
) -> Result<Option<Interpretation>, ArchiveError> {
    let (format, label, confidence) = match archive {
        ProgramArchive::Contents { format, .. } | ProgramArchive::Volume { format, .. } => {
            let variant = provider
                .descriptor
                .variants
                .iter()
                .find(|v| v.id == format)
                .ok_or_else(|| ArchiveError::Unsupported("Unknown program contents".into()))?;
            (
                variant.id.clone(),
                variant.label.clone(),
                if matches!(archive, ProgramArchive::Volume { .. }) {
                    Confidence::Structure
                } else {
                    Confidence::Contents
                },
            )
        }
        _ => {
            let (format, label) = provider.format_of("", &[]);
            (format, label, Confidence::Structure)
        }
    };
    let (id, offset, evidence, start) = match archive {
        ProgramArchive::None => return Ok(None),
        ProgramArchive::Contents { start, .. } | ProgramArchive::Volume { start, .. } => (
            format!("{format}@{start}"),
            start,
            format!(
                "{label} header at byte {} after {kind}.",
                group_digits(start)
            ),
            Some(start),
        ),
        ProgramArchive::At(start) => (
            format!("{format}@{start}"),
            start,
            format!(
                "{} archive whose headers check out at byte {} after {kind}.",
                label,
                group_digits(start)
            ),
            Some(start),
        ),
        ProgramArchive::Encrypted => (
            format!("{format}@program"),
            0,
            format!(
                "{label} archive after {kind}; its headers are encrypted, so where it starts shows once it is opened with its password."
            ),
            None,
        ),
    };
    Ok(Some(Interpretation {
        id,
        format,
        label,
        provider: provider.descriptor.id.clone(),
        offset,
        length: length.saturating_sub(offset),
        confidence,
        evidence,
        route: Route::AfterProgram { start },
    }))
}

/// Where the signature of the Windows program in `source` starts, when it is
/// the last thing in the file.
fn signature(
    source: &Arc<dyn ReadSource>,
    budget: &TraversalBudget,
    limits: &ArchiveLimits,
) -> Result<Option<u64>, ArchiveError> {
    let granted = budget.provider_limits(limits)?;
    let cancel = budget.cancellation();
    let mut reader = BudgetReader::over_source(Arc::clone(source), None, &granted, cancel);
    let found = program_parts::signature(&mut reader);
    budget.charge_read(reader.bytes_read())?;
    found
}

/// Collect distinct ZIP windows whose end records reach the end of the
/// source, or the signature of the program. A valid ZIP can have a second ZIP
/// in its comment. Do not select between them by the order in which the end
/// records appear. When `in_script`, the program that reads the file looks for
/// the archive in it, and other data can be behind the end record.
fn zip_inside(
    registry: &ProviderRegistry,
    cursor: &mut SourceCursor,
    (length, signature): (u64, Option<u64>),
    (program, in_script): (Option<&str>, bool),
    budget: &TraversalBudget,
) -> Result<Vec<Interpretation>, ArchiveError> {
    let Some(provider) = registry
        .providers()
        .find(|provider| provider.adapter.recognizes(b"PK\x03\x04\x14\0\0\0"))
    else {
        return Ok(Vec::new());
    };
    let mut windows: Vec<Interpretation> = Vec::new();
    for limit in [Some(length), signature].into_iter().flatten() {
        let signed = signature == Some(limit);
        let mut found = zips_before(cursor, limit, signed, budget)?;
        if found.is_empty() && in_script {
            found.extend(zip_before_other_data(cursor, length, budget)?);
        }
        for (end_offset, ZipStart { offset, first }, end) in found {
            // Where the ZIP itself starts, whatever its offsets count from.
            let start = offset + first;
            // A ZIP that goes on into the signature is not one. Its comment
            // can: with one that covers the signature, the end record still
            // ends the file, as the readers of a JAR want it.
            let overlaps = signature.is_some_and(|at| start < at && at < end_offset + 22);
            let id = format!("zip@{start}");
            if overlaps || windows.iter().any(|window| window.id == id) {
                continue;
            }
            let place = match program {
                Some(kind) if signed => format!("between {kind} and its signature"),
                Some(kind) => format!("after {kind}"),
                None => "after other content".to_owned(),
            };
            let counted = if first == 0 {
                ""
            } else {
                " from the start of the file"
            };
            let evidence = format!(
                "ZIP end record at byte {} whose central directory and first local header are where its offsets{counted} say, for a ZIP starting at byte {}, {place}.",
                group_digits(end_offset),
                group_digits(start)
            );
            windows.push(Interpretation {
                id,
                format: "zip".into(),
                label: "ZIP".into(),
                provider: provider.descriptor.id.clone(),
                offset,
                length: end - offset,
                confidence: Confidence::Structure,
                evidence,
                route: Route::ZipWindow {
                    directory_end: end_offset - offset,
                    first_entry: first,
                },
            });
        }
    }
    Ok(windows)
}

/// The ZIPs that end at `limit`, or at the zeros before a signature there: the
/// end record, the start and the end of each.
fn zips_before(
    cursor: &mut SourceCursor,
    limit: u64,
    signed: bool,
    budget: &TraversalBudget,
) -> Result<Vec<(u64, ZipStart, u64)>, ArchiveError> {
    let mut found = Vec::new();
    if limit < 22 {
        return Ok(found);
    }
    let padding = if signed { SIGNATURE_PADDING } else { 0 };
    let tail_length = limit.min(ZIP_TAIL + padding);
    let tail_start = limit - tail_length;
    let _memory = budget.reserve_memory(tail_length)?;
    let mut tail = vec![0; usize::try_from(tail_length).expect("at most 64 KiB")];
    cursor.seek(SeekFrom::Start(tail_start))?;
    cursor.read_exact(&mut tail)?;
    let mut candidates = 0;
    for position in (0..=tail.len() - 22).rev() {
        if !tail[position..].starts_with(b"PK\x05\x06") {
            continue;
        }
        // Only zeros may follow the record and its comment.
        let end = position + 22 + usize::from(u16_at(&tail, position + 20));
        let ends = tail
            .get(end..)
            .is_some_and(|rest| rest.len() as u64 <= padding && rest.iter().all(|&byte| byte == 0));
        if !ends {
            continue;
        }
        candidates += 1;
        let end_offset = tail_start + position as u64;
        if let Some(start) = zip_start(cursor, &tail, position, end_offset, budget)? {
            found.push((end_offset, start, tail_start + end as u64));
        }
        if candidates == ZIP_CANDIDATES {
            break;
        }
    }
    Ok(found)
}

/// The last ZIP that ends before the zeros at the end of the source, or in the
/// last megabyte before them. All that is behind it counts as its end, so that
/// it is not lost sight of.
fn zip_before_other_data(
    cursor: &mut SourceCursor,
    length: u64,
    budget: &TraversalBudget,
) -> Result<Option<(u64, ZipStart, u64)>, ArchiveError> {
    let mut data_end = length;
    let mut chunk = vec![0; 64 * 1024];
    while data_end > 0 {
        budget.check()?;
        if length - data_end > ZIP_PADDING {
            return Ok(None);
        }
        let size = data_end.min(chunk.len() as u64);
        let part = &mut chunk[..usize::try_from(size).expect("at most 64 KiB")];
        read_at(cursor, data_end - size, part)?;
        if let Some(last) = part.iter().rposition(|&byte| byte != 0) {
            data_end = data_end - size + last as u64 + 1;
            break;
        }
        data_end -= size;
    }
    // The end record itself can end with zeros.
    let tail_end = length.min(data_end + 22);
    let tail_start = data_end.saturating_sub(ZIP_OTHER_DATA + ZIP_TAIL);
    let _memory = budget.reserve_memory(tail_end - tail_start)?;
    let mut tail = vec![0; usize::try_from(tail_end - tail_start).expect("about 1 MiB")];
    read_at(cursor, tail_start, &mut tail)?;
    let mut candidates = 0;
    for position in (0..=tail.len().saturating_sub(22)).rev() {
        if !tail[position..].starts_with(b"PK\x05\x06") {
            continue;
        }
        let end_offset = tail_start + position as u64;
        let comment = u64::from(u16_at(&tail, position + 20));
        if end_offset + 22 + comment <= length
            && let Some(start) = zip_start(cursor, &tail, position, end_offset, budget)?
        {
            return Ok(Some((end_offset, start, length)));
        }
        candidates += 1;
        if candidates == ZIP_CANDIDATES {
            break;
        }
    }
    Ok(None)
}

struct ZipStart {
    /// What its offsets count from.
    offset: u64,
    /// Where its first entry is from there: 0 when it starts with it.
    first: u64,
}

/// Where the ZIP whose end record is at `end_offset` starts, when its
/// central directory and first local header are where its offsets say.
fn zip_start(
    cursor: &mut SourceCursor,
    tail: &[u8],
    position: usize,
    end_offset: u64,
    budget: &TraversalBudget,
) -> Result<Option<ZipStart>, ArchiveError> {
    budget.check()?;
    let record = &tail[position..position + 22];
    let disk = u16_at(record, 4);
    let directory_disk = u16_at(record, 6);
    let on_disk = u16_at(record, 8);
    let mut count = u64::from(u16_at(record, 10));
    let mut directory_size = u64::from(u32_at(record, 12));
    let mut directory_offset = u64::from(u32_at(record, 16));
    if disk != 0 || directory_disk != 0 || u64::from(on_disk) != count {
        return Ok(None);
    }
    // Where the central directory ends: at the end record, or at a ZIP64
    // end record before its locator.
    let mut directory_end = end_offset;
    if count == 0xffff || directory_size == 0xffff_ffff || directory_offset == 0xffff_ffff {
        let Some(locator) = end_offset.checked_sub(20) else {
            return Ok(None);
        };
        let mut bytes = [0; 20];
        if !read_at(cursor, locator, &mut bytes)? || !bytes.starts_with(b"PK\x06\x07") {
            return Ok(None);
        }
        let Some(record_offset) = locator.checked_sub(56) else {
            return Ok(None);
        };
        let mut record = [0; 56];
        if !read_at(cursor, record_offset, &mut record)? || !record.starts_with(b"PK\x06\x06") {
            return Ok(None);
        }
        count = u64_at(&record, 32);
        directory_size = u64_at(&record, 40);
        directory_offset = u64_at(&record, 48);
        directory_end = record_offset;
    }
    if count == 0 {
        // An empty ZIP has nothing to open and is a cheap decoy.
        return Ok(None);
    }
    let Some(start) = directory_end
        .checked_sub(directory_size)
        .and_then(|directory| directory.checked_sub(directory_offset))
    else {
        return Ok(None);
    };
    let Some(first_central) = start.checked_add(directory_offset) else {
        return Ok(None);
    };
    let mut central = [0; 46];
    if !read_at(cursor, first_central, &mut central)? || !central.starts_with(b"PK\x01\x02") {
        return Ok(None);
    }
    let mut signature = [0; 4];
    if !read_at(cursor, start, &mut signature)? {
        return Ok(None);
    }
    let local_offset = u64::from(u32_at(&central, 42));
    // The offsets can count from the start of the whole file, as `zip -A` and
    // Python's zipapp write them. A ZIP64 offset there is not looked for.
    let first = if &signature == b"PK\x03\x04" {
        0
    } else if start == 0 && local_offset != 0 && local_offset != 0xffff_ffff {
        local_offset
    } else {
        return Ok(None);
    };
    if local_offset != 0xffff_ffff {
        let Some(local) = start.checked_add(local_offset) else {
            return Ok(None);
        };
        if local >= first_central {
            return Ok(None);
        }
        let mut header = [0; 4];
        if !read_at(cursor, local, &mut header)? || &header != b"PK\x03\x04" {
            return Ok(None);
        }
    }
    Ok(Some(ZipStart {
        offset: start,
        first,
    }))
}

/// Fill `buffer` from `offset`. False when the source ends first.
fn read_at(
    cursor: &mut SourceCursor,
    offset: u64,
    buffer: &mut [u8],
) -> Result<bool, ArchiveError> {
    cursor.seek(SeekFrom::Start(offset))?;
    match cursor.read_exact(buffer) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().expect("eight bytes"))
}

/// `1234567` as "1,234,567".
pub(in crate::archive) fn group_digits(value: u64) -> String {
    let digits = value.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index != 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}
