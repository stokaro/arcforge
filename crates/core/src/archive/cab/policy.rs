//! What a new cabinet keeps of its inputs, in every build: the create
//! command names it also where CAB is left out.

use super::super::{
    MetadataAction, MetadataField, MetadataOperation, MetadataPolicy, MetadataRule,
    MetadataRuleGroup, MetadataScope,
};

pub const CAB_CREATE_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Create,
    "Writes a single CAB with stored files. Paths imply their parent folders. Empty folders cannot be included.",
    &[MetadataRuleGroup {
        scope: MetadataScope::DiskInputs,
        rules: &[
            MetadataRule {
                field: MetadataField::ModificationTime,
                action: MetadataAction::Transform,
                description: "Representable modification times are written in local MS-DOS time with two-second precision.",
            },
            MetadataRule {
                field: MetadataField::Permissions,
                action: MetadataAction::Drop,
                description: "The cabinet does not carry disk permissions.",
            },
        ],
    }],
);
