//! The registry values a per-user registration writes, as data, so every
//! OS can test them. `windows::register` applies and removes them.
//!
//! Everything lives under the current user's hive: the COM class, the
//! preview handler list entry, and one association per archive extension
//! under `SystemFileAssociations`, which Explorer consults for every file
//! with that extension whatever program opens it. The extensions' ProgIDs
//! and default programs are never touched.

use arcforge_core::archive::support::{SupportOperation, support_report};

use crate::CLSID;

/// The preview host surrogate, `prevhost.exe`, that runs the handler out
/// of Explorer's process.
pub const APP_ID: &str = "{6d2b5079-2f0b-48dd-ab7f-97cec514d30b}";

/// The shell extension key Explorer looks up for a preview handler.
pub const PREVIEW_HANDLER_SHELLEX: &str = "{8895b1c6-b41f-4c1c-a562-0d564250836f}";

pub const DISPLAY_NAME: &str = "ArcForge archive preview";

/// The extensions the handler previews, as Explorer spells them: every
/// eligible extension of a format this build lists, and those of the packages that
/// hold one, such as an APK (#1053), lowercase, with its dot,
/// sorted and without repeats. `afc formats` shows the same
/// formats as readable. Explorer looks a file up by its last extension
/// only, so `.tar.gz` is `.gz`; the format records list single extensions.
pub fn extensions() -> Vec<String> {
    // Keep regsvr32 and the MSI aligned. Opening a document from inside
    // ArcForge gives us no ownership of its Windows shell integration.
    let reserved = include_str!("../../../release/windows/reserved-types.txt");
    let report = support_report();
    let previewed: Vec<_> = report
        .formats
        .iter()
        .filter(|format| {
            arcforge_core::archive::support::read_by_preview_hosts(format.record)
                && format
                    .record
                    .operation(SupportOperation::List)
                    .is_some_and(|list| list.status.offered())
                && !format
                    .unavailable_here
                    .iter()
                    .any(|unavailable| unavailable.operation == SupportOperation::List)
        })
        .map(|format| format.record)
        .collect();
    let packages = report
        .packages
        .iter()
        .filter(|package| previewed.iter().any(|record| record.id == package.format))
        .flat_map(|package| package.extensions);
    let mut extensions: Vec<String> = previewed
        .iter()
        .flat_map(|record| record.extensions)
        .chain(packages)
        .filter(|extension| {
            !extension.is_empty()
                && !reserved
                    .lines()
                    .any(|name| extension.eq_ignore_ascii_case(name))
                && extension
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
        })
        .map(|extension| format!(".{}", extension.to_ascii_lowercase()))
        .collect();
    extensions.sort();
    extensions.dedup();
    extensions
}

/// The key paths a registration uses, relative to the current user's hive.
#[derive(Clone, Copy, Debug)]
pub struct Roots<'a> {
    /// Where classes live: `Software\Classes`.
    pub classes: &'a str,
    /// The list of preview handlers.
    pub handlers: &'a str,
}

/// The real locations.
pub const USER: Roots<'static> = Roots {
    classes: r"Software\Classes",
    handlers: r"Software\Microsoft\Windows\CurrentVersion\PreviewHandlers",
};

/// One string value: the default value when `name` is None.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Value {
    pub key: String,
    pub name: Option<&'static str>,
    pub data: String,
}

impl Roots<'_> {
    /// The COM class key, which belongs to ArcForge alone.
    pub fn class_key(&self) -> String {
        format!(r"{}\CLSID\{CLSID}", self.classes)
    }

    /// The key that names the preview handler for `extension`.
    pub fn association_key(&self, extension: &str) -> String {
        format!(
            r"{}\SystemFileAssociations\{extension}\shellex\{PREVIEW_HANDLER_SHELLEX}",
            self.classes
        )
    }

    /// The keys above `association_key` that a registration may have
    /// created, innermost first; removal deletes each only when empty.
    pub fn association_parents(&self, extension: &str) -> [String; 3] {
        [
            format!(
                r"{}\SystemFileAssociations\{extension}\shellex",
                self.classes
            ),
            format!(r"{}\SystemFileAssociations\{extension}", self.classes),
            format!(r"{}\SystemFileAssociations", self.classes),
        ]
    }

    /// The values of the COM class and the preview handler list that a
    /// registration of the DLL at `dll` writes. Each extension's
    /// association is written apart, see [`Self::association_key`].
    pub fn values(&self, dll: &str) -> Vec<Value> {
        let class = self.class_key();
        vec![
            Value {
                key: class.clone(),
                name: None,
                data: DISPLAY_NAME.to_owned(),
            },
            Value {
                key: class.clone(),
                name: Some("DisplayName"),
                data: DISPLAY_NAME.to_owned(),
            },
            Value {
                key: class.clone(),
                name: Some("AppID"),
                data: APP_ID.to_owned(),
            },
            Value {
                key: format!(r"{class}\InprocServer32"),
                name: None,
                data: dll.to_owned(),
            },
            Value {
                key: format!(r"{class}\InprocServer32"),
                name: Some("ThreadingModel"),
                data: "Apartment".to_owned(),
            },
            Value {
                key: self.handlers.to_owned(),
                name: Some(CLSID),
                data: DISPLAY_NAME.to_owned(),
            },
        ]
    }
}

/// Whether a registry value names ArcForge's handler. Registry GUIDs are
/// compared without case.
pub fn names_handler(data: &str) -> bool {
    data.trim().eq_ignore_ascii_case(CLSID)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_registration_writes_only_arcforge_keys() {
        let values = USER.values(r"C:\ArcForge\arcforge_preview.dll");
        let keys: Vec<(&str, Option<&str>, &str)> = values
            .iter()
            .map(|value| (value.key.as_str(), value.name, value.data.as_str()))
            .collect();
        let class = r"Software\Classes\CLSID\{204aa67f-c8c6-40db-b501-418ea1aa8498}";
        let server =
            r"Software\Classes\CLSID\{204aa67f-c8c6-40db-b501-418ea1aa8498}\InprocServer32";
        assert_eq!(
            keys,
            [
                (class, None, "ArcForge archive preview"),
                (class, Some("DisplayName"), "ArcForge archive preview"),
                (
                    class,
                    Some("AppID"),
                    "{6d2b5079-2f0b-48dd-ab7f-97cec514d30b}"
                ),
                (server, None, r"C:\ArcForge\arcforge_preview.dll"),
                (server, Some("ThreadingModel"), "Apartment"),
                (
                    r"Software\Microsoft\Windows\CurrentVersion\PreviewHandlers",
                    Some("{204aa67f-c8c6-40db-b501-418ea1aa8498}"),
                    "ArcForge archive preview"
                ),
            ]
        );
        assert_eq!(
            USER.association_key(".zip"),
            r"Software\Classes\SystemFileAssociations\.zip\shellex\{8895b1c6-b41f-4c1c-a562-0d564250836f}"
        );
    }

    #[test]
    fn only_eligible_listed_formats_get_explorer_previews() {
        let extensions = extensions();
        for listed in [
            ".zip", ".7z", ".rar", ".tar", ".tgz", ".txz", ".gz", ".bz2", ".xz", ".zst", ".cab",
            ".cue", ".nrg", ".mds", ".isz", ".lha", ".lzh", ".arj", ".apk", ".xapk", ".apks",
            ".apkm",
        ] {
            assert!(
                extensions.iter().any(|extension| extension == listed),
                "{listed}: {extensions:?}"
            );
        }
        // File types that are ZIP inside but are not offered as archives,
        // and the BIN and MDF files a CUE sheet or MDS descriptor reads,
        // keep the previews their own programs give.
        for absent in [
            ".msi", ".msm", ".iso", ".vhd", ".vhdx", ".chm", ".eml", ".mhtml", ".bin", ".mdf",
            ".docx", ".jar", ".aab", ".rar5", ".txt", ".",
        ] {
            assert!(
                !extensions.iter().any(|extension| extension == absent),
                "{absent}"
            );
        }
        for extension in &extensions {
            assert!(extension.starts_with('.'), "{extension}");
            assert!(!extension[1..].contains('.'), "{extension}");
            assert_eq!(extension, &extension.to_ascii_lowercase());
            assert!(
                arcforge_core::archive::support::opens_extension(&extension[1..]),
                "{extension}"
            );
        }
        let mut sorted = extensions.clone();
        sorted.dedup();
        assert_eq!(sorted, extensions);
    }

    #[test]
    fn the_handler_is_recognized_in_any_case() {
        assert!(names_handler("{204AA67F-C8C6-40DB-B501-418EA1AA8498}"));
        assert!(names_handler(" {204aa67f-c8c6-40db-b501-418ea1aa8498}"));
        assert!(!names_handler("{8895b1c6-b41f-4c1c-a562-0d564250836f}"));
        assert!(!names_handler(""));
    }

    #[test]
    fn removal_prunes_parents_innermost_first() {
        let roots = Roots {
            classes: r"Software\Test\Classes",
            handlers: r"Software\Test\Handlers",
        };
        assert_eq!(
            roots.association_parents(".zip"),
            [
                r"Software\Test\Classes\SystemFileAssociations\.zip\shellex".to_owned(),
                r"Software\Test\Classes\SystemFileAssociations\.zip".to_owned(),
                r"Software\Test\Classes\SystemFileAssociations".to_owned(),
            ]
        );
    }
}
