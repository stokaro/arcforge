//! The registry values a per-user registration writes, as data, so every
//! OS can test them. `windows::register` applies and removes them.
//!
//! Everything lives under the current user's hive: the COM class, the
//! preview handler list entry, and the `.zip` association under
//! `SystemFileAssociations`, which Explorer consults for every `.zip` file
//! whatever program opens it. The `.zip` ProgID and the default program are
//! never touched.

use crate::CLSID;

/// The preview host surrogate, `prevhost.exe`, that runs the handler out
/// of Explorer's process.
pub const APP_ID: &str = "{6d2b5079-2f0b-48dd-ab7f-97cec514d30b}";

/// The shell extension key Explorer looks up for a preview handler.
pub const PREVIEW_HANDLER_SHELLEX: &str = "{8895b1c6-b41f-4c1c-a562-0d564250836f}";

pub const DISPLAY_NAME: &str = "ArcForge archive preview";

/// The extensions the handler previews: only ZIP archives can be read from
/// the stream Explorer lends.
pub const EXTENSIONS: [&str; 1] = [".zip"];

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

    /// Every value a registration of the DLL at `dll` writes.
    pub fn values(&self, dll: &str) -> Vec<Value> {
        let class = self.class_key();
        let mut values = vec![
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
        ];
        values.extend(EXTENSIONS.iter().map(|extension| Value {
            key: self.association_key(extension),
            name: None,
            data: CLSID.to_owned(),
        }));
        values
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
    fn a_registration_writes_only_arcforge_keys_and_the_zip_association() {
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
                (
                    r"Software\Classes\SystemFileAssociations\.zip\shellex\{8895b1c6-b41f-4c1c-a562-0d564250836f}",
                    None,
                    "{204aa67f-c8c6-40db-b501-418ea1aa8498}"
                ),
            ]
        );
        // Nothing touches the extension's ProgID or the default program.
        assert!(
            values
                .iter()
                .all(|value| !value.key.starts_with(r"Software\Classes\.zip"))
        );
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
