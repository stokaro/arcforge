//! The name that an image has for another file of its disk: a path, or for
//! QEMU a JSON text with options that say which bytes of the file are meant.
use super::ArchiveError;
use serde_json::Value;
use std::collections::BTreeMap;

/// Options that change how fast or how safe QEMU works, and not what it reads.
const HARMLESS: [&str; 11] = [
    "aio",
    "auto-read-only",
    "cache.direct",
    "cache.no-flush",
    "detect-zeroes",
    "discard",
    "force-share",
    "lazy-refcounts",
    "locking",
    "node-name",
    "read-only",
];

/// Another file as an image names it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Stored {
    pub path: String,
    /// The format in the options.
    pub format: Option<String>,
    /// The part of the file that is meant, and the part of that one: where it
    /// starts and how long it is.
    pub windows: Vec<(u64, Option<u64>)>,
    /// The parts of the path. An absolute path has none.
    pub parts: Option<Vec<String>>,
    /// The last part.
    pub name: String,
}

fn unreadable(name: &str) -> ArchiveError {
    ArchiveError::Unsupported(format!(
        "The image names “{name}”, which is not a file name that ArcForge reads."
    ))
}

fn unknown(path: &str, what: &str, option: &str) -> ArchiveError {
    ArchiveError::Unsupported(format!(
        "The image opens “{path}” with the {what} “{option}”, which ArcForge does not support."
    ))
}

impl Stored {
    /// Read the name. `format` is the one that the header has for the file,
    /// which counts more than the one in the options.
    pub fn read(name: &str, format: Option<&str>) -> Result<Self, ArchiveError> {
        let mut stored = match name.strip_prefix("json:") {
            Some(json) => options(name, json, format)?,
            None => Self {
                path: name.strip_prefix("file:").unwrap_or(name).to_owned(),
                ..Self::default()
            },
        };
        if let Some(format) = format {
            stored.format = Some(format.to_owned());
        }
        let path = stored.path.as_str();
        // `nbd:host:10809` or `ssh://host/disk`. One letter is a Windows drive.
        let first = path.split(['/', '\\']).next().unwrap_or_default();
        let drive = first.as_bytes().get(1) == Some(&b':');
        if let Some((protocol, _)) = first.split_once(':')
            && !drive
            && !name.starts_with("file:")
        {
            return Err(unknown(name, "protocol", protocol));
        }
        let windows = path.contains('\\') && !path.contains('/');
        let parts: Vec<String> = path
            .split(|c| c == '/' || windows && c == '\\')
            .filter(|part| !matches!(*part, "" | "."))
            .map(String::from)
            .collect();
        stored.name = match parts.last() {
            Some(last) if last != ".." => last.clone(),
            _ => return Err(unreadable(name)),
        };
        let absolute = path.starts_with('/') || windows && path.starts_with('\\') || drive;
        stored.parts = (!absolute).then_some(parts);
        Ok(stored)
    }

    /// Whether the path goes to a folder above the one of the image.
    pub fn leaves(&self) -> bool {
        self.parts
            .as_ref()
            .is_none_or(|parts| parts.iter().any(|part| part == ".."))
    }

    /// The path from where `folder` starts, for a file that is in that folder
    /// or below it. `folder` is the one of the image with the name.
    pub fn below(&self, folder: &[String]) -> Option<Vec<String>> {
        let mut path = folder.to_vec();
        for part in self.parts.as_ref()? {
            if part != ".." {
                path.push(part.clone());
            } else {
                path.pop()?;
            }
        }
        Some(path)
    }
}

/// The text of `json:{…}`. QEMU reads `{"file": {"filename": …}}` and
/// `{"file.filename": …}` as the same.
fn options(name: &str, json: &str, format: Option<&str>) -> Result<Stored, ArchiveError> {
    let Ok(Value::Object(tree)) = serde_json::from_str(json) else {
        return Err(unreadable(name));
    };
    let mut flat = BTreeMap::new();
    if !flatten("", tree, &mut flat) {
        return Err(unreadable(name));
    }
    // Each `file` holds the layer below, and the last one has the file.
    let mut stored = Stored::default();
    let mut layer = String::new();
    let mut texts = Vec::new();
    loop {
        // The name of a layer that the text does not have.
        let named = format!("{layer}file");
        if flat.contains_key(&named) {
            return Err(unknown(name, "option", &named));
        }
        let below = format!("{layer}file.");
        let last = !flat.keys().any(|key| key.starts_with(&below));
        let driver = flat.remove(&format!("{layer}driver"));
        let driver = match &driver {
            None => None,
            Some(Value::String(driver)) => Some(driver.as_str()),
            Some(_) => return Err(unreadable(name)),
        };
        let top = layer.is_empty();
        let raw = match (top, last, driver) {
            // The bytes of the file without a look at their format.
            (true, true, Some("file")) => {
                stored.format = Some("raw".into());
                false
            }
            (_, true, None | Some("file")) => false,
            (true, false, driver) => {
                stored.format = driver.map(String::from);
                format.or(driver) == Some("raw")
            }
            (false, false, Some("raw")) => true,
            (_, _, driver) => return Err(unknown(name, "driver", driver.unwrap_or("file"))),
        };
        let mut window = (0, None);
        for (option, value) in std::mem::take(&mut flat) {
            let own = option
                .strip_prefix(&layer)
                .filter(|own| last || !own.starts_with("file."));
            match own {
                None => {
                    flat.insert(option, value);
                }
                Some("offset") if raw => {
                    window.0 = size(&value).ok_or_else(|| unknown(name, "option", &option))?;
                }
                Some("size") if raw => {
                    let size = size(&value).ok_or_else(|| unknown(name, "option", &option))?;
                    window.1 = Some(size);
                }
                Some("filename") if last && value.is_string() => {
                    stored.path = value.as_str().unwrap_or_default().to_owned();
                }
                Some(own) if HARMLESS.contains(&own) => {}
                Some(_) => texts.push(option),
            }
        }
        if let Some(option) = texts.first() {
            return Err(unknown(name, "option", option));
        }
        if window != (0, None) {
            stored.windows.insert(0, window);
        }
        if last {
            return Ok(stored);
        }
        layer = below;
    }
}

/// Put the values of `tree` into `flat` by their whole names. A name that is
/// there twice has no meaning.
fn flatten(
    prefix: &str,
    tree: serde_json::Map<String, Value>,
    flat: &mut BTreeMap<String, Value>,
) -> bool {
    tree.into_iter().all(|(key, value)| {
        let key = format!("{prefix}{key}");
        match value {
            Value::Object(tree) => flatten(&format!("{key}."), tree, flat),
            value => flat.insert(key, value).is_none(),
        }
    })
}

/// A number of bytes: a number, or a text such as `1M`.
fn size(value: &Value) -> Option<u64> {
    let Value::String(text) = value else {
        return value.as_u64();
    };
    let digits = text.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let shift = match &text[digits.len()..] {
        "" | "b" | "B" => 0,
        "k" | "K" => 10,
        "m" | "M" => 20,
        "g" | "G" => 30,
        "t" | "T" => 40,
        _ => return None,
    };
    let number: u64 = digits.parse().ok()?;
    number.checked_mul(1 << shift)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_leads_to_a_file_below_the_selected_image_or_out_of_its_folder() {
        let folder = ["old".to_owned()];
        for (name, path, last) in [
            ("base.qcow2", Some("old/base.qcow2"), "base.qcow2"),
            ("./base.qcow2", Some("old/base.qcow2"), "base.qcow2"),
            ("more/base.qcow2", Some("old/more/base.qcow2"), "base.qcow2"),
            ("../base.qcow2", Some("base.qcow2"), "base.qcow2"),
            ("../../base.qcow2", None, "base.qcow2"),
            ("/var/lib/images/base.qcow2", None, "base.qcow2"),
            (r"C:\Disks\base.vmdk", None, "base.vmdk"),
            (r"\\server\disks\base.vmdk", None, "base.vmdk"),
            (r"Disks\base.vmdk", Some("old/Disks/base.vmdk"), "base.vmdk"),
            ("file:base.img", Some("old/base.img"), "base.img"),
            (
                r#"json:{"driver":"raw","file":{"filename":"/x/base.img"}}"#,
                None,
                "base.img",
            ),
        ] {
            let stored = Stored::read(name, None).unwrap();
            let found = stored.below(&folder).map(|path| path.join("/"));
            assert_eq!((found.as_deref(), stored.name.as_str()), (path, last));
        }
        for name in [
            "",
            "/",
            "..",
            "nbd://host/disk",
            "nbd:unix:/run/disk",
            "json:{}",
            "json:[",
            "json:[]",
            r#"json:{"file.filename":"a","file":{"filename":"b"}}"#,
        ] {
            assert!(Stored::read(name, None).is_err(), "{name}");
        }
    }

    #[test]
    fn the_format_of_the_header_counts_more_than_the_options() {
        let name = r#"json:{"driver":"raw","offset":512,"file":{"filename":"a"}}"#;
        let format = |name, format| Stored::read(name, format).map(|stored| stored.format);
        assert_eq!(format(name, None).unwrap().as_deref(), Some("raw"));
        assert_eq!(format(name, Some("raw")).unwrap().as_deref(), Some("raw"));
        assert!(format(name, Some("qcow2")).is_err());
        let name = r#"json:{"driver":"file","filename":"a"}"#;
        assert_eq!(format(name, None).unwrap().as_deref(), Some("raw"));
        let name = r#"json:{"file.filename":"a"}"#;
        assert_eq!(format(name, None).unwrap(), None);
    }
}
