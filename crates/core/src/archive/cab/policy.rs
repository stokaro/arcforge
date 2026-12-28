//! What a new cabinet keeps of its inputs, in every build: the create
//! command names it also where CAB is left out.

use super::super::{
    MetadataAction, MetadataField, MetadataOperation, MetadataPolicy, MetadataRule,
    MetadataRuleGroup, MetadataScope,
};

/// The longest path of a file, in UTF-8.
pub(in crate::archive) const MAX_NAME_BYTES: usize = 255;
/// Why a folder without files is a problem.
pub(in crate::archive) const EMPTY_FOLDER: &str = "is an empty folder, which a CAB cannot include";

/// Why a cabinet cannot hold a file with this path.
pub(in crate::archive) fn name_problem(path: &str) -> Option<String> {
    (path.len() > MAX_NAME_BYTES).then(|| {
        format!("has a path longer than {MAX_NAME_BYTES} UTF-8 bytes, more than a CAB holds")
    })
}

pub const CAB_CREATE_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Create,
    "Writes a single CAB with stored files and their local times. Paths imply their parent folders. Empty folders cannot be included, and permissions are not stored.",
    &[MetadataRuleGroup {
        scope: MetadataScope::DiskInputs,
        rules: &[
            MetadataRule {
                field: MetadataField::ModificationTime,
                action: MetadataAction::Transform,
                description: "Modification times are written in local MS-DOS time with two-second precision. A time before 1980 or after 2107 gets the nearest one.",
            },
            MetadataRule {
                field: MetadataField::Permissions,
                action: MetadataAction::Drop,
                description: "The cabinet does not carry disk permissions.",
            },
        ],
    }],
);
