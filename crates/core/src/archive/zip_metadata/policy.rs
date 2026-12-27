//! ZIP metadata policy shared by the recorded rules and ZIP operations.

use super::super::metadata_policy::{
    MetadataAction::{Drop, Preserve, Transform, Unsupported},
    MetadataField::{
        Comments, ExtendedAttributesAndResourceForks, ExtraFields, LinksAndSpecialFiles,
        ModificationTime, OtherTimes, OwnershipAndAcls, Permissions,
    },
    MetadataOperation::{ConvertFilenames, Create, Extract, ExtractWithMetadata, Rewrite, Update},
    MetadataPolicy, MetadataRule, MetadataRuleGroup,
    MetadataScope::{
        ConvertedEntries, DiskInputs, ExtractionOutputs, ReplacedEntries, RetainedEntries,
    },
};

pub(in crate::archive) const EXPLICIT_DIRECTORY_PERMISSIONS: bool = cfg!(any(
    target_os = "macos",
    target_os = "linux",
    target_os = "freebsd"
));
pub(in crate::archive) const EXPLICIT_DIRECTORY_TIME: bool =
    EXPLICIT_DIRECTORY_PERMISSIONS || cfg!(windows);

pub(in crate::archive) const fn can_restore_permissions(directory: bool) -> bool {
    cfg!(unix) && (!directory || EXPLICIT_DIRECTORY_PERMISSIONS)
}

/// The permissions of the archive without the set-user-ID, set-group-ID and
/// sticky bits.
pub(in crate::archive) const fn safe_extraction_mode(source_mode: u32) -> u32 {
    source_mode & 0o777
}

#[derive(Clone, Copy)]
pub(in crate::archive) enum RewritableExtra {
    Structure,
    TimeOrOwnership,
    Unicode,
}

/// Whether `tail`, the bytes after the last whole extra field, is the zero
/// padding that zipalign leaves when it aligns the data of an Android
/// package (APK, AAR): one to three zero bytes, too short to be a field.
/// Any other short tail is damage.
pub(in crate::archive) fn is_alignment_tail(tail: &[u8]) -> bool {
    tail.len() < 4 && tail.iter().all(|&byte| byte == 0)
}

/// The ID of an extra field that only takes room, with an alignment and then
/// zero bytes for its data.
pub(in crate::archive) const PADDING_FIELD: u16 = 0xa11e;

/// Whether a whole extra field, header included, only takes room: zipalign's
/// padding, which has ID 0 and nothing but zero bytes, or a [`PADDING_FIELD`],
/// with which ArcForge keeps room in a header. It has a meaning only where
/// it stands, so a rewrite, which moves the data, drops it.
pub(in crate::archive) fn is_alignment_field(field: &[u8]) -> bool {
    let zeros = |bytes: &[u8]| bytes.iter().all(|&byte| byte == 0);
    match field {
        [low, high, _, _, data @ ..] if [*low, *high] == PADDING_FIELD.to_le_bytes() => {
            zeros(data.get(2..).unwrap_or_default())
        }
        field => zeros(field),
    }
}

/// Only the known position-independent fields and regenerated structure
/// can travel to a rewritten ZIP. Unknown fields keep the rewrite blocked.
pub(in crate::archive) const fn rewritable_extra(id: u16) -> Option<RewritableExtra> {
    match id {
        0x0001 | 0x9901 => Some(RewritableExtra::Structure),
        0x000a | 0x5455 | 0x5855 | 0x7855 | 0x7875 => Some(RewritableExtra::TimeOrOwnership),
        0x6375 | 0x7075 => Some(RewritableExtra::Unicode),
        _ => None,
    }
}

/// Disk inputs, with what becomes of their links.
macro_rules! disk_inputs {
    ($links:expr) => {
        MetadataRuleGroup {
            scope: DiskInputs,
            rules: &[
                MetadataRule {
                    field: ModificationTime,
                    action: Transform,
                    description: "Store UTC whole seconds and local DOS pairs. DOS time has two-second precision and gets the nearest time from 1980 to 2107; a time before 1970 or after January 2038 has its UTC value in the NTFS field. Missing times remain absent.",
                },
                MetadataRule {
                    field: Permissions,
                    action: Transform,
                    description: if cfg!(unix) {
                        "Store POSIX permission bits. Strip set-user-ID, set-group-ID, and sticky bits."
                    } else {
                        "Store a portable ZIP mode based on the disk read-only flag."
                    },
                },
                MetadataRule {
                    field: OtherTimes,
                    action: Unsupported,
                    description: "Access, creation, and other disk times stay on disk.",
                },
                MetadataRule {
                    field: OwnershipAndAcls,
                    action: Unsupported,
                    description: "Ownership and ACLs stay on disk.",
                },
                MetadataRule {
                    field: ExtendedAttributesAndResourceForks,
                    action: Unsupported,
                    description: "Extended attributes, alternate streams, and resource forks stay on disk.",
                },
                $links,
                MetadataRule {
                    field: Comments,
                    action: Unsupported,
                    description: "Disk inputs do not supply ZIP comments.",
                },
            ],
        }
    };
}

/// Disk inputs added to an existing archive.
const DISK: MetadataRuleGroup = disk_inputs!(MetadataRule {
    field: LinksAndSpecialFiles,
    action: Unsupported,
    description: "Skip symbolic links and special files. Store hard-linked regular files as independent entries.",
});

/// Disk inputs of a new archive.
const CREATED_DISK: MetadataRuleGroup = disk_inputs!(MetadataRule {
    field: LinksAndSpecialFiles,
    action: Preserve,
    description: "Symbolic links are stored as links with their target, read without following them; a target that is absolute or leads out of the archive is stored with a warning. Skip special files. Store hard-linked regular files as independent entries.",
});

const UNVERIFIED_EXTRA: MetadataRule = MetadataRule {
    field: ExtraFields,
    action: Unsupported,
    description: "An unverified extra field blocks rewriting the record.",
};

const RETAINED: MetadataRuleGroup = MetadataRuleGroup {
    scope: RetainedEntries,
    rules: &[
        MetadataRule {
            field: ModificationTime,
            action: Preserve,
            description: "Keep the stored modification times on retained records.",
        },
        MetadataRule {
            field: Permissions,
            action: Preserve,
            description: "Keep external ZIP attributes on retained records.",
        },
        MetadataRule {
            field: Comments,
            action: Preserve,
            description: "Keep entry and archive comment bytes unless an explicit edit changes them.",
        },
        MetadataRule {
            field: ExtraFields,
            action: Preserve,
            description: "Keep supported time, ownership, and Unicode fields that describe the retained record.",
        },
        MetadataRule {
            field: ExtraFields,
            action: Transform,
            description: "Rebuild structural ZIP64 fields to describe the output, and the AES field of data that is encrypted anew.",
        },
        MetadataRule {
            field: ExtraFields,
            action: Drop,
            description: "Remove Unicode fields superseded by an explicit rename or conversion.",
        },
        UNVERIFIED_EXTRA,
        MetadataRule {
            field: LinksAndSpecialFiles,
            action: Preserve,
            description: "Keep a symbolic link's record and stored target as they are, also when it is renamed, moved or copied.",
        },
        MetadataRule {
            field: LinksAndSpecialFiles,
            action: Unsupported,
            description: "Rewriting records for special files is unsupported.",
        },
    ],
};

const REPLACED: MetadataRuleGroup = MetadataRuleGroup {
    scope: ReplacedEntries,
    rules: &[
        MetadataRule {
            field: ModificationTime,
            action: Transform,
            description: "Use the reviewed disk modification time, when available.",
        },
        MetadataRule {
            field: Permissions,
            action: Transform,
            description: "Update the POSIX mode or the legacy read-only bit according to the retained creator.",
        },
        MetadataRule {
            field: Comments,
            action: Preserve,
            description: "Keep the existing entry comment unless an explicit conversion changes it.",
        },
        MetadataRule {
            field: ExtraFields,
            action: Drop,
            description: "Remove old content-dependent time and ownership fields. The preview identifies fields in each header.",
        },
        UNVERIFIED_EXTRA,
    ],
};

const CONVERTED: MetadataRuleGroup = MetadataRuleGroup {
    scope: ConvertedEntries,
    rules: &[
        MetadataRule {
            field: Comments,
            action: Transform,
            description: "Write the explicitly chosen UTF-8 representation of the entry comment.",
        },
        MetadataRule {
            field: ExtraFields,
            action: Drop,
            description: "Remove superseded Unicode Path and Comment fields. The preview identifies their source headers.",
        },
    ],
};

pub(in crate::archive) const EXTRACT_SHARED: MetadataRuleGroup = MetadataRuleGroup {
    scope: ExtractionOutputs,
    rules: &[
        MetadataRule {
            field: OtherTimes,
            action: Unsupported,
            description: "Use filesystem times for creation, access, and other timestamps.",
        },
        MetadataRule {
            field: OwnershipAndAcls,
            action: Unsupported,
            description: "Use destination ownership and inherited ACLs.",
        },
        MetadataRule {
            field: ExtendedAttributesAndResourceForks,
            action: Unsupported,
            description: "Archive extended attributes and resource forks stay in the archive. AppleDouble entries extract as ordinary files.",
        },
        MetadataRule {
            field: Comments,
            action: Unsupported,
            description: "Entry and archive comments stay in the archive.",
        },
        MetadataRule {
            field: LinksAndSpecialFiles,
            action: Transform,
            description: "Create a symbolic link whose target stays inside the destination, after the files. Refuse an absolute or escaping target and write nothing in its place. Link a hard link to its file from the same extraction, or write it as a copy. Devices, FIFOs and sockets are never created: extraction skips each one and reports it. Other special entries block extraction.",
        },
    ],
};

pub(in crate::archive) const EXTRACT_DEFAULT: MetadataRuleGroup = MetadataRuleGroup {
    scope: ExtractionOutputs,
    rules: &[
        MetadataRule {
            field: ModificationTime,
            action: Transform,
            description: "Give files and new folders the time of the archive in whole seconds, where the destination can store it. A date without a time zone is taken for the local time of this computer.",
        },
        MetadataRule {
            field: Permissions,
            action: if cfg!(unix) { Transform } else { Drop },
            description: if cfg!(unix) {
                "Give files and folders the permissions of the archive, less the umask and without the set-user-ID, set-group-ID and sticky bits. Where the archive has none, they get those of any new file or folder."
            } else {
                "Use destination permissions instead of archive modes."
            },
        },
    ],
};

const EXTRACT_TIME: MetadataRule = MetadataRule {
    field: ModificationTime,
    action: Transform,
    description: if EXPLICIT_DIRECTORY_TIME {
        "Restore UTC whole seconds on files and newly created explicit directories where the destination supports it. A DOS-only date is taken for the local time of this computer."
    } else {
        "Restore UTC whole seconds on files. A DOS-only date is taken for the local time of this computer. Directory times stay at filesystem defaults."
    },
};

const EXTRACT_PERMISSIONS: MetadataRule = MetadataRule {
    field: Permissions,
    action: if can_restore_permissions(false) {
        Transform
    } else {
        Unsupported
    },
    description: if can_restore_permissions(true) {
        "Restore the exact permission bits on files and newly created explicit directories where supported, whatever the umask is. Remove the set-user-ID, set-group-ID and sticky bits."
    } else if can_restore_permissions(false) {
        "Restore the exact permission bits on files only, whatever the umask is. Remove the set-user-ID, set-group-ID and sticky bits."
    } else {
        "Use destination permissions. POSIX modes from the archive cannot be restored on this platform."
    },
};

pub(in crate::archive) const EXTRACT_SELECTED: MetadataRuleGroup = MetadataRuleGroup {
    scope: ExtractionOutputs,
    rules: &[EXTRACT_TIME, EXTRACT_PERMISSIONS],
};

/// For a format that has times and no permissions of Unix, or none that are
/// restored.
pub(in crate::archive) const RESTORE_TIMES: MetadataPolicy = MetadataPolicy::new(
    ExtractWithMetadata,
    "Modification times can be restored. A time without a time zone is taken for the local time of this computer.",
    &[MetadataRuleGroup {
        scope: ExtractionOutputs,
        rules: &[
            EXTRACT_TIME,
            MetadataRule {
                field: Permissions,
                action: Unsupported,
                description: "Use destination permissions.",
            },
        ],
    }],
);

/// For a format that has times and permissions of Unix.
pub(in crate::archive) const RESTORE_TIMES_AND_PERMISSIONS: MetadataPolicy = MetadataPolicy::new(
    ExtractWithMetadata,
    if can_restore_permissions(false) {
        "Modification times and the exact permission bits can be restored. A time without a time zone is taken for the local time of this computer."
    } else {
        "Modification times can be restored. A time without a time zone is taken for the local time of this computer. The destination supplies permissions."
    },
    &[EXTRACT_SELECTED],
);

const EXTRACT_RECOVERED: MetadataRuleGroup = MetadataRuleGroup {
    scope: ExtractionOutputs,
    rules: &[
        EXTRACT_TIME,
        MetadataRule {
            field: Permissions,
            action: Unsupported,
            description: "Permissions are unknown because the central directory is unavailable.",
        },
    ],
};

pub(in crate::archive) const CREATE_POLICY: MetadataPolicy = MetadataPolicy::new(
    Create,
    "ZIP stores modification times, basic permissions and symbolic links. Ownership, ACLs, extended attributes, and resource forks stay on disk.",
    &[CREATED_DISK],
);

const UPDATE_POLICY: MetadataPolicy = MetadataPolicy::new(
    Update,
    "New and replaced entries use reviewed disk times and basic permissions. Disk extended attributes and resource forks stay on disk.",
    &[RETAINED, DISK, REPLACED],
);

pub(in crate::archive) const REWRITE_POLICY: MetadataPolicy = MetadataPolicy::new(
    Rewrite,
    "Save retains supported ZIP metadata except where the requested edits change it.",
    &[RETAINED, DISK, REPLACED, CONVERTED],
);

const CONVERSION_POLICY: MetadataPolicy = MetadataPolicy::new(
    ConvertFilenames,
    "Conversion updates selected name and comment representations. Other supported ZIP metadata stays with the retained records.",
    &[RETAINED, CONVERTED],
);

const EXTRACT_POLICY: MetadataPolicy = MetadataPolicy::new(
    Extract,
    "Files and folders get the times and permissions of the ZIP, less the umask. Archive comments and extended metadata stay in the ZIP.",
    &[EXTRACT_DEFAULT, EXTRACT_SHARED],
);

const EXTRACT_WITH_METADATA_POLICY: MetadataPolicy = MetadataPolicy::new(
    ExtractWithMetadata,
    if can_restore_permissions(false) {
        "Supported times and permissions can be restored. Archive comments and extended metadata stay in the ZIP."
    } else {
        "Supported times can be restored. The destination supplies permissions. Archive comments and extended metadata stay in the ZIP."
    },
    &[EXTRACT_SELECTED, EXTRACT_SHARED],
);

pub(in crate::archive) const ZIP_METADATA_POLICIES: &[MetadataPolicy] = &[
    CREATE_POLICY,
    UPDATE_POLICY,
    REWRITE_POLICY,
    CONVERSION_POLICY,
    EXTRACT_POLICY,
    EXTRACT_WITH_METADATA_POLICY,
];

pub(in crate::archive) const RECOVERED_METADATA_POLICIES: &[MetadataPolicy] = &[
    EXTRACT_POLICY,
    MetadataPolicy::new(
        ExtractWithMetadata,
        "Recovered entries can restore supported times. Permissions are unknown without the central directory.",
        &[EXTRACT_RECOVERED, EXTRACT_SHARED],
    ),
];
