//! The applications a freedesktop desktop offers for a file type, read as
//! GIO reads them: the type from shared-mime-info's globs, the defaults and
//! associations from `mimeapps.list`, and the applications from their
//! desktop entries. Plain file reads with bounded sizes; no toolkit.
//!
//! References: the Shared MIME-info Database, the Association between MIME
//! types and applications (mime-apps-spec 1.0.1) and the Desktop Entry
//! Specification 1.5, all at specifications.freedesktop.org.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Most bytes read from one database, list or desktop file.
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// Most desktop files read from one applications folder, subfolders
/// included.
const MAX_DESKTOP_FILES: usize = 8192;
/// How deep applications subfolders are read.
const MAX_DEPTH: usize = 4;
/// Most parent types followed for a type.
const MAX_PARENTS: usize = 16;

/// An application for a type.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Application {
    /// The desktop file that describes it.
    pub desktop_file: PathBuf,
    /// Its name in the user's language.
    pub name: String,
    /// The desktop opens the type with it by default.
    pub default: bool,
}

/// Where the desktop keeps its databases, from the XDG base directory
/// variables.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Environment {
    /// `XDG_CONFIG_HOME` then `XDG_CONFIG_DIRS`.
    pub config_dirs: Vec<PathBuf>,
    /// `XDG_DATA_HOME` then `XDG_DATA_DIRS`.
    pub data_dirs: Vec<PathBuf>,
    /// `XDG_CURRENT_DESKTOP`, lowercase, for `$desktop-mimeapps.list`.
    pub desktops: Vec<String>,
    /// The message locale, such as `de_DE.UTF-8`.
    pub locale: Option<String>,
    /// `PATH`, for `TryExec`.
    pub path: Option<std::ffi::OsString>,
}

impl Environment {
    /// The running session's directories.
    pub fn current() -> Self {
        let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
        let home = var("HOME").map(PathBuf::from);
        let list = |value: Option<std::ffi::OsString>, fallback: &str| -> Vec<PathBuf> {
            let value = value.unwrap_or_else(|| fallback.into());
            std::env::split_paths(&value)
                .filter(|path| path.is_absolute())
                .collect()
        };
        let home_dir = |name: &str, relative: &str| {
            var(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .or_else(|| home.as_ref().map(|home| home.join(relative)))
        };
        let mut config_dirs: Vec<PathBuf> =
            home_dir("XDG_CONFIG_HOME", ".config").into_iter().collect();
        config_dirs.extend(list(var("XDG_CONFIG_DIRS"), "/etc/xdg"));
        let mut data_dirs: Vec<PathBuf> = home_dir("XDG_DATA_HOME", ".local/share")
            .into_iter()
            .collect();
        data_dirs.extend(list(var("XDG_DATA_DIRS"), "/usr/local/share:/usr/share"));
        let desktops = var("XDG_CURRENT_DESKTOP")
            .map(|value| {
                value
                    .to_string_lossy()
                    .split(':')
                    .filter(|name| !name.is_empty())
                    .map(str::to_lowercase)
                    .collect()
            })
            .unwrap_or_default();
        let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .find_map(&var)
            .map(|value| value.to_string_lossy().into_owned());
        Self {
            config_dirs,
            data_dirs,
            desktops,
            locale,
            path: var("PATH"),
        }
    }
}

fn read_text(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_FILE_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// A glob from `mime/globs2`.
struct Glob {
    weight: u32,
    mime: String,
    pattern: String,
    case_sensitive: bool,
}

/// The MIME type of a file named `name`, from its name alone, as
/// shared-mime-info's glob rules give it: the heaviest matching glob,
/// a literal name before a pattern, then the longest pattern.
pub fn mime_type(name: &str, environment: &Environment) -> Option<String> {
    let base = name.rsplit('/').next().unwrap_or(name);
    let lower = base.to_lowercase();
    let mut best: Option<(u32, bool, usize, String)> = None;
    for directory in &environment.data_dirs {
        let Some(text) = read_text(&directory.join("mime/globs2")) else {
            continue;
        };
        for glob in text.lines().filter_map(parse_glob) {
            let subject = if glob.case_sensitive {
                base
            } else {
                lower.as_str()
            };
            let pattern = if glob.case_sensitive {
                glob.pattern.clone()
            } else {
                glob.pattern.to_lowercase()
            };
            if !glob_matches(&pattern, subject) {
                continue;
            }
            let literal = !pattern.contains(['*', '?', '[']);
            let key = (glob.weight, literal, pattern.chars().count());
            if best
                .as_ref()
                .is_none_or(|(weight, literal, length, _)| key > (*weight, *literal, *length))
            {
                best = Some((key.0, key.1, key.2, glob.mime));
            }
        }
    }
    best.map(|(.., mime)| canonical(&mime, environment))
}

fn parse_glob(line: &str) -> Option<Glob> {
    if line.starts_with('#') {
        return None;
    }
    let mut fields = line.splitn(4, ':');
    let weight = fields.next()?.parse().ok()?;
    let mime = fields.next()?.to_owned();
    let pattern = fields.next()?.to_owned();
    let flags = fields.next().unwrap_or_default();
    (!pattern.is_empty() && pattern != "__NOGLOBS__").then(|| Glob {
        weight,
        mime,
        pattern,
        case_sensitive: flags.split(',').any(|flag| flag == "cs"),
    })
}

/// fnmatch with `*`, `?` and `[...]` classes, as shared-mime-info globs use.
fn glob_matches(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    // Iterative matching with one backtrack point for `*`.
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() {
            match pattern[p] {
                '*' => {
                    star = Some((p, t));
                    p += 1;
                    continue;
                }
                '?' => {
                    p += 1;
                    t += 1;
                    continue;
                }
                '[' => {
                    if let Some((matched, next)) = class_matches(&pattern, p, text[t])
                        && matched
                    {
                        p = next;
                        t += 1;
                        continue;
                    }
                }
                literal if literal == text[t] => {
                    p += 1;
                    t += 1;
                    continue;
                }
                _ => {}
            }
        }
        match star {
            Some((star_p, star_t)) => {
                p = star_p + 1;
                t = star_t + 1;
                star = Some((star_p, star_t + 1));
            }
            None => return false,
        }
    }
    pattern[p..].iter().all(|letter| *letter == '*')
}

/// Whether `letter` is in the class starting at `pattern[start]` (`[`),
/// and the position after the class. None for an unterminated class.
fn class_matches(pattern: &[char], start: usize, letter: char) -> Option<(bool, usize)> {
    let mut index = start + 1;
    let negated = matches!(pattern.get(index), Some('!' | '^'));
    if negated {
        index += 1;
    }
    let mut matched = false;
    let mut first = true;
    while let Some(&current) = pattern.get(index) {
        if current == ']' && !first {
            return Some((matched != negated, index + 1));
        }
        first = false;
        if pattern.get(index + 1) == Some(&'-')
            && let Some(&end) = pattern.get(index + 2)
            && end != ']'
        {
            matched |= (current..=end).contains(&letter);
            index += 3;
        } else {
            matched |= current == letter;
            index += 1;
        }
    }
    None
}

fn pairs(path: &Path) -> Vec<(String, String)> {
    read_text(path)
        .map(|text| {
            text.lines()
                .filter(|line| !line.starts_with('#'))
                .filter_map(|line| line.split_once(' '))
                .map(|(left, right)| (left.trim().to_owned(), right.trim().to_owned()))
                .collect()
        })
        .unwrap_or_default()
}

/// The canonical name of `mime`, through shared-mime-info's aliases.
fn canonical(mime: &str, environment: &Environment) -> String {
    for directory in &environment.data_dirs {
        if let Some((_, canonical)) = pairs(&directory.join("mime/aliases"))
            .into_iter()
            .find(|(alias, _)| alias == mime)
        {
            return canonical;
        }
    }
    mime.to_owned()
}

/// `mime` and the types it is a kind of, nearest first: its declared
/// parents, `text/plain` for any text type, and nothing past them.
fn lineage(mime: &str, environment: &Environment) -> Vec<String> {
    let mut parents: HashMap<String, Vec<String>> = HashMap::new();
    for directory in &environment.data_dirs {
        for (child, parent) in pairs(&directory.join("mime/subclasses")) {
            parents.entry(child).or_default().push(parent);
        }
    }
    let mut lineage = vec![mime.to_owned()];
    let mut index = 0;
    while index < lineage.len() && lineage.len() < MAX_PARENTS {
        let current = lineage[index].clone();
        let mut next = parents.get(&current).cloned().unwrap_or_default();
        if current.starts_with("text/") && current != "text/plain" {
            next.push("text/plain".into());
        }
        for parent in next {
            if !lineage.contains(&parent) {
                lineage.push(parent);
            }
        }
        index += 1;
    }
    lineage
}

/// One `[Section]` of a key file: its keys in order.
type Section = Vec<(String, String)>;

fn key_file(text: &str) -> BTreeMap<String, Section> {
    let mut sections: BTreeMap<String, Section> = BTreeMap::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        let line = line.trim_end();
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            current = Some(name.to_owned());
            sections.entry(name.to_owned()).or_default();
            continue;
        }
        if let (Some(section), Some((key, value))) = (&current, line.split_once('=')) {
            sections
                .entry(section.clone())
                .or_default()
                .push((key.trim().to_owned(), value.trim().to_owned()));
        }
    }
    sections
}

fn list_value(value: &str) -> impl Iterator<Item = &str> {
    value
        .split(';')
        .map(str::trim)
        .filter(|item| !item.is_empty())
}

/// A desktop entry that can open files.
#[derive(Clone, Debug)]
struct Entry {
    path: PathBuf,
    name: String,
    mime_types: Vec<String>,
}

/// Every installed application's desktop entry by desktop ID. A user's
/// entry shadows a system one with the same ID.
fn desktop_entries(environment: &Environment) -> HashMap<String, Option<Entry>> {
    let mut entries = HashMap::new();
    for directory in &environment.data_dirs {
        let root = directory.join("applications");
        let mut files = Vec::new();
        collect_desktop_files(&root, &root, 0, &mut files);
        for (id, path) in files {
            if entries.contains_key(&id) {
                continue;
            }
            let entry = read_text(&path).and_then(|text| parse_entry(&path, &text, environment));
            // A hidden or unusable entry still shadows the IDs below it.
            entries.insert(id, entry);
        }
    }
    entries
}

fn collect_desktop_files(
    root: &Path,
    folder: &Path,
    depth: usize,
    files: &mut Vec<(String, PathBuf)>,
) {
    let Ok(listing) = fs::read_dir(folder) else {
        return;
    };
    let mut paths: Vec<PathBuf> = listing
        .filter_map(|entry| Some(entry.ok()?.path()))
        .collect();
    paths.sort();
    for path in paths {
        if files.len() >= MAX_DESKTOP_FILES {
            return;
        }
        if path.is_dir() {
            if depth < MAX_DEPTH {
                collect_desktop_files(root, &path, depth + 1, files);
            }
        } else if path
            .extension()
            .is_some_and(|extension| extension == "desktop")
            && let Ok(relative) = path.strip_prefix(root)
        {
            // A subfolder's entry has its folders joined with '-' in its ID.
            let id = relative
                .components()
                .map(|component| component.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("-");
            files.push((id, path));
        }
    }
}

fn parse_entry(path: &Path, text: &str, environment: &Environment) -> Option<Entry> {
    let sections = key_file(text);
    let section = sections.get("Desktop Entry")?;
    let get = |key: &str| {
        section
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    };
    let truthy = |key: &str| get(key) == Some("true");
    if get("Type") != Some("Application") || truthy("Hidden") || truthy("NoDisplay") {
        return None;
    }
    get("Exec")?;
    if let Some(try_exec) = get("TryExec")
        && !executable_exists(try_exec, environment)
    {
        return None;
    }
    let shown_in = |key: &str| {
        get(key).map(|value| {
            list_value(value).any(|desktop| environment.desktops.contains(&desktop.to_lowercase()))
        })
    };
    if shown_in("OnlyShowIn") == Some(false) || shown_in("NotShowIn") == Some(true) {
        return None;
    }
    let name = localized(section, "Name", environment.locale.as_deref())?;
    Some(Entry {
        path: path.to_owned(),
        name,
        mime_types: get("MimeType")
            .map(|value| list_value(value).map(str::to_owned).collect())
            .unwrap_or_default(),
    })
}

fn executable_exists(program: &str, environment: &Environment) -> bool {
    let executable =
        |path: &Path| fs::metadata(path).is_ok_and(|metadata| executable_file(&metadata));
    let program = Path::new(program);
    if program.is_absolute() {
        return executable(program);
    }
    environment.path.as_ref().is_some_and(|path| {
        std::env::split_paths(path).any(|folder| executable(&folder.join(program)))
    })
}

fn executable_file(metadata: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    metadata.is_file()
}

fn service_authorized(metadata: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        metadata.is_file() && (metadata.uid() == 0 || executable_file(metadata))
    }
    #[cfg(not(unix))]
    executable_file(metadata)
}

fn localized(section: &Section, key: &str, locale: Option<&str>) -> Option<String> {
    let find = |name: &str| {
        section
            .iter()
            .find(|(candidate, _)| candidate == name)
            .map(|(_, value)| value.clone())
    };
    if let Some(locale) = locale.filter(|locale| !matches!(*locale, "C" | "POSIX")) {
        let (without_modifier, modifier) = match locale.split_once('@') {
            Some((rest, modifier)) => (rest, Some(modifier)),
            None => (locale, None),
        };
        let without_encoding = without_modifier
            .split('.')
            .next()
            .unwrap_or(without_modifier);
        let (language, country) = match without_encoding.split_once('_') {
            Some((language, country)) => (language, Some(country)),
            None => (without_encoding, None),
        };
        let mut candidates = Vec::new();
        if let (Some(country), Some(modifier)) = (country, modifier) {
            candidates.push(format!("{language}_{country}@{modifier}"));
        }
        if let Some(country) = country {
            candidates.push(format!("{language}_{country}"));
        }
        if let Some(modifier) = modifier {
            candidates.push(format!("{language}@{modifier}"));
        }
        candidates.push(language.to_owned());
        for candidate in candidates {
            if let Some(value) = find(&format!("{key}[{candidate}]")) {
                return Some(value);
            }
        }
    }
    find(key)
}

/// The `mimeapps.list` files in precedence order.
fn mimeapps_lists(environment: &Environment) -> Vec<PathBuf> {
    let mut lists = Vec::new();
    let mut add = |folder: PathBuf| {
        for desktop in &environment.desktops {
            lists.push(folder.join(format!("{desktop}-mimeapps.list")));
        }
        lists.push(folder.join("mimeapps.list"));
    };
    for directory in &environment.config_dirs {
        add(directory.clone());
    }
    for directory in &environment.data_dirs {
        add(directory.join("applications"));
    }
    lists
}

/// The applications for a file named `name`: the type's default first,
/// then the others that claim it, then those for the types it is a kind
/// of, as GIO's recommended and fallback lists give them.
pub fn applications_for(name: &str, environment: &Environment) -> Result<Vec<Application>, String> {
    let Some(mime) = mime_type(name, environment) else {
        return Ok(Vec::new());
    };
    let lineage = lineage(&mime, environment);
    let entries = desktop_entries(environment);
    let lists: Vec<BTreeMap<String, Section>> = mimeapps_lists(environment)
        .iter()
        .filter_map(|path| read_text(path))
        .map(|text| key_file(&text))
        .collect();
    let installed = |id: &str| entries.get(id).and_then(Option::as_ref);

    // The default: the first installed one named for the type, then for
    // each type it is a kind of.
    let default = lineage.iter().find_map(|mime| {
        lists.iter().find_map(|list| {
            list.get("Default Applications")?
                .iter()
                .filter(|(key, _)| key == mime)
                .flat_map(|(_, value)| list_value(value))
                .find(|id| installed(id).is_some())
                .map(str::to_owned)
        })
    });

    let mut ids: Vec<String> = Vec::new();
    for mime in &lineage {
        // Added associations in precedence order, each list's removals
        // hiding what the lists after it add, and the desktop entries'
        // own claims last, unless a list removed them.
        let mut removed: HashSet<String> = HashSet::new();
        for list in &lists {
            let values = |section: &str| -> Vec<String> {
                list.get(section)
                    .map(|section| {
                        section
                            .iter()
                            .filter(|(key, _)| key == mime)
                            .flat_map(|(_, value)| list_value(value).map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default()
            };
            for id in values("Added Associations") {
                if !removed.contains(&id) && installed(&id).is_some() && !ids.contains(&id) {
                    ids.push(id);
                }
            }
            removed.extend(values("Removed Associations"));
        }
        let mut claimed: Vec<&String> = entries
            .iter()
            .filter_map(|(id, entry)| {
                entry
                    .as_ref()
                    .filter(|entry| entry.mime_types.iter().any(|claimed| claimed == mime))
                    .map(|_| id)
            })
            .collect();
        claimed.sort();
        for id in claimed {
            if !removed.contains(id) && !ids.contains(id) {
                ids.push(id.clone());
            }
        }
    }
    if let Some(default) = &default {
        ids.retain(|id| id != default);
        ids.insert(0, default.clone());
    }
    Ok(ids
        .iter()
        .filter_map(|id| {
            let entry = installed(id)?;
            Some(Application {
                desktop_file: entry.path.clone(),
                name: entry.name.clone(),
                default: default.as_deref() == Some(id.as_str()),
            })
        })
        .collect())
}

/// Read ArcForge's registrations in the current XDG environment. The
/// diagnostic identifies missing and unusable entries without disclosing paths.
pub fn arcforge_setup(environment: &Environment) -> Vec<String> {
    let installed = environment
        .data_dirs
        .iter()
        .map(|directory| directory.join("applications/org.stokaro.arcforge.desktop"))
        .find(|entry| entry.is_file());
    let offered = installed.as_ref().is_some_and(|entry| {
        applications_for("Archive.zip", environment)
            .is_ok_and(|applications| applications.iter().any(|app| &app.desktop_file == entry))
    });
    let association = if offered {
        "ZIP Open With offers ArcForge."
    } else if installed.is_some() {
        "ZIP Open With is unavailable. Check that arcforge is on PATH and enable its desktop association."
    } else {
        "ArcForge's desktop entry is missing. Install the DEB or RPM package, or install the bundled desktop entry under an XDG data directory."
    };
    let mut report = vec![association.to_owned()];
    if environment
        .desktops
        .iter()
        .any(|name| name == "kde" || name == "plasma")
    {
        for (label, menu, action) in [
            (
                "Compress",
                "org.stokaro.arcforge.compress.desktop",
                "compressWithArcForge",
            ),
            (
                "Extract",
                "org.stokaro.arcforge.archive-actions.desktop",
                "extractWithArcForge",
            ),
            (
                "Test",
                "org.stokaro.arcforge.archive-actions.desktop",
                "testWithArcForge",
            ),
            (
                "Open as Folder",
                "org.stokaro.arcforge.archive-actions.desktop",
                "openAsFolderWithArcForge",
            ),
        ] {
            let item = format!("Dolphin {label}");
            let menu = environment
                .data_dirs
                .iter()
                .map(|dir| dir.join("kio/servicemenus").join(menu))
                .find_map(|path| fs::metadata(&path).ok().map(|metadata| (path, metadata)));
            let status = match menu {
                None => "is missing. Install the ArcForge desktop package.",
                Some((_, metadata)) if !service_authorized(&metadata) => {
                    "cannot run. Mark its service file executable or reinstall the package."
                }
                Some((path, _)) if !has_dolphin_action(&path, action) => {
                    "has an invalid service definition. Repair the ArcForge desktop package."
                }
                Some(_) if dolphin_action_disabled(environment, action) => {
                    "is disabled. Enable it in Dolphin's context-menu settings."
                }
                Some(_) => "is installed.",
            };
            report.push(format!("{item} {status}"));
        }
    }
    report
}

fn has_dolphin_action(path: &Path, action: &str) -> bool {
    let Some(text) = read_text(path) else {
        return false;
    };
    let config = key_file(&text);
    config.get("Desktop Entry").is_some_and(|entry| {
        entry
            .iter()
            .any(|(key, value)| key == "Type" && value == "Service")
            && entry.iter().any(|(key, value)| {
                key == "Actions" && list_value(value).any(|name| name == action)
            })
    }) && config
        .get(&format!("Desktop Action {action}"))
        .is_some_and(|entry| {
            ["Name", "Exec"].into_iter().all(|required| {
                entry
                    .iter()
                    .any(|(key, value)| key == required && !value.is_empty())
            })
        })
}

fn dolphin_action_disabled(environment: &Environment, action: &str) -> bool {
    environment
        .config_dirs
        .iter()
        .find_map(|dir| {
            let config = key_file(&read_text(&dir.join("kservicemenurc"))?);
            config
                .get("Show")?
                .iter()
                .find(|(key, _)| key == action)
                .map(|(_, value)| value.eq_ignore_ascii_case("false"))
        })
        .unwrap_or_default()
}

/// Make the installed application with the desktop entry `id` the default
/// for files named as one of `names`. `gio mime` also adds the association
/// for a type the entry does not claim; without it `xdg-mime` asks the
/// desktop's own tool. Every type is tried, and the first failure is
/// returned. Blocks, so call it off the event loop.
pub fn make_default(id: &str, names: &[String], environment: &Environment) -> Result<(), String> {
    let types = default_types(id, names, environment)?;
    let mut result = Ok(());
    for mime in types {
        let set = |program: &str, arguments: [&str; 3]| {
            std::process::Command::new(program)
                .args(arguments)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
        };
        let status = match set("gio", ["mime", &mime, id]) {
            Ok(status) if status.success() => Ok(status),
            _ => set("xdg-mime", ["default", id, &mime]),
        };
        result = result.and(match status {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(format!("xdg-mime returned {status}")),
            Err(error) => Err(format!("neither gio nor xdg-mime could run: {error}")),
        });
    }
    result
}

/// The types of `names` whose default can become the entry `id`.
fn default_types(
    id: &str,
    names: &[String],
    environment: &Environment,
) -> Result<Vec<String>, String> {
    if !desktop_entries(environment)
        .get(id)
        .is_some_and(Option::is_some)
    {
        return Err(format!("its desktop entry, {id}, is not installed"));
    }
    let mut types = Vec::new();
    for mime in names.iter().filter_map(|name| mime_type(name, environment)) {
        if !types.contains(&mime) {
            types.push(mime);
        }
    }
    if types.is_empty() {
        return Err("the desktop does not know this file type".into());
    }
    Ok(types)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "arcforge-mime-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn write(&self, relative: &str, text: &str) {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn desktop(name: &str, mime: &str, extra: &str) -> String {
        format!(
            "[Desktop Entry]\nType=Application\nName={name}\nExec={name} %U\nMimeType={mime}\n{extra}"
        )
    }

    /// A user folder over a system folder, as XDG_DATA_HOME over
    /// XDG_DATA_DIRS, with GNOME the current desktop.
    fn environment(home: &Folder, system: &Folder, config: &Folder) -> Environment {
        Environment {
            config_dirs: vec![config.0.clone()],
            data_dirs: vec![home.0.clone(), system.0.clone()],
            desktops: vec!["gnome".into()],
            locale: Some("de_DE.UTF-8".into()),
            path: None,
        }
    }

    #[cfg(unix)]
    #[test]
    fn arcforge_setup_distinguishes_missing_disabled_and_offered_actions() {
        use std::os::unix::fs::PermissionsExt;

        let (home, system, config) = (Folder::new(), Folder::new(), Folder::new());
        let mut environment = environment(&home, &system, &config);
        environment.desktops = vec!["kde".into()];
        let setup = || arcforge_setup(&environment).join("\n");
        assert!(setup().contains("Dolphin Compress is missing."));
        assert!(setup().contains("Dolphin Open as Folder is missing."));
        assert!(setup().contains("ArcForge's desktop entry is missing."));
        system.write("mime/globs2", "50:application/zip:*.zip\n");
        let entry = "applications/org.stokaro.arcforge.desktop";
        system.write(entry, &desktop("ArcForge", "application/zip;", ""));
        home.write(entry, "[Desktop Entry]\nHidden=true\n");
        assert!(setup().contains("ZIP Open With is unavailable."));
        fs::remove_file(home.0.join(entry)).unwrap();
        assert!(setup().contains("ZIP Open With offers ArcForge."));

        let menu = "kio/servicemenus/org.stokaro.arcforge.compress.desktop";
        system.write(menu, "[Desktop Entry]\nType=Service\n");
        fs::set_permissions(system.0.join(menu), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(setup().contains("Dolphin Compress has an invalid service definition."));
        system.write(menu, "[Desktop Entry]\nType=Service\nActions=compressWithArcForge;\n[Desktop Action compressWithArcForge]\nName=Compress with ArcForge\nExec=arcforge --compress -- %F\n");
        config.write("kservicemenurc", "[Show]\ncompressWithArcForge=false\n");
        assert!(setup().contains("Dolphin Compress is disabled."));
        config.write("kservicemenurc", "[Show]\ncompressWithArcForge=true\n");
        let report = setup();
        assert!(report.contains("Dolphin Compress is installed."));
        assert!(!report.contains(&*system.0.to_string_lossy()));
    }

    #[test]
    fn the_default_changes_only_for_known_types_and_an_installed_entry() {
        let (home, system, config) = (Folder::new(), Folder::new(), Folder::new());
        system.write(
            "mime/globs2",
            "50:application/zip:*.zip\n50:application/x-tar:*.tar\n50:application/x-tar:*.gtar\n",
        );
        let environment = environment(&home, &system, &config);
        let names = ["archive.tar", "archive.gtar", "archive.zip", "archive.7z"].map(String::from);
        let id = "org.stokaro.arcforge.desktop";
        assert_eq!(
            default_types(id, &names, &environment).unwrap_err(),
            "its desktop entry, org.stokaro.arcforge.desktop, is not installed"
        );
        system.write(
            &format!("applications/{id}"),
            &desktop("ArcForge", "application/zip;", ""),
        );
        assert_eq!(
            default_types(id, &names, &environment).unwrap(),
            ["application/x-tar", "application/zip"]
        );
        assert_eq!(
            default_types(id, &names[3..], &environment).unwrap_err(),
            "the desktop does not know this file type"
        );
    }

    #[test]
    fn globs_choose_the_heaviest_then_literal_then_longest_match() {
        let system = Folder::new();
        system.write(
            "mime/globs2",
            "# comment\n50:text/plain:*.txt\n50:application/json:*.json\n\
             50:application/gzip:*.gz\n55:application/x-compressed-tar:*.tar.gz\n\
             50:text/x-makefile:makefile\n50:text/x-readme:README*\n\
             50:text/x-c:*.C:cs\n50:text/x-c++src:*.c++\n10:text/x-log:*.[lL][oO][gG]\n",
        );
        system.write("mime/aliases", "application/x-json application/json\n");
        let environment = Environment {
            data_dirs: vec![system.0.clone()],
            ..Environment::default()
        };
        let mime = |name: &str| mime_type(name, &environment);
        assert_eq!(mime("Notes.TXT").as_deref(), Some("text/plain"));
        assert_eq!(
            mime("backup.tar.gz").as_deref(),
            Some("application/x-compressed-tar")
        );
        assert_eq!(mime("data.gz").as_deref(), Some("application/gzip"));
        assert_eq!(mime("Makefile").as_deref(), Some("text/x-makefile"));
        assert_eq!(mime("README.first").as_deref(), Some("text/x-readme"));
        assert_eq!(mime("main.C").as_deref(), Some("text/x-c"));
        assert_eq!(mime("main.c"), None, "the cs glob is case-sensitive");
        assert_eq!(mime("server.LOG").as_deref(), Some("text/x-log"));
        assert_eq!(mime("unknown.bin"), None);
    }

    #[test]
    fn the_default_comes_first_then_associations_then_claims_then_parent_types() {
        let (home, system, config) = (Folder::new(), Folder::new(), Folder::new());
        system.write("mime/globs2", "50:application/json:*.json\n");
        system.write(
            "mime/subclasses",
            "application/json application/javascript\n",
        );
        system.write(
            "applications/org.gnome.TextEditor.desktop",
            &desktop("Text Editor", "text/plain;", "Name[de]=Texteditor\n"),
        );
        system.write(
            "applications/jq-viewer.desktop",
            &desktop("JSON Viewer", "application/json;", ""),
        );
        system.write(
            "applications/firefox.desktop",
            &desktop("Firefox", "application/json;", ""),
        );
        system.write(
            "applications/node.desktop",
            &desktop("Node", "application/javascript;", ""),
        );
        system.write(
            "applications/helper.desktop",
            &desktop("Helper", "application/json;", "NoDisplay=true\n"),
        );
        system.write(
            "applications/kate.desktop",
            &desktop("Kate", "application/json;", "OnlyShowIn=KDE;\n"),
        );
        // A user entry with the same ID shadows the system one.
        home.write(
            "applications/firefox.desktop",
            &desktop("Firefox (Nightly)", "application/json;", ""),
        );
        system.write(
            "applications/kde/okular.desktop",
            &desktop("Okular", "text/plain;", ""),
        );
        config.write(
            "gnome-mimeapps.list",
            "[Default Applications]\napplication/json=missing.desktop;firefox.desktop;\n",
        );
        config.write(
            "mimeapps.list",
            "[Added Associations]\napplication/json=org.gnome.TextEditor.desktop;\n\
             [Removed Associations]\napplication/json=jq-viewer.desktop;\n",
        );
        let environment = environment(&home, &system, &config);
        let applications = applications_for("data.JSON", &environment).unwrap();
        let names: Vec<(&str, bool)> = applications
            .iter()
            .map(|application| (application.name.as_str(), application.default))
            .collect();
        assert_eq!(
            names,
            [
                ("Firefox (Nightly)", true),
                ("Texteditor", false),
                ("Node", false),
            ],
            "jq-viewer is removed, Helper has NoDisplay, Kate is for KDE only"
        );
        assert_eq!(
            applications[0].desktop_file,
            home.0.join("applications/firefox.desktop")
        );
        // Text types reach text/plain, whose claimants include a subfolder entry.
        system.write("mime/globs2", "50:text/markdown:*.md\n");
        let names: Vec<String> = applications_for("notes.md", &environment)
            .unwrap()
            .into_iter()
            .map(|application| application.name)
            .collect();
        assert_eq!(names, ["Okular", "Texteditor"]);
        assert_eq!(
            applications_for("unknown.bin", &environment),
            Ok(Vec::new())
        );
    }

    #[test]
    fn names_follow_the_locale_fallbacks() {
        let section: Section = [
            ("Name", "Files"),
            ("Name[sr@latin]", "Datoteke"),
            ("Name[pt_BR]", "Arquivos"),
            ("Name[pt]", "Ficheiros"),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
        let name = |locale| localized(&section, "Name", locale).unwrap();
        assert_eq!(name(Some("pt_BR.UTF-8")), "Arquivos");
        assert_eq!(name(Some("pt_PT")), "Ficheiros");
        assert_eq!(name(Some("sr_RS@latin")), "Datoteke");
        assert_eq!(name(Some("C")), "Files");
        assert_eq!(name(None), "Files");
    }
}
