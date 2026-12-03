//! Names outside ASCII (#410). Readers on Windows take a RAR name without a
//! Unicode form in the OEM code page, so each format gets one stored archive
//! holding only files with such names, and no links, and every reader's names
//! are compared with the source's.

use std::collections::BTreeMap;
use std::path::Path;

use rars::{ArchiveVersion, Builder};
use serde::Serialize;

use crate::util::{Entry, Result, fresh_dir, sha256_bytes};
use crate::{Outcome, Tools, read, write};

/// Latin-1 letters and signs, which the OEM and ANSI code pages hold,
/// Cyrillic, CJK and a character outside the BMP. None has a canonical
/// decomposition: libarchive on macOS gives back names it decodes in NFD.
pub const NAMES: [&str; 4] = [
    "Straße £½.txt",
    "Привет, мир.txt",
    "日本語の名前.txt",
    "😀 smile.txt",
];

/// Every format rars writes that 7-Zip and libarchive read; neither reads
/// RAR 1.4. Stored, since libarchive does not decode RAR 1.5 and 2.0
/// compression.
const FORMATS: [(ArchiveVersion, &str); 5] = [
    (ArchiveVersion::Rar15, "n-rar15"),
    (ArchiveVersion::Rar20, "n-rar20"),
    (ArchiveVersion::Rar29, "n-rar29"),
    (ArchiveVersion::Rar50, "n-rar50"),
    (ArchiveVersion::Rar70, "n-rar70"),
];

#[derive(Serialize)]
pub struct ReaderResult {
    /// `same`: the source's names and contents. `garbled`: a name that is
    /// not in the source, such as one read in the wrong code page.
    /// `missing`: no wrong name, but some left out. `differ`: the right
    /// names with other contents. `fails`: nothing given back.
    pub result: &'static str,
    /// The names the reader gave back.
    pub names: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Serialize)]
pub struct Row {
    pub id: &'static str,
    pub written: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Whether the format has a Unicode name field: RAR 2.9 and later.
    pub unicode: bool,
    /// Names rars says it writes as legacy bytes with no Unicode form.
    pub non_ascii_legacy_names: Vec<String>,
    pub readers: BTreeMap<&'static str, ReaderResult>,
}

fn contents(name: &str) -> Vec<u8> {
    format!("{name}\n").into_bytes()
}

fn expected() -> BTreeMap<String, Entry> {
    NAMES
        .iter()
        .map(|name| {
            let bytes = contents(name);
            let entry = Entry::File {
                size: bytes.len() as u64,
                sha256: sha256_bytes(&bytes),
            };
            (name.to_string(), entry)
        })
        .collect()
}

fn classify(outcome: &Outcome, expected: &BTreeMap<String, Entry>) -> ReaderResult {
    let mut notes: Vec<String> = outcome.error.iter().cloned().collect();
    let extra: Vec<_> = outcome
        .entries
        .keys()
        .filter(|name| !expected.contains_key(*name))
        .collect();
    let mut missing = 0;
    let mut wrong = 0;
    for (name, entry) in expected {
        match outcome.entries.get(name) {
            None => {
                missing += 1;
                notes.push(format!("missing {name}"));
            }
            Some(found) if found != entry => {
                wrong += 1;
                notes.push(format!("{name}: {found:?} instead of {entry:?}"));
            }
            Some(_) => {}
        }
    }
    notes.extend(extra.iter().map(|name| format!("extra {name}")));
    let result = if !extra.is_empty() {
        "garbled"
    } else if wrong > 0 {
        "differ"
    } else if outcome.entries.is_empty() {
        "fails"
    } else if missing > 0 {
        "missing"
    } else {
        "same"
    };
    ReaderResult {
        result,
        names: outcome.entries.keys().cloned().collect(),
        notes,
    }
}

fn build(
    format: ArchiveVersion,
    id: &str,
    out: &Path,
) -> std::result::Result<(Builder, std::path::PathBuf), rars::Error> {
    let mut builder = Builder::new(format).store(true);
    for (index, name) in NAMES.iter().enumerate() {
        let mtime = rars::Timestamp::from_unix_seconds(1_715_000_000 + 2 * index as i64);
        builder.add_bytes(name.as_bytes().to_vec(), contents(name), Some(mtime), None)?;
    }
    let path = out.join(format!("{id}.rar"));
    builder.write_to_path(&path, None)?;
    Ok((builder, path))
}

pub fn run(tools: &Tools, out: &Path) -> Result<Vec<Row>> {
    let work = fresh_dir(&out.join("names"))?;
    let archives = fresh_dir(&work.join("archives"))?;
    let dest = work.join("extract");
    let expected = expected();
    let mut rows = Vec::new();
    for (format, id) in FORMATS {
        let mut row = Row {
            id,
            written: false,
            error: None,
            unicode: !matches!(format, ArchiveVersion::Rar15 | ArchiveVersion::Rar20),
            non_ascii_legacy_names: Vec::new(),
            readers: BTreeMap::new(),
        };
        let path = match build(format, id, &archives) {
            Ok((builder, path)) => {
                row.written = true;
                row.non_ascii_legacy_names = builder
                    .non_ascii_legacy_names()
                    .map(|name| String::from_utf8_lossy(name).into_owned())
                    .collect();
                path
            }
            Err(error) => {
                row.error = Some(read::describe(&error));
                println!(
                    "{id:<34} not written: {}",
                    row.error.as_deref().unwrap_or("")
                );
                rows.push(row);
                continue;
            }
        };
        let own = read::rars_read(std::slice::from_ref(&path), None);
        row.readers.insert("rars", classify(&own, &expected));
        for tool in [&tools.unrar, &tools.sevenzip, &tools.bsdtar]
            .into_iter()
            .flatten()
        {
            let (outcome, _) = write::extract(tool, &path, None, &dest)?;
            row.readers.insert(tool.name, classify(&outcome, &expected));
        }
        println!(
            "{id:<34} {}",
            row.readers
                .iter()
                .map(|(name, result)| format!("{name}:{}", result.result))
                .collect::<Vec<_>>()
                .join(" ")
        );
        rows.push(row);
    }
    Ok(rows)
}

/// What the Windows legs check (#410): in each format with a Unicode name
/// field, every reader in `readers` was found and gives back the source's
/// names. The one exception is bsdtar: Windows's `tar.exe` leaves out names
/// its code page cannot hold even in RAR 5, whose names are always UTF-8, so
/// it may leave out the names it leaves out of the RAR 5 archive, as long as it
/// garbles none. RAR 1.5 and 2.0 have no Unicode name field; their results are
/// recorded, not required.
pub fn unmet(rows: &[Row], readers: &str) -> Vec<String> {
    if !rows.iter().any(|row| row.unicode) {
        return vec!["the names section did not run".into()];
    }
    let rar5 = rows.iter().find(|row| row.id == "n-rar50");
    let mut unmet = Vec::new();
    for row in rows.iter().filter(|row| row.unicode) {
        if !row.written {
            unmet.push(format!("{}: not written", row.id));
            continue;
        }
        for reader in readers.split(',').filter(|reader| !reader.is_empty()) {
            let Some(result) = row.readers.get(reader) else {
                unmet.push(format!("{}/{reader}: reader not found", row.id));
                continue;
            };
            let as_in_rar5 = reader == "bsdtar"
                && result.result == "missing"
                && rar5
                    .and_then(|rar5| rar5.readers.get(reader))
                    .is_some_and(|rar5| rar5.names == result.names);
            if result.result != "same" && !as_in_rar5 {
                unmet.push(format!(
                    "{}/{reader}: {} ({})",
                    row.id,
                    result.result,
                    result.notes.join("; ")
                ));
            }
        }
    }
    unmet
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(names: &[&str]) -> Outcome {
        let expected = expected();
        Outcome {
            ok: true,
            error: None,
            entries: names
                .iter()
                .map(|name| {
                    let entry = expected.get(*name).cloned().unwrap_or(Entry::File {
                        size: 0,
                        sha256: String::new(),
                    });
                    (name.to_string(), entry)
                })
                .collect(),
        }
    }

    fn row(id: &'static str, unicode: bool, readers: &[(&'static str, &[&str])]) -> Row {
        Row {
            id,
            written: true,
            error: None,
            unicode,
            non_ascii_legacy_names: Vec::new(),
            readers: readers
                .iter()
                .map(|(reader, names)| (*reader, classify(&outcome(names), &expected())))
                .collect(),
        }
    }

    /// Two names 7-Zip and `tar.exe` give back from the RAR 2.0 archive on
    /// Windows, read in code page 437.
    const OEM: [&str; 2] = ["Stra├ƒe ┬ú┬╜.txt", "╨ƒ╤Ç╨╕╨▓╨╡╤é, ╨╝╨╕╤Ç.txt"];

    #[test]
    fn readers_are_classified_by_the_names_they_give_back() {
        let result = |names: &[&str]| classify(&outcome(names), &expected()).result;
        assert_eq!(result(&NAMES), "same");
        assert_eq!(result(&OEM), "garbled");
        assert_eq!(result(&NAMES[..1]), "missing");
        assert_eq!(result(&[]), "fails");
        let mut changed = outcome(&NAMES);
        changed.entries.insert(NAMES[0].into(), Entry::Dir);
        assert_eq!(classify(&changed, &expected()).result, "differ");
    }

    #[test]
    fn the_windows_check_requires_every_name_where_a_unicode_field_exists() {
        let rows = [
            row("n-rar20", false, &[("7z", &OEM), ("bsdtar", &OEM)]),
            row("n-rar29", true, &[("7z", &NAMES), ("bsdtar", &NAMES[..1])]),
            row("n-rar50", true, &[("7z", &NAMES), ("bsdtar", &NAMES[..1])]),
        ];
        assert_eq!(unmet(&rows, "7z,bsdtar"), Vec::<String>::new());
        assert_eq!(unmet(&[], "7z"), ["the names section did not run"]);
        assert_eq!(
            unmet(&rows, "7z,bsdtar,unrar"),
            [
                "n-rar29/unrar: reader not found",
                "n-rar50/unrar: reader not found"
            ]
        );

        let rows = [
            row("n-rar29", true, &[("7z", &OEM), ("bsdtar", &NAMES[..1])]),
            row(
                "n-rar50",
                true,
                &[("7z", &NAMES[..2]), ("bsdtar", &NAMES[..2])],
            ),
        ];
        let unmet = unmet(&rows, "7z,bsdtar");
        assert_eq!(unmet.len(), 3, "{unmet:?}");
        assert!(unmet[0].starts_with("n-rar29/7z: garbled"), "{unmet:?}");
        assert!(unmet[1].starts_with("n-rar29/bsdtar: missing"), "{unmet:?}");
        assert!(unmet[2].starts_with("n-rar50/7z: missing"), "{unmet:?}");
    }
}
