//! Debian packages: an `ar` archive with a control and a data TAR (format
//! 2.0), and the format before it (0.93x), two lines and two TARs.
//!
//! From deb(5), deb-old(5) and deb-control(5) of dpkg (docs/packages.md).

use std::collections::HashMap;
use std::sync::Arc;

use super::super::stream::StreamFormat;
use super::super::tar::part::{self, TarPart};
use super::super::{ArchiveError, FormatDetail};
use super::ar;
use super::cpio::finish_part;
use super::digest::{Algorithm, Check, Recorded};
use super::input::{Layer, Part, Window};
use super::model::{Contents, Item, PACKAGE_DATA, Section};
use super::opening::Opening;

/// The most of the `control` file that is read for Info.
const MAX_CONTROL: u64 = 1024 * 1024;

/// The scripts dpkg runs, which ArcForge only shows.
const SCRIPTS: [&[u8]; 5] = [b"preinst", b"postinst", b"prerm", b"postrm", b"config"];

/// Whether `prefix` starts an `ar` archive whose first member says that it
/// is a Debian package.
pub(super) fn is_package(prefix: &[u8]) -> bool {
    prefix.starts_with(ar::MAGIC)
        && prefix.get(8..24).is_some_and(|name| {
            let name = name.strip_prefix(b"debian-binary").unwrap_or_default();
            !name.is_empty() && name.iter().all(|&byte| matches!(byte, b' ' | b'/'))
        })
}

/// The control member's length and the data's start, for the format before
/// `ar`: a version line `0.93…` and the length on a line of its own.
pub(super) fn old_format(prefix: &[u8]) -> Option<(String, u64, u64)> {
    let mut lines = prefix.splitn(3, |&byte| byte == b'\n');
    let (version, length, rest) = (lines.next()?, lines.next()?, lines.next()?);
    let digits = |text: &[u8]| !text.is_empty() && text.iter().all(u8::is_ascii_digit);
    if version.len() > 16
        || !version.strip_prefix(b"0.9").is_some_and(digits)
        || length.len() > 18
        || !digits(length)
        // What follows is the control member, which is compressed.
        || !rest.starts_with(&[0x1f, 0x8b])
    {
        return None;
    }
    let control = std::str::from_utf8(length).ok()?.parse().ok()?;
    let start = (version.len() + length.len() + 2) as u64;
    Some((
        String::from_utf8_lossy(version).into_owned(),
        start,
        control,
    ))
}

/// The decoder a member's name asks for: `data.tar.xz`. dpkg goes by the
/// name too.
fn layers(name: &[u8], stem: &[u8]) -> Option<Result<Vec<Layer>, String>> {
    let suffix = name.strip_prefix(stem)?;
    Some(Ok(match suffix {
        b"" => Vec::new(),
        b".gz" => vec![Layer::Stream(StreamFormat::Gzip)],
        b".xz" => vec![Layer::Stream(StreamFormat::Xz)],
        b".zst" => vec![Layer::Stream(StreamFormat::Zstd)],
        b".bz2" => vec![Layer::Stream(StreamFormat::Bzip2)],
        b".lzma" => vec![Layer::Stream(StreamFormat::LzmaAlone)],
        [b'.', other @ ..] => return Some(Err(String::from_utf8_lossy(other).into_owned())),
        _ => return None,
    }))
}

fn invalid(message: impl Into<String>) -> ArchiveError {
    ArchiveError::InvalidArchive(message.into())
}

pub(super) fn open(opening: &Opening<'_>) -> Result<Contents, ArchiveError> {
    let mut contents = Contents::default();
    let whole = Window {
        start: 0,
        length: opening.length,
    };
    contents.parts.push(Part::stored(whole));
    let folder: Arc<str> = PACKAGE_DATA.into();
    // Each with the member as it is stored, to list when it cannot be read.
    let mut control: Option<(Part, Option<Item>)> = None;
    let mut data: Option<(Part, Option<Item>)> = None;
    let mut others = Vec::new();
    if let Some((version, start, length)) = old_format(&opening.head) {
        let first = Window::new(start, length, opening.length)
            .ok_or_else(|| invalid("the package ends inside its control member"))?;
        let rest = Window {
            start: first.end(),
            length: opening.length - first.end(),
        };
        contents.fact("Package format", format!("{version} (before 2.0)"));
        for (window, member) in [(first, &mut control), (rest, &mut data)] {
            let head = opening.read(Window {
                length: window.length.min(6),
                ..window
            })?;
            let mut part = Part::encoded(
                window,
                StreamFormat::from_signature(&head)
                    .map(Layer::Stream)
                    .into_iter()
                    .collect(),
            );
            part.name = format!("bytes {} to {}", window.start, window.end());
            *member = Some((part, None));
        }
    } else {
        let mut input = opening.open(&contents.parts[0])?;
        if !opening.head.starts_with(ar::MAGIC) {
            return Err(ArchiveError::InvalidArchive(
                "a Debian package requires an ordinary ar archive".into(),
            ));
        }
        let listing = ar::list(opening, input.input())?;
        let mut members = listing.members.iter();
        let version = members
            .next()
            .filter(|member| member.name == b"debian-binary")
            .ok_or_else(|| invalid("the package does not start with debian-binary"))?;
        let text = opening.read(Window {
            length: version.data.length.min(64),
            ..version.data
        })?;
        let text = String::from_utf8_lossy(&text);
        if text.lines().count() != 1 {
            // Info shows the version, which is all the member has as a rule.
            others.push(version.item(0));
        }
        let number = text.lines().next().unwrap_or_default();
        if number.split('.').next() != Some("2") {
            return Err(ArchiveError::Unsupported(format!(
                "Debian package format {number} is newer than format 2, which ArcForge reads"
            )));
        }
        contents.fact("Package format", number.to_owned());
        let mut signatures = Vec::new();
        for member in members {
            // The first of each is the one dpkg reads.
            let (stem, taken) = if member.name.starts_with(b"control.tar") {
                (&b"control.tar"[..], &mut control)
            } else {
                (&b"data.tar"[..], &mut data)
            };
            match layers(&member.name, stem) {
                Some(Ok(layers)) if taken.is_none() => {
                    let mut part = Part::encoded(member.data, layers);
                    part.name = String::from_utf8_lossy(&member.name).into_owned();
                    *taken = Some((part, Some(member.item(0))));
                    continue;
                }
                Some(Err(suffix)) => {
                    let name = String::from_utf8_lossy(&member.name).into_owned();
                    contents.warnings.push(format!(
                        "{name} uses the compression “{suffix}”, which ArcForge does not read: the member is listed as it is."
                    ));
                    contents
                        .unlisted
                        .get_or_insert_with(|| format!("{name} holds files that are not listed"));
                }
                Some(Ok(_)) => contents.warnings.push(format!(
                    "A second {} follows the first one and is listed as it is.",
                    String::from_utf8_lossy(&member.name)
                )),
                None => {}
            }
            if member.name.starts_with(b"_gpg") {
                signatures.push(String::from_utf8_lossy(&member.name).into_owned());
            }
            if !member.is_table() {
                others.push(member.item(0));
            }
        }
        if let Some(damage) = listing.damage {
            contents.damaged(format!("the package is damaged: {damage}"));
        }
        contents.fact(
            "Signature",
            if signatures.is_empty() {
                "None in the file".to_owned()
            } else {
                format!("Present, not checked ({})", signatures.join(", "))
            },
        );
    }
    let unread = contents.unlisted.is_some() || contents.damage.is_some();
    if (control.is_none() || data.is_none()) && !unread {
        return Err(invalid("the package has no control or no data member"));
    }
    let mut digests = HashMap::new();
    let mut control_section = None;
    if let Some((part, item)) = control {
        match list(opening, &mut contents, part, "control member") {
            Ok(tar) => {
                digests = read_control(opening, &mut contents, &tar)?;
                control_section = Some(tar);
            }
            Err(ArchiveError::InvalidArchive(reason)) => {
                contents.damaged(reason);
                others.extend(item);
            }
            Err(error) => return Err(error),
        }
    }
    let mut data_section = None;
    if let Some((part, item)) = data {
        match list(opening, &mut contents, part, "data member") {
            Ok(tar) => data_section = Some(tar),
            // With neither of the two this is no package that can be read.
            Err(ArchiveError::InvalidArchive(reason)) if control_section.is_some() => {
                contents.damaged(reason);
                others.extend(item);
            }
            Err(error) => return Err(error),
        }
    }
    // The files the package installs come first, then its own data.
    if let Some((part, tar)) = data_section {
        let mut listed = HashMap::new();
        if !digests.is_empty() {
            for member in 0..tar.len() {
                if member % 1024 == 0 {
                    opening.cancel.check()?;
                }
                if let Some(digest) = digests.remove(&tar.name(member)?) {
                    listed.insert(member, Check::Digest(digest));
                }
            }
        }
        if !listed.is_empty() {
            contents.checks.push(format!(
                "A test compares {} files with the package's md5sums list. Extraction does not, as dpkg does not.",
                listed.len()
            ));
        }
        contents.sections.push(Section::Tar {
            part,
            tar: Box::new(tar),
            folder: None,
            listed,
        });
    }
    if let Some((part, tar)) = control_section {
        contents.sections.push(Section::Tar {
            part,
            tar: Box::new(tar),
            folder: Some(Arc::clone(&folder)),
            listed: HashMap::new(),
        });
    }
    contents.sections.push(Section::Items(
        others
            .into_iter()
            .map(|item| item.inside(&folder))
            .collect(),
    ));
    contents
        .checks
        .push("Signatures are reported, never checked.".into());
    Ok(contents)
}

/// List the TAR in `part`, and keep the part.
fn list(
    opening: &Opening<'_>,
    contents: &mut Contents,
    mut part: Part,
    what: &str,
) -> Result<(usize, TarPart), ArchiveError> {
    let decoded = !part.is_stored();
    let mut input = opening.open(&part)?;
    let (window, length) = (part.window, opening.length);
    let tar = TarPart::list(
        input.input(),
        (opening.metadata_left(), opening.members_left()),
        &mut |source, tar, members| {
            use super::super::{OpenPhase, OpenProgress};
            opening.progress.report(
                OpenProgress {
                    entries: members,
                    ..OpenProgress::bytes(OpenPhase::Reading, source.min(length), Some(length))
                }
                .decoded(if decoded { tar } else { 0 }, None),
            );
        },
    )
    .map_err(|error| match error {
        ArchiveError::InvalidArchive(reason) => {
            invalid(format!("the {what} cannot be read: {reason}"))
        }
        other => other,
    })?;
    opening.count_members(tar.len() as u64)?;
    if let Some(damage) = tar.damage() {
        contents.damaged(format!(
            "the {what} is damaged after {} entries: {damage}",
            tar.len()
        ));
    } else if tar.cut() {
        contents.warnings.push(format!(
            "The {what} has no end marker, so its end may be cut off."
        ));
        contents
            .unlisted
            .get_or_insert_with(|| format!("the {what} has no end marker"));
    }
    part.end = tar.end();
    finish_part(
        opening,
        contents,
        &mut part,
        &mut input,
        what,
        tar.len() > 0,
    )?;
    let compression = match part.layers.last() {
        None => "None".to_owned(),
        Some(layer) if part.covered => {
            format!("{}, whose check a test compares", layer.label())
        }
        Some(layer) => format!("{}, without a check", layer.label()),
    };
    contents.facts.push(FormatDetail::new(
        if what.starts_with("control") {
            "Control member"
        } else {
            "Data member"
        },
        format!("TAR ({}), compression: {compression}", tar.variant()),
    ));
    debug_assert!(window.end() <= length);
    contents.parts.push(part);
    Ok((contents.parts.len() - 1, tar))
}

/// Read what Info shows from the control TAR, and the MD5 digests of the
/// package's `md5sums` list by path.
fn read_control(
    opening: &Opening<'_>,
    contents: &mut Contents,
    (part, tar): &(usize, TarPart),
) -> Result<HashMap<Vec<u8>, Recorded>, ArchiveError> {
    let mut scripts = Vec::new();
    let mut digests = HashMap::new();
    let mut control = None;
    for member in 0..tar.len() {
        let name = tar.name(member)?;
        let Some(data) = tar.data(member)? else {
            continue;
        };
        let load = |size| opening.load(&contents.parts[*part], data.offset, size);
        match name.as_slice() {
            b"control" => control = Some(load(data.size.min(MAX_CONTROL))?),
            b"md5sums" => {
                let text = load(data.size)?;
                for line in text.split(|&byte| byte == b'\n') {
                    // 32 digits, two spaces or a space and a star, a path.
                    let Some((digest, path)) = line
                        .split_at_checked(32)
                        .filter(|(_, path)| path.len() > 2 && path.starts_with(b" "))
                    else {
                        continue;
                    };
                    let digest = std::str::from_utf8(digest)
                        .ok()
                        .and_then(|digest| Recorded::from_hex(Algorithm::Md5, digest));
                    if let Some(digest) = digest {
                        let path = part::trim_current(&path[2..]);
                        let path = path.strip_prefix(b"/").unwrap_or(path);
                        digests.insert(path.to_vec(), digest);
                    }
                }
            }
            name if SCRIPTS.contains(&name) => {
                scripts.push(String::from_utf8_lossy(name).into_owned());
            }
            _ => {}
        }
    }
    let fields = control
        .as_deref()
        .map(|text| paragraph(&String::from_utf8_lossy(text)))
        .unwrap_or_default();
    if fields.is_empty() {
        contents
            .warnings
            .push("The package has no readable control file, so Info cannot describe it.".into());
    }
    let mut facts = Vec::new();
    for (field, label) in [
        ("package", "Name"),
        ("version", "Version"),
        ("architecture", "Architecture"),
        ("description", "Description"),
        ("maintainer", "Maintainer"),
        ("source", "Source package"),
        ("section", "Section"),
        ("priority", "Priority"),
        ("homepage", "Homepage"),
        ("essential", "Essential"),
        ("multi-arch", "Multi-Arch"),
        ("pre-depends", "Pre-depends"),
        ("depends", "Depends"),
        ("recommends", "Recommends"),
        ("suggests", "Suggests"),
        ("enhances", "Enhances"),
        ("breaks", "Breaks"),
        ("conflicts", "Conflicts"),
        ("replaces", "Replaces"),
        ("provides", "Provides"),
    ] {
        if let Some((_, value)) = fields.iter().find(|(name, _)| name == field) {
            facts.push(FormatDetail::new(label, value.clone()));
        }
        if field == "architecture"
            && let Some((_, size)) = fields.iter().find(|(name, _)| name == "installed-size")
        {
            facts.push(FormatDetail::new("Installed size", format!("{size} KiB")));
        }
    }
    if !scripts.is_empty() {
        facts.push(FormatDetail::new(
            "Scripts",
            format!("{} (shown, never run)", scripts.join(", ")),
        ));
    }
    facts.append(&mut contents.facts);
    contents.facts = facts;
    Ok(digests)
}

/// The fields of the first paragraph of a control file, with lower-case
/// names. A line that starts with a space continues the field before it.
fn paragraph(text: &str) -> Vec<(String, String)> {
    let mut fields: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            if fields.is_empty() {
                continue;
            }
            break;
        }
        if line.starts_with('#') {
            continue;
        }
        if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = fields.last_mut() {
                let line = line.trim();
                value.push('\n');
                // A dot alone stands for an empty line.
                value.push_str(if line == "." { "" } else { line });
            }
        } else if let Some((name, value)) = line.split_once(':') {
            fields.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
    }
    fields
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_paragraphs_join_continued_lines() {
        let fields = paragraph(
            "Package: a\nDescription: short\n first\n .\n second\nVersion: 1:2-3\n\nPackage: b\n",
        );
        assert_eq!(
            fields,
            [
                ("package".to_owned(), "a".to_owned()),
                (
                    "description".to_owned(),
                    "short\nfirst\n\nsecond".to_owned()
                ),
                ("version".to_owned(), "1:2-3".to_owned()),
            ]
        );
    }

    #[test]
    fn only_the_old_version_lines_are_the_old_format() {
        assert_eq!(
            old_format(b"0.939000\n12\n\x1f\x8b\x08"),
            Some(("0.939000".to_owned(), 12, 12))
        );
        for other in [
            &b"0.939000\n12\nplain"[..],
            b"0.939000\n-1\n\x1f\x8b\x08",
            b"0.939000\n\n\x1f\x8b\x08",
            b"1.0\n12\n\x1f\x8b\x08",
            b"0.9\n12\n\x1f\x8b\x08",
        ] {
            assert_eq!(old_format(other), None, "{other:?}");
        }
    }
}
