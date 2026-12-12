//! Review a format conversion before decoding payloads or creating output.

use std::{io, path::Path};

use serde::Serialize;

use super::destination::DestinationParent;
use super::extraction::plan_conversion_paths;
use super::{
    ArchiveError, ArchiveSnapshot, CancellationToken, EntryId, EntryKind, ExtractionLimits,
    MetadataAction, MetadataField, MetadataOperation, builtin_registry,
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
pub struct ConversionSource<'a> {
    pub snapshot_id: &'a str,
    pub metadata_revision: &'a str,
    pub path: &'a str,
    pub format: &'a str,
    pub provider: &'a str,
    pub volume_count: Option<u32>,
    pub nested_depth: usize,
    pub encrypted_contents: bool,
    pub encrypted_names: bool,
    pub inside_encrypted_layer: bool,
    pub solid_streams_supported: bool,
}

#[derive(Debug, Serialize)]
pub struct ConversionDestination {
    pub path: String,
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
pub struct ConversionReview<'a> {
    pub source: ConversionSource<'a>,
    pub destination: ConversionDestination,
    /// Source IDs remain scoped to the snapshot in this review.
    pub entries: Vec<ConversionEntry>,
    pub total_bytes: Option<u64>,
    pub effects: Vec<ConversionEffect>,
    /// Additional consent required by this plan. No payload was decoded.
    pub blocked_by: Vec<ConversionFeature>,
}

/// Validate and describe a new standalone archive. Input paths must have a
/// resolved, portable spelling. A link, special file or superseded entry
/// would need a separate transformation, so this review refuses it.
pub fn review_conversion<'a>(
    snapshot: &'a ArchiveSnapshot,
    output: &Path,
    format: ConversionFormat,
    consent: ConversionConsent,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
) -> Result<ConversionReview<'a>, ArchiveError> {
    cancel.check()?;
    snapshot.check_backing()?;
    let target = DestinationParent::open_file(output, "choose a new archive filename")?;
    target.refuse_stage_name(&target.leaf)?;
    match target.parent.symlink_metadata(&target.leaf) {
        Ok(_) => return Err(target.exists_error()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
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
    if paths.entries.len() != snapshot.entries.len() {
        return Err(ArchiveError::Unsupported(
            "the archive has entries that its reader omits from extraction; they cannot be silently omitted in a conversion".into(),
        ));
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
        has_comments |= !entry.raw_comment_hex.is_empty();
        encrypted_contents |= entry.encrypted;
        let size = if entry.kind == EntryKind::Directory {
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
        snapshot_id: &snapshot.id,
        metadata_revision: &snapshot.metadata_revision,
        path: &snapshot.source,
        format: &capabilities.format.id,
        provider: &capabilities.provider,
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
    let (effects, blocked_by) =
        conversion_effects(&source, format, consent, has_comments, permissions_retained);
    Ok(ConversionReview {
        source,
        destination: ConversionDestination {
            path: target.path.to_string_lossy().into_owned(),
            format: format.id(),
            provider: &provider.id,
        },
        entries,
        total_bytes: all_sizes_known.then_some(paths.total_bytes),
        effects,
        blocked_by,
    })
}

fn conversion_effects(
    source: &ConversionSource<'_>,
    format: ConversionFormat,
    consent: ConversionConsent,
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
            "Encode the resolved names in the destination format, keeping their spelling and hierarchy.",
        ),
        effect(
            Feature::Compression,
            Action::Transform,
            format.compression(),
        ),
        effect(
            Feature::Timestamps,
            Action::Transform,
            "Rebuild timestamps in the destination format. Other timestamps and timestamps without a known time zone may be lost.",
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
                "Omit permissions, ownership and ACLs. Extraction of the output uses destination defaults.",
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
