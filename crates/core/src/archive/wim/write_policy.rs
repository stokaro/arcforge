//! What a new WIM keeps of its inputs and what a save keeps of the image, in
//! every build: the create command names it also where WIM is left out.

use super::super::{
    MetadataAction, MetadataField, MetadataOperation, MetadataPolicy, MetadataRule,
    MetadataRuleGroup, MetadataScope,
};

const DISK_INPUTS: &[MetadataRule] = &[
    MetadataRule {
        field: MetadataField::ModificationTime,
        action: MetadataAction::Preserve,
        description: "Stored in UTC in steps of 100 nanoseconds. The creation and access times get the same value.",
    },
    MetadataRule {
        field: MetadataField::Permissions,
        action: MetadataAction::Drop,
        description: "A file gets the Archive attribute and a folder none. What applies the image gives both its own defaults.",
    },
    MetadataRule {
        field: MetadataField::OwnershipAndAcls,
        action: MetadataAction::Drop,
        description: "No security descriptor is stored.",
    },
    MetadataRule {
        field: MetadataField::LinksAndSpecialFiles,
        action: MetadataAction::Unsupported,
        description: "Only regular files and folders can be added. Files with the same data share it.",
    },
];

pub const WIM_CREATE_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Create,
    "Writes one image with an integrity table, named after the file. Names must be ones Windows allows. Permissions, owners and links are not stored.",
    &[MetadataRuleGroup {
        scope: MetadataScope::DiskInputs,
        rules: DISK_INPUTS,
    }],
);

pub const WIM_UPDATE_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Update,
    "Files and folders from disk are written as Create writes them, compressed with the method the WIM names.",
    &[MetadataRuleGroup {
        scope: MetadataScope::DiskInputs,
        rules: DISK_INPUTS,
    }],
);

pub const WIM_REWRITE_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Rewrite,
    "Save copies kept data and every image the edit does not touch as they are stored, and checks the copy. An edited image gets a new file tree. Data the edit leaves without a user is dropped, and data another image uses stays.",
    &[
        MetadataRuleGroup {
            scope: MetadataScope::RetainedEntries,
            rules: &[
                MetadataRule {
                    field: MetadataField::ModificationTime,
                    action: MetadataAction::Preserve,
                    description: "Each kept entry keeps its modification, creation and access times.",
                },
                MetadataRule {
                    field: MetadataField::Permissions,
                    action: MetadataAction::Preserve,
                    description: "Attributes are kept, and so is the short name. A renamed entry loses its short name, which Windows makes from the long one.",
                },
                MetadataRule {
                    field: MetadataField::OwnershipAndAcls,
                    action: MetadataAction::Preserve,
                    description: "Every security descriptor of the image is kept.",
                },
                MetadataRule {
                    field: MetadataField::ExtendedAttributesAndResourceForks,
                    action: MetadataAction::Preserve,
                    description: "Alternate data streams are kept, and so are the records ArcForge does not read, such as object IDs.",
                },
                MetadataRule {
                    field: MetadataField::LinksAndSpecialFiles,
                    action: MetadataAction::Preserve,
                    description: "Hard links, symbolic links, junctions and other reparse points are kept.",
                },
            ],
        },
        MetadataRuleGroup {
            scope: MetadataScope::ReplacedEntries,
            rules: &[
                MetadataRule {
                    field: MetadataField::ModificationTime,
                    action: MetadataAction::Transform,
                    description: "A replaced file takes the modification time of the file from disk and keeps its creation and access times.",
                },
                MetadataRule {
                    field: MetadataField::Permissions,
                    action: MetadataAction::Preserve,
                    description: "It keeps its attributes, short name, security descriptor and alternate data streams.",
                },
                MetadataRule {
                    field: MetadataField::LinksAndSpecialFiles,
                    action: MetadataAction::Transform,
                    description: "It is no longer a hard link of the other names the file had: those keep the old data.",
                },
            ],
        },
    ],
);
