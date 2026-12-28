//! What extraction, creation and rewriting keep of an image's metadata.

use super::super::{
    MetadataAction, MetadataField, MetadataOperation, MetadataPolicy, MetadataRule,
    MetadataRuleGroup, MetadataScope,
};

/// What extraction leaves out, with or without the files' times.
const LEFT_OUT: MetadataRuleGroup = MetadataRuleGroup {
    scope: MetadataScope::ExtractionOutputs,
    rules: &[
        MetadataRule {
            field: MetadataField::OtherTimes,
            action: MetadataAction::Unsupported,
            description: "Creation and access times are shown in Info and not restored.",
        },
        MetadataRule {
            field: MetadataField::Permissions,
            action: MetadataAction::Unsupported,
            description: "The read-only, hidden, system and other attributes and the short names are shown in Info and not applied.",
        },
        MetadataRule {
            field: MetadataField::OwnershipAndAcls,
            action: MetadataAction::Unsupported,
            description: "Security descriptors (owner, group and access rules) are shown in Info and never applied.",
        },
        MetadataRule {
            field: MetadataField::ExtendedAttributesAndResourceForks,
            action: MetadataAction::Unsupported,
            description: "Alternate data streams are listed in Info, read by a test, and not written.",
        },
        MetadataRule {
            field: MetadataField::LinksAndSpecialFiles,
            action: MetadataAction::Transform,
            description: "Hard links are made again. Symbolic links and junctions are made where their target stays inside the destination. Other reparse points and files encrypted by EFS are left out and reported.",
        },
    ],
};

pub(super) const EXTRACT: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Files and folders get the times of the image and the permissions of any new file or folder.",
    &[LEFT_OUT],
);

pub(super) const EXTRACT_WITH_METADATA: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::ExtractWithMetadata,
    "Restore the recorded modification times on verified files and folders.",
    &[
        MetadataRuleGroup {
            scope: MetadataScope::ExtractionOutputs,
            rules: &[MetadataRule {
                field: MetadataField::ModificationTime,
                action: MetadataAction::Preserve,
                description: "Restore the recorded UTC modification time after verification, in whole seconds.",
            }],
        },
        LEFT_OUT,
    ],
);
