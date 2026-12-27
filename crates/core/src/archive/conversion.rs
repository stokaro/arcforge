//! Review a format conversion before decoding payloads or creating output.

mod execute;

pub use execute::*;

use std::{
    io,
    path::{Path, PathBuf},
};

use serde::Serialize;

use super::destination::DestinationParent;
use super::extraction::{has_relative_name, plan_conversion_paths};
use super::{
    ArchiveError, ArchiveSnapshot, CancellationToken, ChangedName, EntryId, EntryKind,
    ExtractionLimits, MetadataAction, MetadataField, MetadataOperation, builtin_registry,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConversionFormat {
    Zip,
    SevenZip,
    Tar,
}

impl ConversionFormat {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "zip" => Some(Self::Zip),
            "7z" => Some(Self::SevenZip),
            "tar" => Some(Self::Tar),
            _ => None,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::SevenZip => "7z",
            Self::Tar => "tar-pax",
        }
    }

    fn compression(self) -> &'static str {
        match self {
            Self::Zip => "Files are encoded with Deflate.",
            Self::SevenZip => "Files are encoded in independent LZMA2 blocks.",
            Self::Tar => "Files are written to an uncompressed PAX archive.",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ConversionConsent {
    pub allow_comment_loss: bool,
    pub allow_encryption_loss: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversionFeature {
    Contents,
    Paths,
    Compression,
    Timestamps,
    Permissions,
    ExtraMetadata,
    Comments,
    Encryption,
    Volumes,
}

#[derive(Debug, Serialize)]
pub struct ConversionEffect {
    pub feature: ConversionFeature,
    pub action: MetadataAction,
    pub description: &'static str,
}

#[derive(Debug, Serialize)]
pub struct ConversionSource {
    pub snapshot_id: String,
    pub metadata_revision: String,
    pub path: String,
    pub format: String,
    pub provider: String,
    pub volume_count: Option<u32>,
    pub nested_depth: usize,
    pub encrypted_contents: bool,
    pub encrypted_names: bool,
    pub inside_encrypted_layer: bool,
    pub solid_streams_supported: bool,
    pub has_solid_entries: bool,
}

#[derive(Debug, Serialize)]
pub struct ConversionDestination {
    pub path: String,
    /// For jobs that open or reveal the new archive, including native filenames
    /// that cannot be represented in the review's display path.
    #[serde(skip)]
    pub native_path: PathBuf,
    pub format: &'static str,
    pub provider: &'static str,
}

#[derive(Debug, Serialize)]
pub struct ConversionEntry {
    pub entry_id: EntryId,
    pub path: String,
    pub kind: EntryKind,
    pub size: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct ConversionReview {
    pub source: ConversionSource,
    pub destination: ConversionDestination,
    /// Source IDs remain scoped to the snapshot in this review.
    pub entries: Vec<ConversionEntry>,
    /// The entries whose path in the new archive is another one, because an
    /// entry before them has theirs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed_names: Vec<ChangedName>,
    /// How many entries have another path in the new archive because theirs
    /// starts at the root of a disk, or has empty, `.` or `..` parts.
    pub relative_paths: u64,
    pub total_bytes: Option<u64>,
    pub effects: Vec<ConversionEffect>,
    /// Additional consent required by this plan. Reviewing the listing reads no additional payload.
    pub blocked_by: Vec<ConversionFeature>,
}

/// Validate and describe a new standalone archive. Input paths must have a
/// resolved spelling and stay inside a folder. The new archive keeps their
/// names, also those that this system cannot hold; the second of two entries
/// with one path gets a number. A link, special file or superseded entry
/// would need a separate transformation, so this review refuses it.
pub fn review_conversion(
    snapshot: &ArchiveSnapshot,
    output: &Path,
    format: ConversionFormat,
    consent: ConversionConsent,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
) -> Result<ConversionReview, ArchiveError> {
    prepare_conversion(snapshot, output, format, consent, limits, cancel).map(|(review, _)| review)
}

/// The opened destination directory and filename examined during review.
/// Keep this handle while asking for approval so the writer cannot silently
/// resolve the reviewed pathname to a different directory.
pub struct ReviewedConversionTarget(DestinationParent);

pub fn prepare_conversion(
    snapshot: &ArchiveSnapshot,
    output: &Path,
    format: ConversionFormat,
    consent: ConversionConsent,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
) -> Result<(ConversionReview, ReviewedConversionTarget), ArchiveError> {
    cancel.check()?;
    let target = conversion_target(output)?;
    let review = review_for_target(snapshot, &target, format, consent, limits, cancel)?;
    Ok((review, ReviewedConversionTarget(target)))
}

fn conversion_target(output: &Path) -> Result<DestinationParent, ArchiveError> {
    let target = DestinationParent::open_file(output, "choose a new archive filename")?;
    target.refuse_stage_name(&target.leaf)?;
    verify_unoccupied(&target)?;
    Ok(target)
}

fn verify_unoccupied(target: &DestinationParent) -> Result<(), ArchiveError> {
    match target.parent.symlink_metadata(&target.leaf) {
        Ok(_) => Err(target.exists_error()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn review_for_target(
    snapshot: &ArchiveSnapshot,
    target: &DestinationParent,
    format: ConversionFormat,
    consent: ConversionConsent,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
) -> Result<ConversionReview, ArchiveError> {
    snapshot.check_backing()?;
    if let Some(reason) = snapshot.session.damage() {
        return Err(ArchiveError::InvalidArchive(reason));
    }
    if let Some(reason) = snapshot.session.unlisted_part() {
        return Err(ArchiveError::Unsupported(format!(
            "conversion cannot include the unlisted part of this source: {reason}"
        )));
    }
    let (provider, output_format) = builtin_registry()
        .descriptors()
        .find_map(|provider| {
            let variant = provider
                .variants
                .iter()
                .find(|variant| variant.id == format.id() && variant.write)?;
            Some((provider, variant))
        })
        .ok_or_else(|| ArchiveError::Unsupported(format!("no writer for {}", format.id())))?;
    let paths = plan_conversion_paths(snapshot, limits, cancel)?;
    let items = snapshot.entries.iter();
    let items = items.filter(|entry| !entry.is_top_folder()).count();
    if paths.entries.len() != items {
        let omitted = items.saturating_sub(paths.entries.len());
        let first = paths
            .skipped
            .iter()
            .find_map(|skip| {
                skip.entry_id.map(|id| {
                    format!(
                        " The first omitted entry is {id} (“{}”, {:?}).",
                        super::escape_display(&skip.path),
                        skip.reason,
                    )
                })
            })
            .unwrap_or_default();
        return Err(ArchiveError::Unsupported(format!(
            "conversion would omit {omitted} source entries.{first}"
        )));
    }
    let capabilities = snapshot.capabilities();
    let properties = snapshot.session.metadata_properties(None);
    let mut has_comments = !snapshot.comment_hex.is_empty()
        || snapshot.session.has_format_header_comment()
        || properties
            .decoded_comment
            .is_some_and(|text| !text.is_empty());
    let mut encrypted_contents = false;
    let mut all_sizes_known = true;
    let mut relative_paths = 0;
    let mut entries = Vec::with_capacity(paths.entries.len());
    for planned in paths.entries {
        cancel.check()?;
        let entry = snapshot
            .entry(planned.entry_id)
            .ok_or(ArchiveError::StaleEntryReference(planned.entry_id))?;
        if entry.link.is_some() || !matches!(entry.kind, EntryKind::File | EntryKind::Directory) {
            return Err(ArchiveError::Unsupported(format!(
                "entry {} requires a link or special-file transformation",
                entry.id
            )));
        }
        relative_paths += u64::from(has_relative_name(entry));
        has_comments |= !entry.raw_comment_hex.is_empty();
        encrypted_contents |= entry.encrypted;
        let size = if entry.kind == EntryKind::Directory {
            if entry.container.size.is_some_and(|size| size != 0) {
                return Err(ArchiveError::Unsupported(format!(
                    "directory entry {} contains data that conversion would omit",
                    entry.id
                )));
            }
            Some(0)
        } else {
            entry.container.size
        };
        all_sizes_known &= size.is_some();
        entries.push(ConversionEntry {
            entry_id: planned.entry_id,
            path: planned.path,
            kind: planned.kind,
            size,
        });
    }
    let source = ConversionSource {
        snapshot_id: snapshot.id.clone(),
        metadata_revision: snapshot.metadata_revision.clone(),
        path: snapshot.source.clone(),
        format: capabilities.format.id.clone(),
        provider: capabilities.provider.clone(),
        volume_count: properties.volume_count.max(
            u32::try_from(snapshot.source_files().len())
                .ok()
                .filter(|&count| count > 1),
        ),
        nested_depth: snapshot
            .location
            .as_ref()
            .map_or(0, super::SourceLocation::depth),
        encrypted_contents,
        encrypted_names: snapshot.names_encrypted(),
        inside_encrypted_layer: snapshot.inside_encrypted_layer(),
        solid_streams_supported: capabilities.format.solid_streams,
        has_solid_entries: entries
            .iter()
            .any(|entry| snapshot.session.solid_group(entry.entry_id).is_some()),
    };
    let permissions_retained = output_format
        .metadata_policy(MetadataOperation::Create)
        .into_iter()
        .flat_map(|policy| policy.groups.iter())
        .flat_map(|group| group.rules.iter())
        .any(|rule| {
            rule.field == MetadataField::Permissions
                && matches!(
                    rule.action,
                    MetadataAction::Preserve | MetadataAction::Transform
                )
        });
    let paths_change = relative_paths > 0 || !paths.changed_names.is_empty();
    let (effects, blocked_by) = conversion_effects(
        &source,
        (format, consent),
        paths_change,
        has_comments,
        permissions_retained,
    );
    Ok(ConversionReview {
        source,
        destination: ConversionDestination {
            path: target.path.to_string_lossy().into_owned(),
            native_path: target.path.clone(),
            format: format.id(),
            provider: &provider.id,
        },
        entries,
        changed_names: paths.changed_names,
        relative_paths,
        total_bytes: all_sizes_known.then_some(paths.total_bytes),
        effects,
        blocked_by,
    })
}

fn conversion_effects(
    source: &ConversionSource,
    (format, consent): (ConversionFormat, ConversionConsent),
    paths_change: bool,
    has_comments: bool,
    permissions_retained: bool,
) -> (Vec<ConversionEffect>, Vec<ConversionFeature>) {
    use ConversionFeature as Feature;
    use MetadataAction as Action;

    let effect = |feature, action, description| ConversionEffect {
        feature,
        action,
        description,
    };
    let mut effects = vec![
        effect(
            Feature::Contents,
            Action::Preserve,
            "Keep every regular file and explicit directory.",
        ),
        effect(
            Feature::Paths,
            Action::Transform,
            if paths_change {
                "Encode the resolved names in the destination format. Some paths change: one that starts at the root of a disk or has empty, . or .. parts is written relative, and the second of two equal ones gets a number."
            } else {
                "Encode the resolved names in the destination format, keeping their spelling and hierarchy."
            },
        ),
        effect(
            Feature::Compression,
            Action::Transform,
            format.compression(),
        ),
        effect(
            Feature::Timestamps,
            Action::Transform,
            if format == ConversionFormat::Tar {
                "Write the recorded UTC modification time in whole seconds. A missing or time-zone-unknown modification time is written as the Unix epoch. Other timestamps are not carried over."
            } else {
                "Carry the recorded UTC modification time at whole-second precision where the destination can represent it. Other timestamps and local times without a known time zone are not carried over."
            },
        ),
        if permissions_retained {
            effect(
                Feature::Permissions,
                Action::Transform,
                "Rebuild ordinary permissions in the destination format. Ownership, ACLs and privileged permission bits are not carried over.",
            )
        } else {
            effect(
                Feature::Permissions,
                Action::Drop,
                "Omit permissions, ownership and ACLs. Files extracted from the output get the permissions of any new file.",
            )
        },
        effect(
            Feature::ExtraMetadata,
            Action::Drop,
            "Do not carry container-specific fields, recovery records or signatures. AppleDouble files with portable names remain ordinary files.",
        ),
    ];
    let mut blocked_by = Vec::new();
    if has_comments {
        effects.push(effect(
            Feature::Comments,
            Action::Drop,
            "Omit archive and entry comments.",
        ));
        if !consent.allow_comment_loss {
            blocked_by.push(Feature::Comments);
        }
    }
    if source.encrypted_contents || source.encrypted_names || source.inside_encrypted_layer {
        effects.push(effect(
            Feature::Encryption,
            Action::Drop,
            "Write readable names and unencrypted data.",
        ));
        if !consent.allow_encryption_loss {
            blocked_by.push(Feature::Encryption);
        }
    }
    if source.volume_count.is_some_and(|count| count > 1) {
        effects.push(effect(
            Feature::Volumes,
            Action::Transform,
            "Write one standalone file.",
        ));
    }
    (effects, blocked_by)
}
