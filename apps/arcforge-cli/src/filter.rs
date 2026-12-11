//! The options that choose entries or inputs by rules (#47), and the list of
//! what they choose.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::io::Write;
use std::path::PathBuf;

use arcforge_core::archive::{
    ArchiveEdits, ArchiveEntry, ArchiveError, ArchiveItem, ArchiveSnapshot, CancellationToken,
    DateRule, DateTest, EntryId, FilterClock, FilterKind, FilterProgram, FilterRule, FilterRules,
    FilterScope, FilterSelection, InputFilter, MAX_FILTER_BYTES, MissingValue, NO_STAGED_FILES,
    NewFolders, SizeRule, SizeTest, TextRule, TextTest, escape_display, filter_archive,
};

use super::create::parse_size;
use super::{Output, json_output, listing_csv};

/// The filter options as the command line has them.
#[derive(Clone, Default)]
pub(crate) struct FilterArguments {
    file: Option<PathBuf>,
    includes: Vec<FilterRule>,
    excludes: Vec<FilterRule>,
    kinds: Vec<FilterKind>,
    /// Size and date, which must all be true.
    conditions: Vec<FilterRule>,
    match_case: bool,
    gitignore: bool,
    list: bool,
    /// The whole filter, from the plan of a preset.
    resolved: Option<FilterRules>,
}

/// What the options ask for, with the rules read and checked.
#[derive(Default)]
pub(crate) struct Filter {
    pub program: Option<FilterProgram>,
    /// Leave out what Git ignores (create and update).
    pub gitignore: bool,
    /// Print what the filter takes instead of doing the operation.
    pub list: bool,
}

impl FilterArguments {
    /// The options that may be repeated.
    pub const REPEATABLE: [&str; 3] = ["--include", "--exclude", "--kind"];

    /// Whether `option` is one of them, and if it is, whether a value
    /// follows it.
    pub fn takes_value(option: &str) -> Option<bool> {
        match option {
            "--filter" | "--include" | "--exclude" | "--kind" | "--larger-than"
            | "--smaller-than" | "--older-than" | "--newer-than" => Some(true),
            "--match-case" | "--gitignore" | "--list-affected" => Some(false),
            _ => None,
        }
    }

    pub fn set(&mut self, option: &str, value: &OsStr) -> Result<(), String> {
        if option == "--filter" {
            if value.is_empty() {
                return Err("--filter requires the path of a rules file".into());
            }
            self.file = Some(PathBuf::from(value));
            return Ok(());
        }
        let text = value
            .to_str()
            .ok_or_else(|| format!("{option} requires a UTF-8 value"))?;
        match option {
            "--include" => self.includes.push(glob(text)),
            "--exclude" => self.excludes.push(glob(text)),
            "--kind" => self.kinds.push(match text {
                "file" => FilterKind::File,
                "folder" => FilterKind::Folder,
                "empty-folder" => FilterKind::EmptyFolder,
                "link" => FilterKind::Link,
                "special" => FilterKind::Special,
                _ => {
                    return Err("--kind must be file, folder, empty-folder, link or special".into());
                }
            }),
            "--larger-than" | "--smaller-than" => {
                self.conditions.push(FilterRule::Size(SizeRule {
                    test: if option == "--larger-than" {
                        SizeTest::LargerThan
                    } else {
                        SizeTest::SmallerThan
                    },
                    value: parse_size(Some(text), option)?,
                }))
            }
            "--older-than" | "--newer-than" => {
                // An age ends in its unit, a date in a digit or in Z.
                let age = text.ends_with(['h', 'd', 'w']);
                let test = match (option, age) {
                    ("--older-than", true) => DateTest::OlderThan,
                    ("--older-than", false) => DateTest::Before,
                    (_, true) => DateTest::NewerThan,
                    (_, false) => DateTest::Since,
                };
                self.conditions.push(FilterRule::Modified(DateRule {
                    test,
                    value: text.to_owned(),
                }));
            }
            "--match-case" => self.match_case = true,
            "--gitignore" => self.gitignore = true,
            "--list-affected" => self.list = true,
            _ => unreachable!("a filter option"),
        }
        Ok(())
    }

    fn has_short_rules(&self) -> bool {
        self.includes_by_short_rules() || !self.excludes.is_empty()
    }

    fn includes_by_short_rules(&self) -> bool {
        !(self.includes.is_empty() && self.kinds.is_empty() && self.conditions.is_empty())
    }

    /// Whether the options choose something by rules.
    pub fn has_rules(&self) -> bool {
        self.file.is_some() || self.resolved.is_some() || self.has_short_rules()
    }

    /// Whether the rules say what to take, not only what to leave out.
    pub fn includes_something(&self) -> bool {
        self.file.is_some() || self.includes_by_short_rules()
    }

    /// Whether there is an option for files on disk.
    pub fn wants_inputs(&self) -> bool {
        self.gitignore
    }

    pub fn wants_list(&self) -> bool {
        self.list
    }

    /// The rules of the options, for a preset to be resolved with.
    pub fn chosen_rules(&self) -> Result<Option<FilterRules>, String> {
        self.check()?;
        match &self.file {
            Some(path) => read_rules(path).map(Some),
            None => Ok(self.clone().rules()),
        }
    }

    /// Use `rules`, what a preset and the options gave, instead of the
    /// options.
    pub fn resolve(&mut self, rules: Option<FilterRules>, gitignore: bool) {
        *self = Self {
            resolved: rules,
            gitignore,
            list: self.list,
            ..Self::default()
        };
    }

    fn check(&self) -> Result<(), String> {
        if self.file.is_some() && (self.has_short_rules() || self.match_case) {
            return Err(
                "--filter names a file with the whole filter; the other filter options cannot be combined with it"
                    .into(),
            );
        }
        if self.match_case && self.includes.is_empty() && self.excludes.is_empty() {
            return Err("--match-case applies to --include and --exclude".into());
        }
        Ok(())
    }

    /// Read the rules file, if any, and check the rules. Call it when the
    /// other options are known to be right.
    pub fn finish(self) -> Result<Filter, String> {
        self.check()?;
        if self.list && !self.has_rules() {
            return Err("--list-affected needs a filter, such as --include '*.log'".into());
        }
        let (gitignore, list) = (self.gitignore, self.list);
        let program = match &self.file {
            Some(path) => {
                let rules = read_rules(path)?;
                Some(
                    FilterProgram::compile(&rules)
                        .map_err(|error| format!("{}: {error}", escaped(path)))?,
                )
            }
            None => self
                .rules()
                .map(|rules| FilterProgram::compile(&rules).map_err(|error| error.to_string()))
                .transpose()?,
        };
        Ok(Filter {
            program,
            gitignore,
            list,
        })
    }

    /// The rules of the short options: one of the names, one of the kinds,
    /// and every size and date, without what is excluded.
    fn rules(mut self) -> Option<FilterRules> {
        if self.resolved.is_some() {
            return self.resolved;
        }
        if !self.has_rules() {
            return None;
        }
        for rule in self.includes.iter_mut().chain(&mut self.excludes) {
            if let FilterRule::Name(text) | FilterRule::Path(text) = rule {
                text.match_case = self.match_case;
            }
        }
        let kinds = self.kinds.into_iter().map(FilterRule::Kind).collect();
        let mut include: Vec<_> = [one_of(self.includes), one_of(kinds)]
            .into_iter()
            .flatten()
            .collect();
        include.extend(self.conditions);
        let include = match include.len() {
            0 => FilterRule::Everything,
            1 => include.remove(0),
            _ => FilterRule::All(include),
        };
        Some(FilterRules::new(include, one_of(self.excludes)))
    }
}

/// A pattern with a slash is for the path, and one without for the name. A
/// slash at the end means folders only.
fn glob(text: &str) -> FilterRule {
    let rule = TextRule {
        test: TextTest::Glob,
        value: text.to_owned(),
        match_case: false,
    };
    if text.strip_suffix('/').unwrap_or(text).contains('/') {
        FilterRule::Path(rule)
    } else {
        FilterRule::Name(rule)
    }
}

fn one_of(mut rules: Vec<FilterRule>) -> Option<FilterRule> {
    match rules.len() {
        0 => None,
        1 => Some(rules.remove(0)),
        _ => Some(FilterRule::Any(rules)),
    }
}

fn escaped(path: &std::path::Path) -> String {
    escape_display(&path.to_string_lossy())
}

fn read_rules(path: &std::path::Path) -> Result<FilterRules, String> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| {
            file.take(MAX_FILTER_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|error| format!("could not read {}: {error}", escaped(path)))?;
    FilterRules::from_json(&bytes).map_err(|error| format!("{}: {error}", escaped(path)))
}

impl Filter {
    /// The filter for files on disk, for create and update.
    pub fn into_input(self) -> Option<InputFilter> {
        (self.program.is_some() || self.gitignore).then(|| InputFilter {
            program: self.program,
            clock: FilterClock::system(),
            gitignore: self.gitignore,
        })
    }
}

/// What a filter took from the opened archive.
pub(crate) struct Affected {
    selection: FilterSelection,
    pub entries: BTreeSet<EntryId>,
}

impl Affected {
    pub fn find(
        program: &FilterProgram,
        snapshot: &ArchiveSnapshot,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        let removed = BTreeSet::new();
        // One command opens the archive once and stages nothing before the
        // filter, so there is one generation.
        let generation = 0;
        let selection = filter_archive(
            program,
            snapshot,
            ArchiveEdits {
                removed: &removed,
                renamed: &Default::default(),
                utf8: &Default::default(),
                archive_comment: None,
                new_folders: &NewFolders::new(),
                files: &NO_STAGED_FILES,
            },
            &FilterClock::system(),
            generation,
            cancel,
        )?;
        let entries = selection.entries(&FilterScope::new(snapshot, generation))?;
        Ok(Self { selection, entries })
    }

    /// A line for standard error when entries stayed out because a value is
    /// missing.
    pub fn undecided_note(&self) -> Option<String> {
        let count = self.selection.undecided().len();
        (count != 0).then(|| {
            format!(
                "arcforge-cli: {} left out: the filter needs a value the archive does not have. --list-affected names {}.",
                counted(count, "entry was", "entries were"),
                if count == 1 { "it" } else { "them" },
            )
        })
    }

    fn rows<'a>(
        &'a self,
        snapshot: &'a ArchiveSnapshot,
    ) -> impl Iterator<Item = (&'a ArchiveEntry, Option<&'a str>)> {
        self.selection.items().iter().filter_map(|taken| {
            let folder = taken
                .folder
                .map(|folder| self.selection.matched_folders()[folder].path.as_str());
            Some((entry(snapshot, &taken.item)?, folder))
        })
    }

    /// "12 files and 2 folders, 3456 bytes", for a sentence.
    pub fn summary(&self) -> String {
        let counts = self.selection.counts();
        let mut text = format!(
            "{} and {}, {} bytes",
            counted(counts.files, "file", "files"),
            counted(counts.folders, "folder", "folders"),
            counts.bytes
        );
        if counts.unknown_sizes != 0 {
            text.push_str(&format!(
                " and {} of unknown size",
                counted(counts.unknown_sizes, "file", "files")
            ));
        }
        text
    }

    /// The exact entries, without doing anything with them.
    pub fn list(
        &self,
        snapshot: &ArchiveSnapshot,
        json: bool,
        csv: bool,
        stdout: &mut dyn Write,
    ) -> Output {
        if csv {
            return listing_csv::output(listing_csv::write_affected(
                snapshot,
                self.rows(snapshot),
                stdout,
            ));
        }
        if json {
            return self.json(snapshot);
        }
        let mut text = format!(
            "Snapshot: {}\nMetadata revision: {}\nID\tSize\tFolder\tName\n",
            snapshot.id, snapshot.metadata_revision
        );
        for (entry, folder) in self.rows(snapshot) {
            text.push_str(&format!(
                "{}\t{}\t{}\t{}\n",
                entry.id,
                entry
                    .recorded_size()
                    .map_or_else(|| "?".into(), |size| size.to_string()),
                folder.map_or_else(|| "-".into(), escape_display),
                entry.name.shown()
            ));
        }
        text.push_str(&format!("{}.\n", self.summary()));
        let undecided = self.selection.undecided();
        if !undecided.is_empty() {
            text.push_str(&format!(
                "{} left out for a missing value:\n",
                counted(undecided.len(), "entry is", "entries are")
            ));
            for item in undecided {
                if let Some(entry) = entry(snapshot, &item.item) {
                    text.push_str(&format!(
                        "{}\tno {}\t{}\n",
                        entry.id,
                        MissingValue::names(&item.missing),
                        entry.name.shown()
                    ));
                }
            }
        }
        Output { code: 0, text }
    }

    fn json(&self, snapshot: &ArchiveSnapshot) -> Output {
        #[derive(serde::Serialize)]
        struct Row<'a> {
            id: EntryId,
            kind: &'static str,
            path: &'a str,
            size: Option<u64>,
            /// The matched folder that brought the entry in.
            #[serde(skip_serializing_if = "Option::is_none")]
            folder: Option<&'a str>,
            #[serde(skip_serializing_if = "<[_]>::is_empty")]
            missing: &'a [MissingValue],
        }
        fn row<'a>(
            entry: &'a ArchiveEntry,
            folder: Option<&'a str>,
            missing: &'a [MissingValue],
        ) -> Row<'a> {
            Row {
                id: entry.id,
                kind: listing_csv::kind(entry),
                path: &entry.name.display,
                size: entry.recorded_size(),
                folder,
                missing,
            }
        }
        let entries: Vec<_> = self
            .rows(snapshot)
            .map(|(entry, folder)| row(entry, folder, &[]))
            .collect();
        let undecided: Vec<_> = self
            .selection
            .undecided()
            .iter()
            .filter_map(|item| Some(row(entry(snapshot, &item.item)?, None, &item.missing)))
            .collect();
        json_output(&serde_json::json!({
            "kind": "affected",
            "data": {
                "snapshot_id": snapshot.id,
                "metadata_revision": snapshot.metadata_revision,
                "counts": self.selection.counts(),
                "entries": entries,
                "matched_folders": self.selection.matched_folders(),
                "folders_without_a_record": self.selection.implied_folders(),
                "undecided": undecided,
            }
        }))
    }
}

fn entry<'a>(snapshot: &'a ArchiveSnapshot, item: &ArchiveItem) -> Option<&'a ArchiveEntry> {
    match item {
        ArchiveItem::Entry(id) => snapshot.entry(*id),
        // Only an edit stages anything, and it uses the filter first.
        _ => None,
    }
}

fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// The result of a command whose filter took nothing. A delete changes
/// nothing, which is what was asked. For the others a wrong pattern would
/// look like a test that passed, so they fail.
pub(crate) fn nothing_taken(operation: &str, json: bool) -> Output {
    if operation == "delete" {
        return if json {
            json_output(&serde_json::json!({"kind": "delete", "data": {"changed": false}}))
        } else {
            Output {
                code: 0,
                text: "The filter takes no entries; no archive was written.\n".into(),
            }
        };
    }
    Output {
        code: 4,
        text: if json {
            format!(
                "{}\n",
                serde_json::json!({"kind": "error", "data": {
                    "exit_code": 4,
                    "error": {"kind": "filter_takes_nothing"},
                }})
            )
        } else {
            format!(
                "arcforge-cli: the filter takes no entries, so there is nothing to {operation}.\n"
            )
        },
    }
}
