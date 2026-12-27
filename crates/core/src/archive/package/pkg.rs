//! Flat macOS installer packages: a XAR whose members are a component
//! package (`Payload`, `Scripts`, `Bom` and `PackageInfo`), or a product
//! with component packages in folders and a `Distribution` file.
//!
//! The layout is the one `pkgbuild`, `productbuild` and `pkgutil` write and
//! read; Apple documents the tools and not the files (docs/packages.md).

mod payload;
use super::super::tar::input::TarInput;
use std::collections::HashSet;
use std::sync::Arc;

use super::super::stream::StreamFormat;
use super::super::{ArchiveError, FormatDetail};
use super::apple;
use super::cpio::{self, finish_part, note_end};
use super::input::{Frame, Layer, Part, PartDigest};
use super::model::{Body, Contents, Item, Kind, PACKAGE_DATA, Section};
use super::opening::Opening;
use super::xar::{self, Toc};
use super::xml::{self, Step};

/// Whether a member with this name at the top of a XAR makes it a package.
pub(super) fn marks_package(name: &str) -> bool {
    matches!(name, "PackageInfo" | "Distribution")
}

/// The most of a package's XML files that is read for Info.
const MAX_XML: u64 = 16 * 1024 * 1024;

/// What `PackageInfo` says.
#[derive(Debug, Default)]
struct Info {
    identifier: Option<String>,
    version: Option<String>,
    location: String,
    kilobytes: Option<String>,
    files: Option<String>,
    scripts: Vec<String>,
}

fn package_info(text: &[u8]) -> Result<Info, ArchiveError> {
    let mut info = Info::default();
    let mut path: Vec<String> = Vec::new();
    xml::read(text, "PackageInfo", &mut |step| {
        match step {
            Step::Open(name, attributes) => {
                let text = |name| attributes.get(name).map(ToOwned::to_owned);
                match (path.last().map(String::as_str), name) {
                    (None, "pkg-info") => {
                        info.identifier = text("identifier");
                        info.version = text("version");
                        info.location = text("install-location").unwrap_or_default();
                    }
                    (None, _) => {
                        return Err(ArchiveError::InvalidArchive(
                            "PackageInfo is not one of a package".into(),
                        ));
                    }
                    (Some("pkg-info"), "payload") => {
                        info.kilobytes = text("installKBytes");
                        info.files = text("numberOfFiles");
                    }
                    (Some("scripts"), name) => info.scripts.push(name.to_owned()),
                    _ => {}
                }
                path.push(name.to_owned());
            }
            Step::Close(..) => {
                path.pop();
            }
        }
        Ok(())
    })?;
    Ok(info)
}

/// What `Distribution` says: the title and the architectures it is for.
#[derive(Debug, Default)]
struct Product {
    title: Option<String>,
    identifier: Option<String>,
    version: Option<String>,
    architectures: Option<String>,
}

fn distribution(text: &[u8]) -> Result<Product, ArchiveError> {
    let mut product = Product::default();
    let mut depth = 0_usize;
    xml::read(text, "Distribution", &mut |step| {
        match step {
            Step::Open(name, attributes) => {
                let text = |name| attributes.get(name).map(ToOwned::to_owned);
                match (depth, name) {
                    (1, "options") => product.architectures = text("hostArchitectures"),
                    (1, "product") => {
                        product.identifier = text("id");
                        product.version = text("version");
                    }
                    _ => {}
                }
                depth += 1;
            }
            Step::Close(name, text) => {
                depth -= 1;
                if depth == 1 && name == "title" && !text.is_empty() {
                    product.title = Some(text.to_owned());
                }
            }
        }
        Ok(())
    })?;
    Ok(product)
}

/// The folder a component installs to, as the path of an entry.
fn folder_of(location: &str) -> Arc<str> {
    let mut folder = String::new();
    for part in location.split('/') {
        if !matches!(part, "" | ".") {
            folder.push_str(part);
            folder.push('/');
        }
    }
    folder.into()
}

/// How a component's archive is stored, from the first bytes it has after
/// the XAR's own encoding.
fn archive_layers(head: &[u8]) -> Result<Vec<Layer>, &'static str> {
    if cpio::looks_like_header(head) || apple::raw(head) {
        Ok(Vec::new())
    } else if let Some(frame) = Frame::of(head) {
        Ok(vec![Layer::Apple(frame)])
    } else if let Some(format) = StreamFormat::from_signature(head) {
        Ok(vec![Layer::Stream(format)])
    } else {
        Err("a form ArcForge does not know")
    }
}

pub(super) fn open(opening: &Opening<'_>) -> Result<Contents, ArchiveError> {
    let toc = xar::table(opening)?;
    let mut contents = Contents::default();
    let find = |path: &[u8]| toc.files.iter().position(|file| file.path == path);
    if find(b"PackageInfo").is_none() && find(b"Distribution").is_none() {
        return Err(ArchiveError::InvalidArchive(
            "the XAR archive has no PackageInfo and no Distribution".into(),
        ));
    }
    let product = find(b"Distribution")
        .map(|file| read_xml(opening, &toc, file).and_then(|text| distribution(&text)));
    let product = describe_failure(&mut contents, "Distribution", product)?;
    // A component's folder, with a slash at the end, and its PackageInfo.
    let components: Vec<(Vec<u8>, usize)> = toc
        .files
        .iter()
        .enumerate()
        .filter_map(|(at, file)| {
            let folder = file.path.strip_suffix(b"PackageInfo")?;
            let top = folder.iter().filter(|&&byte| byte == b'/').count() <= 1;
            (top && (folder.is_empty() || folder.ends_with(b"/"))).then(|| (folder.to_vec(), at))
        })
        .collect();
    let mut infos = Vec::new();
    // Members shown as the files in them, not as they are.
    let mut expanded: HashSet<usize> = HashSet::new();
    let mut payloads = Vec::new();
    let mut scripts = Vec::new();
    for (folder, at) in &components {
        let shown = String::from_utf8_lossy(folder).into_owned();
        let text = read_xml(opening, &toc, *at).and_then(|text| package_info(&text));
        let info = describe_failure(&mut contents, &format!("{shown}PackageInfo"), Some(text))?
            .unwrap_or_default();
        for (name, target, list) in [
            ("Payload", folder_of(&info.location), &mut payloads),
            (
                "Scripts",
                format!("{PACKAGE_DATA}{shown}Scripts/").into(),
                &mut scripts,
            ),
        ] {
            let Some(at) = find(&[folder, name.as_bytes()].concat()) else {
                continue;
            };
            let what = format!("{shown}{name}");
            if let Some(items) = expand(opening, &mut contents, &toc, at, &what, &target)? {
                expanded.insert(at);
                list.push(Section::Items(items));
            }
        }
        infos.push(info);
    }
    describe(&mut contents, product.as_ref(), &infos);
    toc.describe(&mut contents);
    contents.sections.append(&mut payloads);
    let own: Arc<str> = PACKAGE_DATA.into();
    let members = toc.items(opening, &mut contents, &|at| !expanded.contains(&at));
    contents.sections.push(Section::Items(
        members.into_iter().map(|item| item.inside(&own)).collect(),
    ));
    contents.sections.append(&mut scripts);
    Ok(contents)
}

/// Damage in a description is no reason to refuse the files: warn instead.
fn describe_failure<T>(
    contents: &mut Contents,
    what: &str,
    read: Option<Result<T, ArchiveError>>,
) -> Result<Option<T>, ArchiveError> {
    match read {
        None => Ok(None),
        Some(Ok(value)) => Ok(Some(value)),
        Some(Err(ArchiveError::InvalidArchive(reason) | ArchiveError::Unsupported(reason))) => {
            contents.warnings.push(format!(
                "{what} cannot be read, so Info does not describe it: {reason}"
            ));
            Ok(None)
        }
        Some(Err(error)) => Err(error),
    }
}

/// The content of one of the package's XML files.
fn read_xml(opening: &Opening<'_>, toc: &Toc, at: usize) -> Result<Vec<u8>, ArchiveError> {
    let file = &toc.files[at];
    let invalid = |message: &str| ArchiveError::InvalidArchive(message.to_owned());
    let size = file.data.as_ref().map_or(0, |data| data.size);
    if size > MAX_XML {
        return Err(invalid("it is too large for what it is"));
    }
    let window = file
        .window(toc.heap, opening.length)
        .ok_or_else(|| invalid("its data is not in the file"))?;
    let part = Part::encoded(window, file.layers(opening, window)?);
    opening.load(&part, 0, size)
}

/// List the CPIO or Apple Archive in a member. `None` when the member is not one that
/// ArcForge reads: it then stays as it is, with a warning.
fn expand(
    opening: &Opening<'_>,
    contents: &mut Contents,
    toc: &Toc,
    at: usize,
    what: &str,
    folder: &Arc<str>,
) -> Result<Option<Vec<Item>>, ArchiveError> {
    let file = &toc.files[at];
    let mut keep = |reason: String| {
        contents.warnings.push(format!(
            "{what} {reason}: it is listed as it is, in {PACKAGE_DATA}."
        ));
        contents
            .unlisted
            .get_or_insert_with(|| format!("{what} holds files that are not listed"));
        Ok(None)
    };
    let Some(data) = file.data.as_ref().filter(|data| data.size > 0) else {
        return Ok(None);
    };
    let Some(window) = file.window(toc.heap, opening.length) else {
        return keep("is outside the file".into());
    };
    let outer = match file.layers(opening, window) {
        Ok(layers) => layers,
        Err(ArchiveError::Unsupported(reason)) => return keep(format!("cannot be read: {reason}")),
        Err(error) => return Err(error),
    };
    let head = match opening.load(&Part::encoded(window, outer.clone()), 0, data.size.min(128)) {
        Ok(head) => head,
        Err(ArchiveError::InvalidArchive(reason)) => {
            return keep(format!("cannot be read: {reason}"));
        }
        Err(error) => return Err(error),
    };
    let inner = match archive_layers(&head) {
        Ok(layers) => layers,
        Err(form) => return keep(format!("is {form}")),
    };
    // XAR checks the bytes after its own decoder, before the archive's
    // internal compression. With no XAR encoding both cover the stored bytes.
    let mut stored: Vec<_> = data.stored_digest().into_iter().collect();
    let mut unpacked = Vec::new();
    if let Some(recorded) = data.extracted_digest() {
        if !outer.is_empty() {
            unpacked.push(recorded);
        } else if !stored.contains(&recorded) {
            stored.push(recorded);
        }
    }
    let inside = inner.len();
    let mut part = Part::encoded(window, [outer, inner].concat());
    part.name = what.to_owned();
    if !stored.is_empty() || !unpacked.is_empty() {
        part.digest = Some(PartDigest {
            stored,
            unpacked,
            inside,
            combined: None,
        });
    }
    let decoded = !part.is_stored() || part.digest.is_some();
    let index = contents.parts.len();
    let mut read = || -> Result<_, ArchiveError> {
        let mut input = opening.open(&part)?;
        let mut bytes = payload::Payload::start(input.input())?;
        let is_apple = bytes.is_apple();
        let (items, description) = if is_apple {
            let items = apple::list(opening, &mut bytes, index, folder, decoded, contents)?;
            part.end = bytes.position();
            (items, "Apple Archive".to_owned())
        } else {
            let listing = cpio::list(opening, &mut bytes, decoded, None, false)?;
            note_end(contents, &listing, what);
            part.end = listing.end;
            let name = format!("CPIO, {}", cpio::layouts(&listing.members));
            (cpio::items(&listing.members, index, folder, false), name)
        };
        Ok((input, items, description, is_apple))
    };
    let (mut input, mut items, description, is_apple) = match read() {
        Ok(result) => result,
        Err(ArchiveError::InvalidArchive(reason)) => {
            contents
                .unlisted
                .get_or_insert_with(|| format!("{what} holds files that are not listed"));
            contents.damaged(format!("{what} cannot be read: {reason}"));
            return Ok(None);
        }
        Err(ArchiveError::Unsupported(reason)) => {
            contents
                .unlisted
                .get_or_insert_with(|| format!("{what} holds files that are not listed"));
            contents.warnings.push(format!(
                "{what} cannot be read: {reason}. It is listed in {PACKAGE_DATA}."
            ));
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let any = !items.is_empty();
    let before = contents.facts.len();
    finish_part(opening, contents, &mut part, &mut input, what, any)?;
    // The digest is one of the table's; Info names it in the checks.
    contents.facts.truncate(before);
    part.solid = is_apple && !part.is_stored();
    let layers: Vec<&str> = part.layers.iter().map(|&layer| part.label(layer)).collect();
    contents.facts.push(FormatDetail::new(
        if what.ends_with("Scripts") {
            "Scripts archive"
        } else {
            "Payload"
        },
        format!(
            "{what}: {description}, compression: {}",
            if layers.is_empty() {
                "none".to_owned()
            } else {
                layers.join(" in ")
            }
        ),
    ));
    if let Some(digest) = &part.digest {
        for (_, names) in digest.descriptions() {
            contents.checks.push(format!(
                "{what} was compared with its {names} digest when the package was opened."
            ));
        }
    }
    for item in &mut items {
        item.attested = part.covered;
    }
    if is_apple {
        apple::describe(contents, &items, &part);
    }
    if what.ends_with("Scripts") {
        for item in items.iter_mut().filter(|item| item.kind == Kind::File) {
            debug_assert!(matches!(item.body, Body::Range { .. } | Body::None));
            item.facts
                .push(("Script", "Shown as text, never run".to_owned()));
        }
    }
    contents.parts.push(part);
    Ok(Some(items))
}

/// What Info shows first: the product, or the one component.
fn describe(contents: &mut Contents, product: Option<&Product>, infos: &[Info]) {
    let mut facts = Vec::new();
    let mut fact = |label, value: Option<String>| {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            facts.push(FormatDetail::new(label, value));
        }
    };
    let only = match infos {
        [info] => Some(info),
        _ => None,
    };
    let product_or = |own: fn(&Product) -> &Option<String>, other: fn(&Info) -> &Option<String>| {
        product
            .and_then(|product| own(product).clone())
            .or_else(|| only.and_then(|info| other(info).clone()))
    };
    fact("Title", product.and_then(|product| product.title.clone()));
    fact(
        "Name",
        product_or(|product| &product.identifier, |info| &info.identifier),
    );
    fact(
        "Version",
        product_or(|product| &product.version, |info| &info.version),
    );
    fact(
        "Architecture",
        product.and_then(|product| product.architectures.clone()),
    );
    if let Some(info) = only {
        fact(
            "Install location",
            Some(if info.location.is_empty() {
                "/".to_owned()
            } else {
                info.location.clone()
            }),
        );
        fact(
            "Installed size",
            info.kilobytes.as_ref().map(|size| format!("{size} KiB")),
        );
        fact("Installed files", info.files.clone());
    }
    for info in infos {
        let name = info.identifier.as_deref().unwrap_or("unnamed");
        if only.is_none() || product.is_some() {
            fact(
                "Component",
                Some(format!(
                    "{name} {}, installs to {}",
                    info.version.as_deref().unwrap_or("without a version"),
                    if info.location.is_empty() {
                        "/"
                    } else {
                        &info.location
                    }
                )),
            );
        }
        if !info.scripts.is_empty() {
            fact(
                "Scripts",
                Some(format!(
                    "{} of {name} (shown, never run)",
                    info.scripts.join(", ")
                )),
            );
        }
    }
    fact(
        "Package format",
        Some(
            if product.is_some() {
                "Flat product package"
            } else {
                "Flat component package"
            }
            .to_owned(),
        ),
    );
    facts.append(&mut contents.facts);
    contents.facts = facts;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_locations_become_folders_of_the_listing() {
        for (location, folder) in [
            ("/", ""),
            ("", ""),
            (".", ""),
            ("/opt/fixture", "opt/fixture/"),
            ("//Library/./Fonts/", "Library/Fonts/"),
            // Extraction refuses the path, whatever the listing shows.
            ("/../etc", "../etc/"),
        ] {
            assert_eq!(&*folder_of(location), folder, "{location}");
        }
    }

    #[test]
    fn package_info_gives_the_identity_and_the_scripts() {
        let info = package_info(
            br#"<pkg-info identifier="org.example" version="1.2" install-location="/opt">
                <payload installKBytes="7" numberOfFiles="3"/>
                <scripts><preinstall file="./preinstall"/><postinstall file="./p"/></scripts>
                </pkg-info>"#,
        )
        .unwrap();
        assert_eq!(info.identifier.as_deref(), Some("org.example"));
        assert_eq!(info.location, "/opt");
        assert_eq!(info.files.as_deref(), Some("3"));
        assert_eq!(info.scripts, ["preinstall", "postinstall"]);
        assert!(package_info(b"<other/>").is_err());
    }
}
