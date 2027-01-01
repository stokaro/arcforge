//! The rules of a filter while the user edits them (#47).
//!
//! [`FilterRules`] is a tree of checked rules. A window shows it as a list
//! with indented groups, and a rule in it can be unfinished: a pattern
//! without text, or a size that is not a number yet. [`Editor`] holds that
//! list and turns into [`FilterRules`] once every rule has its value.

use arcforge_core::archive::{
    DateRule, DateTest, FilterKind, FilterRule, FilterRules, SizeRule, SizeTest, TextRule, TextTest,
};

/// How the rules of a group belong together.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Group {
    All,
    Any,
    None,
}

impl Group {
    pub(super) const ALL: [Self; 3] = [Self::All, Self::Any, Self::None];

    fn words(self) -> &'static str {
        match self {
            Self::All => "all of these",
            Self::Any => "any of these",
            Self::None => "none of these",
        }
    }

    fn rule(self, rules: Vec<FilterRule>) -> FilterRule {
        match self {
            Self::All => FilterRule::All(rules),
            Self::Any => FilterRule::Any(rules),
            Self::None => FilterRule::None(rules),
        }
    }
}

/// What a rule looks at and how it compares. The window offers every one of
/// them in a single list, so a rule is a condition and its value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Condition {
    Name(TextTest),
    Path(TextTest),
    Kind,
    Size(SizeTest),
    Modified(DateTest),
    /// Only in a filter from a file: the window needs no such rule.
    Everything,
}

const TEXT_TESTS: [(TextTest, &str); 6] = [
    (TextTest::Is, "is"),
    (TextTest::Contains, "contains"),
    (TextTest::StartsWith, "starts with"),
    (TextTest::EndsWith, "ends with"),
    (TextTest::Glob, "matches pattern"),
    (TextTest::Regex, "matches regular expression"),
];

const KINDS: [(FilterKind, &str); 5] = [
    (FilterKind::File, "File"),
    (FilterKind::Folder, "Folder"),
    (FilterKind::EmptyFolder, "Empty folder"),
    (FilterKind::Link, "Symbolic link"),
    (FilterKind::Special, "Device, pipe or socket"),
];

/// Which values a condition takes. A value stays when the condition changes
/// to another one of the same class.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Class {
    Text,
    Kind,
    Size,
    Date,
    Age,
    Nothing,
}

impl Condition {
    /// Every condition the window offers, in the order of its list.
    pub(super) fn all() -> Vec<Self> {
        TEXT_TESTS
            .iter()
            .map(|(test, _)| Self::Name(*test))
            .chain(TEXT_TESTS.iter().map(|(test, _)| Self::Path(*test)))
            .chain([
                Self::Kind,
                Self::Size(SizeTest::LargerThan),
                Self::Size(SizeTest::SmallerThan),
                Self::Size(SizeTest::Is),
                Self::Modified(DateTest::Before),
                Self::Modified(DateTest::Since),
                Self::Modified(DateTest::OlderThan),
                Self::Modified(DateTest::NewerThan),
            ])
            .collect()
    }

    pub(super) fn label(self) -> String {
        let text = |subject: &str, test: TextTest| {
            let words = TEXT_TESTS
                .iter()
                .find(|(one, _)| *one == test)
                .map_or("", |(_, words)| words);
            format!("{subject} {words}")
        };
        match self {
            Self::Name(test) => text("Name", test),
            Self::Path(test) => text("Path", test),
            Self::Kind => "Kind is".into(),
            Self::Size(SizeTest::LargerThan) => "Size is larger than".into(),
            Self::Size(SizeTest::SmallerThan) => "Size is smaller than".into(),
            Self::Size(SizeTest::Is) => "Size is".into(),
            Self::Modified(DateTest::Before) => "Modified before".into(),
            Self::Modified(DateTest::Since) => "Modified on or after".into(),
            Self::Modified(DateTest::OlderThan) => "Modified earlier than this long ago".into(),
            Self::Modified(DateTest::NewerThan) => "Modified within the last".into(),
            Self::Everything => "Every entry".into(),
        }
    }

    /// An example of a value.
    pub(super) fn hint(self) -> &'static str {
        match self {
            Self::Name(TextTest::Glob) => "*.jpg",
            Self::Path(TextTest::Glob) => "photos/**/*.jpg",
            Self::Name(TextTest::Regex) => r"^IMG_\d+",
            Self::Path(TextTest::Regex) => r"^photos/\d{4}/",
            Self::Name(_) | Self::Path(_) | Self::Kind | Self::Everything => "",
            Self::Size(_) => "10 MB",
            Self::Modified(DateTest::Before | DateTest::Since) => "2026-01-31",
            Self::Modified(_) => "30d",
        }
    }

    /// What the value means.
    pub(super) fn help(self) -> &'static str {
        match self {
            Self::Name(TextTest::Glob) => {
                "* is any text, ? one character, [a-z] one of a range, {jpg,png} either. A / at the end takes folders only."
            }
            Self::Path(TextTest::Glob) => {
                "The path starts at the top of the archive. * stays in one folder, and ** goes through any number of them."
            }
            Self::Name(TextTest::Regex) => {
                "Found anywhere in the name, unless it has ^ and $ for its ends."
            }
            Self::Path(TextTest::Regex) => {
                "Found anywhere in the path, unless it has ^ and $ for its ends."
            }
            Self::Name(_) => "The name of the file or folder, without its path.",
            Self::Path(_) => "The path from the top of the archive, such as photos/2026/a.jpg.",
            Self::Kind => "A folder brings everything in it.",
            Self::Size(_) => {
                "Bytes, or a number with KB, MB, GB, KiB, MiB or GiB. A folder has no size."
            }
            Self::Modified(DateTest::Before | DateTest::Since) => {
                "A date, or a date and time such as 2026-01-31 18:00. The date of a folder does not count."
            }
            Self::Modified(_) => {
                "Hours, days or weeks: 12h, 30d or 2w. The date of a folder does not count."
            }
            Self::Everything => "",
        }
    }

    fn class(self) -> Class {
        match self {
            Self::Name(_) | Self::Path(_) => Class::Text,
            Self::Kind => Class::Kind,
            Self::Size(_) => Class::Size,
            Self::Modified(DateTest::Before | DateTest::Since) => Class::Date,
            Self::Modified(_) => Class::Age,
            Self::Everything => Class::Nothing,
        }
    }

    pub(super) fn takes_text(self) -> bool {
        !matches!(self.class(), Class::Kind | Class::Nothing)
    }

    pub(super) fn has_case(self) -> bool {
        self.class() == Class::Text
    }
}

/// One rule of the list with its value as the user typed it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Leaf {
    pub condition: Condition,
    pub text: String,
    /// For [`Condition::Kind`].
    pub kind: FilterKind,
    pub match_case: bool,
}

impl Leaf {
    fn new() -> Self {
        Self {
            condition: Condition::Name(TextTest::Contains),
            text: String::new(),
            kind: FilterKind::File,
            match_case: false,
        }
    }

    fn of(rule: &FilterRule) -> Self {
        let leaf = |condition, text: String, match_case| Self {
            condition,
            text,
            match_case,
            ..Self::new()
        };
        match rule {
            FilterRule::Name(text) => leaf(
                Condition::Name(text.test),
                text.value.clone(),
                text.match_case,
            ),
            FilterRule::Path(text) => leaf(
                Condition::Path(text.test),
                text.value.clone(),
                text.match_case,
            ),
            FilterRule::Kind(kind) => Self {
                condition: Condition::Kind,
                kind: *kind,
                ..Self::new()
            },
            FilterRule::Size(size) => {
                leaf(Condition::Size(size.test), size_text(size.value), false)
            }
            FilterRule::Modified(date) => {
                leaf(Condition::Modified(date.test), date.value.clone(), false)
            }
            // Groups are nodes of their own.
            _ => leaf(Condition::Everything, String::new(), false),
        }
    }

    /// The rule, or what is wrong with the value.
    pub(super) fn rule(&self) -> Result<FilterRule, String> {
        let text = |test| TextRule {
            test,
            value: self.text.clone(),
            match_case: self.match_case,
        };
        Ok(match self.condition {
            Condition::Name(test) => FilterRule::Name(text(test)),
            Condition::Path(test) => FilterRule::Path(text(test)),
            Condition::Kind => FilterRule::Kind(self.kind),
            Condition::Size(test) => FilterRule::Size(SizeRule {
                test,
                value: parse_size(&self.text)?,
            }),
            Condition::Modified(test) => FilterRule::Modified(DateRule {
                test,
                value: self.text.trim().to_owned(),
            }),
            Condition::Everything => FilterRule::Everything,
        })
    }

    /// The rule as a line of the list.
    fn line(&self) -> String {
        let label = self.condition.label();
        match self.condition.class() {
            Class::Nothing => label,
            Class::Kind => format!("{label} {}", kind_label(self.kind).to_lowercase()),
            Class::Text => format!(
                "{label} “{}”{}",
                arcforge_core::archive::escape_display(&self.text),
                if self.match_case {
                    ", with its case"
                } else {
                    ""
                }
            ),
            _ if self.text.trim().is_empty() => format!("{label} …"),
            Class::Age => match self.condition {
                Condition::Modified(DateTest::OlderThan) => {
                    format!("Modified more than {} ago", self.text.trim())
                }
                _ => format!("{label} {}", self.text.trim()),
            },
            _ => format!("{label} {}", self.text.trim()),
        }
    }
}

pub(super) fn kinds() -> Vec<FilterKind> {
    KINDS.iter().map(|(kind, _)| *kind).collect()
}

pub(super) fn kind_label(kind: FilterKind) -> &'static str {
    KINDS
        .iter()
        .find(|(one, _)| *one == kind)
        .map_or("", |(_, label)| label)
}

const SIZE_UNITS: [(&str, u64); 6] = [
    ("GiB", 1 << 30),
    ("GB", 1_000_000_000),
    ("MiB", 1 << 20),
    ("MB", 1_000_000),
    ("KiB", 1 << 10),
    ("KB", 1_000),
];

fn parse_size(text: &str) -> Result<u64, String> {
    let wrong = || "enter a whole number with a unit, such as 10 MB or 512 KiB".to_owned();
    let text = text.trim();
    #[cfg(target_os = "macos")]
    if text.starts_with(['-', '−']) {
        return Err("enter a nonnegative size, such as 0 bytes or 2 KiB".into());
    }
    let digits = text
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(digits);
    let unit = unit.trim();
    let scale = if ["", "b", "byte", "bytes"].contains(&unit.to_ascii_lowercase().as_str()) {
        1
    } else {
        SIZE_UNITS
            .iter()
            .find(|(name, _)| {
                name.eq_ignore_ascii_case(unit)
                    || name.len() == 2 && name[..1].eq_ignore_ascii_case(unit)
            })
            .map(|(_, scale)| *scale)
            .ok_or_else(wrong)?
    };
    if number.is_empty() {
        return Err(wrong());
    }
    number
        .parse::<u64>()
        .ok()
        .and_then(|number| number.checked_mul(scale))
        .ok_or_else(|| "this size is too large".into())
}

/// `bytes` in the largest unit that says it exactly.
fn size_text(bytes: u64) -> String {
    SIZE_UNITS
        .iter()
        .find(|(_, scale)| bytes != 0 && bytes.is_multiple_of(*scale))
        .map_or_else(
            || format!("{bytes} bytes"),
            |(name, scale)| format!("{} {name}", bytes / scale),
        )
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Item {
    Group(Group),
    Leaf(Leaf),
}

/// One line of the list: a group before the rules in it, or a rule.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Node {
    /// Names the line in events. Never used again after the line is gone.
    pub key: u32,
    pub depth: usize,
    pub item: Item,
}

/// What keeps the rules from being used.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Problem {
    /// The line it is in, unless it is about the whole filter.
    pub key: Option<u32>,
    /// Starts with a small letter and has no period at the end.
    pub reason: String,
}

/// The line of the rules that take entries, and the one of those that leave
/// entries out. Both are always there.
pub(super) const INCLUDE: u32 = 0;
pub(super) const EXCLUDE: u32 = 1;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Editor {
    nodes: Vec<Node>,
    next_key: u32,
}

impl Editor {
    /// One empty rule, which takes nothing until it has a value.
    pub(super) fn new() -> Self {
        let mut editor = Self::roots(Group::All, Group::Any);
        editor.add_rule(Some(INCLUDE));
        editor
    }

    /// Whether both say the same, finished or not.
    pub(super) fn same_rules(&self, other: &Self) -> bool {
        let lines = |editor: &Self| {
            (editor.nodes.iter())
                .map(|node| (node.depth, node.item.clone()))
                .collect::<Vec<_>>()
        };
        lines(self) == lines(other)
    }

    fn roots(include: Group, exclude: Group) -> Self {
        let root = |key, group| Node {
            key,
            depth: 0,
            item: Item::Group(group),
        };
        Self {
            nodes: vec![root(INCLUDE, include), root(EXCLUDE, exclude)],
            next_key: EXCLUDE + 1,
        }
    }

    pub(super) fn of(rules: &FilterRules) -> Self {
        // A single rule stands in the group the window always has.
        fn opened(rule: &FilterRule, single: Group) -> (Group, &[FilterRule]) {
            match rule {
                FilterRule::All(rules) => (Group::All, rules),
                FilterRule::Any(rules) => (Group::Any, rules),
                FilterRule::None(rules) => (Group::None, rules),
                FilterRule::Everything => (single, &[]),
                rule => (single, std::slice::from_ref(rule)),
            }
        }
        let (include, taken) = opened(&rules.include, Group::All);
        let (exclude, left_out) = match &rules.exclude {
            Some(FilterRule::Everything) => {
                (Group::Any, std::slice::from_ref(&FilterRule::Everything))
            }
            Some(rule) => opened(rule, Group::Any),
            None => (Group::Any, &[][..]),
        };
        let mut editor = Self::roots(include, exclude);
        for rule in taken {
            editor.insert(INCLUDE, rule);
        }
        for rule in left_out {
            editor.insert(EXCLUDE, rule);
        }
        editor
    }

    /// Put `rule` at the end of the group with the key `group`.
    fn insert(&mut self, group: u32, rule: &FilterRule) {
        let (item, rules): (Item, &[FilterRule]) = match rule {
            FilterRule::All(rules) => (Item::Group(Group::All), rules),
            FilterRule::Any(rules) => (Item::Group(Group::Any), rules),
            FilterRule::None(rules) => (Item::Group(Group::None), rules),
            rule => (Item::Leaf(Leaf::of(rule)), &[]),
        };
        if let Some(key) = self.put(group, item) {
            for rule in rules {
                self.insert(key, rule);
            }
        }
    }

    fn put(&mut self, group: u32, item: Item) -> Option<u32> {
        let at = self.position(group)?;
        let depth = self.nodes[at].depth + 1;
        let key = self.next_key;
        self.next_key += 1;
        self.nodes.insert(self.end(at), Node { key, depth, item });
        Some(key)
    }

    fn position(&self, key: u32) -> Option<usize> {
        self.nodes.iter().position(|node| node.key == key)
    }

    /// The position after the line at `at` and everything in it.
    fn end(&self, at: usize) -> usize {
        let depth = self.nodes[at].depth;
        self.nodes[at + 1..]
            .iter()
            .position(|node| node.depth <= depth)
            .map_or(self.nodes.len(), |length| at + 1 + length)
    }

    fn parent(&self, at: usize) -> Option<usize> {
        let depth = self.nodes[at].depth;
        self.nodes[..at].iter().rposition(|node| node.depth < depth)
    }

    pub(super) fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub(super) fn node(&self, key: u32) -> Option<&Node> {
        self.nodes.iter().find(|node| node.key == key)
    }

    pub(super) fn group_mut(&mut self, key: u32) -> Option<&mut Group> {
        self.nodes
            .iter_mut()
            .find(|node| node.key == key)
            .and_then(|node| match &mut node.item {
                Item::Group(group) => Some(group),
                Item::Leaf(_) => None,
            })
    }

    pub(super) fn leaf_mut(&mut self, key: u32) -> Option<&mut Leaf> {
        self.nodes
            .iter_mut()
            .find(|node| node.key == key)
            .and_then(|node| match &mut node.item {
                Item::Leaf(leaf) => Some(leaf),
                Item::Group(_) => None,
            })
    }

    pub(super) fn set_condition(&mut self, key: u32, condition: Condition) {
        if let Some(leaf) = self.leaf_mut(key) {
            if leaf.condition.class() != condition.class() {
                leaf.text.clear();
            }
            leaf.condition = condition;
            leaf.match_case &= condition.has_case();
        }
    }

    /// Add an empty rule after the rule `selected`, or at the end of the
    /// group `selected`. Returns its key.
    pub(super) fn add_rule(&mut self, selected: Option<u32>) -> u32 {
        self.add(selected, Item::Leaf(Leaf::new()))
    }

    /// Add a group with one empty rule, as a group without any says nothing.
    /// Returns the group's key.
    pub(super) fn add_group(&mut self, selected: Option<u32>) -> u32 {
        let group = self.add(selected, Item::Group(Group::Any));
        self.add_rule(Some(group));
        group
    }

    fn add(&mut self, selected: Option<u32>, item: Item) -> u32 {
        let at = selected.and_then(|key| self.position(key)).unwrap_or(0);
        if matches!(self.nodes[at].item, Item::Group(_)) {
            let group = self.nodes[at].key;
            return self.put(group, item).expect("the group is in the list");
        }
        let (key, depth) = (self.next_key, self.nodes[at].depth);
        self.next_key += 1;
        self.nodes.insert(at + 1, Node { key, depth, item });
        key
    }

    pub(super) fn can_remove(&self, key: Option<u32>) -> bool {
        key.is_some_and(|key| key > EXCLUDE && self.position(key).is_some())
    }

    /// Remove a line with everything in it, and a group it leaves empty.
    /// Returns the line to select next.
    pub(super) fn remove(&mut self, key: u32) -> Option<u32> {
        if !self.can_remove(Some(key)) {
            return None;
        }
        let mut at = self.position(key)?;
        let mut end = self.end(at);
        while let Some(parent) = self.parent(at)
            && self.nodes[parent].depth > 0
            && parent + 1 == at
            && self.end(parent) == end
        {
            at = parent;
            end = self.end(parent);
        }
        self.nodes.drain(at..end);
        self.nodes[..at].last().map(|node| node.key)
    }

    /// The rules as they are stored and run.
    pub(super) fn rules(&self) -> Result<FilterRules, Problem> {
        let exclude = self.position(EXCLUDE).expect("the line is always there");
        let include = match self.children(0)? {
            rules if rules.is_empty() => FilterRule::Everything,
            rules => self.grouped(0, rules),
        };
        let exclude = match self.children(exclude)? {
            rules if rules.is_empty() => None,
            rules => Some(self.grouped(exclude, rules)),
        };
        Ok(FilterRules::new(include, exclude))
    }

    /// The rules in the group at `at`.
    fn children(&self, at: usize) -> Result<Vec<FilterRule>, Problem> {
        let mut rules = Vec::new();
        let mut child = at + 1;
        let end = self.end(at);
        while child < end {
            let node = &self.nodes[child];
            rules.push(match &node.item {
                Item::Group(_) => {
                    let rules = self.children(child)?;
                    self.grouped(child, rules)
                }
                Item::Leaf(leaf) => leaf.rule().map_err(|reason| Problem {
                    key: Some(node.key),
                    reason,
                })?,
            });
            child = self.end(child);
        }
        Ok(rules)
    }

    fn grouped(&self, at: usize, rules: Vec<FilterRule>) -> FilterRule {
        match self.nodes[at].item {
            Item::Group(group) => group.rule(rules),
            Item::Leaf(_) => FilterRule::All(rules),
        }
    }

    /// Every rule that is not a group, with the key of its line.
    pub(super) fn leaves(&self) -> Vec<(u32, FilterRule)> {
        self.nodes
            .iter()
            .filter_map(|node| match &node.item {
                Item::Leaf(leaf) => Some((node.key, leaf.rule().ok()?)),
                Item::Group(_) => None,
            })
            .collect()
    }

    /// The text of the line at `at`, without its indent.
    pub(super) fn line(&self, at: usize) -> String {
        let node = &self.nodes[at];
        let empty = self.end(at) == at + 1;
        match (&node.item, node.key) {
            (Item::Leaf(leaf), _) => leaf.line(),
            (Item::Group(_), INCLUDE) if empty => "Take every entry".into(),
            (Item::Group(_), EXCLUDE) if empty => "Leave nothing out".into(),
            (Item::Group(group), INCLUDE) => format!("Take entries that match {}:", group.words()),
            (Item::Group(group), EXCLUDE) => {
                format!("Leave out entries that match {}:", group.words())
            }
            (Item::Group(group), _) => {
                let words = group.words();
                format!("{}{}:", words[..1].to_uppercase(), &words[1..])
            }
        }
    }

    /// The whole filter in one line, for a list of saved filters.
    pub(super) fn summary(&self) -> String {
        let part = |at: usize| {
            let Item::Group(group) = self.nodes[at].item else {
                return String::new();
            };
            self.joined(at, group)
        };
        let exclude = self.position(EXCLUDE).expect("the line is always there");
        let (taken, left_out) = (part(0), part(exclude));
        match (taken.is_empty(), left_out.is_empty()) {
            (true, true) => "Every entry".into(),
            (false, true) => taken,
            (true, false) => format!("Every entry but not: {left_out}"),
            (false, false) => format!("{taken}; but not: {left_out}"),
        }
    }

    fn joined(&self, at: usize, group: Group) -> String {
        let mut parts = Vec::new();
        let mut child = at + 1;
        let end = self.end(at);
        while child < end {
            parts.push(match &self.nodes[child].item {
                Item::Leaf(leaf) => leaf.line(),
                Item::Group(group) => format!("({})", self.joined(child, *group)),
            });
            child = self.end(child);
        }
        let joined = parts.join(if group == Group::All { " and " } else { " or " });
        if group == Group::None && !joined.is_empty() {
            format!("not ({joined})")
        } else {
            joined
        }
    }
}

#[cfg(test)]
mod tests {
    use arcforge_core::settings::Settings;

    use super::*;

    fn name(test: TextTest, value: &str) -> FilterRule {
        FilterRule::Name(TextRule {
            test,
            value: value.into(),
            match_case: false,
        })
    }

    fn lines(editor: &Editor) -> Vec<String> {
        (0..editor.nodes().len())
            .map(|at| {
                let indent = "  ".repeat(editor.nodes()[at].depth);
                format!("{indent}{}", editor.line(at))
            })
            .collect()
    }

    #[test]
    fn every_saved_filter_comes_back_from_the_list_as_it_was() {
        let date = |test, value: &str| {
            FilterRule::Modified(DateRule {
                test,
                value: value.into(),
            })
        };
        let size = |test, value| FilterRule::Size(SizeRule { test, value });
        let mut filters: Vec<FilterRules> = Settings::default()
            .saved::<FilterRules>()
            .items()
            .iter()
            .filter_map(|item| item.value.clone().ok())
            .collect();
        assert_eq!(filters.len(), 3);
        filters.push(FilterRules::new(FilterRule::Everything, None));
        filters.push(FilterRules::new(
            FilterRule::None(vec![
                name(TextTest::Regex, "^a"),
                FilterRule::All(vec![
                    size(SizeTest::LargerThan, 10_000_000),
                    size(SizeTest::SmallerThan, 3 << 30),
                    size(SizeTest::Is, 1023),
                    FilterRule::Any(vec![
                        date(DateTest::Before, "2026-01-31"),
                        date(DateTest::OlderThan, "30d"),
                        FilterRule::Everything,
                    ]),
                ]),
                FilterRule::Kind(FilterKind::Link),
            ]),
            Some(FilterRule::Any(vec![
                name(TextTest::Is, "keep"),
                FilterRule::None(vec![name(TextTest::EndsWith, ".c")]),
            ])),
        ));
        for rules in filters {
            assert_eq!(
                Editor::of(&Editor::of(&rules).rules().unwrap()).rules(),
                Editor::of(&rules).rules()
            );
            let back = Editor::of(&rules).rules().unwrap();
            // A single rule may gain the group the window shows it in.
            if matches!(
                rules.include,
                FilterRule::All(_)
                    | FilterRule::Any(_)
                    | FilterRule::None(_)
                    | FilterRule::Everything
            ) {
                assert_eq!(back, rules);
            } else {
                assert_eq!(back.include, FilterRule::All(vec![rules.include]));
            }
        }
    }

    #[test]
    fn the_list_is_indented_by_groups_and_says_what_each_rule_does() {
        let rules = FilterRules::new(
            FilterRule::Any(vec![
                FilterRule::All(vec![
                    FilterRule::Kind(FilterKind::Folder),
                    name(TextTest::Is, "build"),
                ]),
                name(TextTest::Glob, "*.tmp"),
            ]),
            Some(FilterRule::Size(SizeRule {
                test: SizeTest::LargerThan,
                value: 1 << 20,
            })),
        );
        let editor = Editor::of(&rules);
        assert_eq!(
            lines(&editor),
            [
                "Take entries that match any of these:",
                "  All of these:",
                "    Kind is folder",
                "    Name is “build”",
                "  Name matches pattern “*.tmp”",
                "Leave out entries that match any of these:",
                "  Size is larger than 1 MiB",
            ]
        );
        assert_eq!(
            editor.summary(),
            "(Kind is folder and Name is “build”) or Name matches pattern “*.tmp”; but not: Size is larger than 1 MiB"
        );
        let all = Editor::of(&FilterRules::new(FilterRule::Everything, None));
        assert_eq!(lines(&all), ["Take every entry", "Leave nothing out"]);
        assert_eq!(all.summary(), "Every entry");
    }

    #[test]
    fn rules_go_where_the_selection_is_and_an_empty_group_goes_away() {
        let mut editor = Editor::new();
        let first = editor.nodes()[1].key;
        let second = editor.add_rule(Some(first));
        let group = editor.add_group(Some(first));
        let inner = editor.nodes()[3].key;
        let out = editor.add_rule(Some(EXCLUDE));
        let depths: Vec<(u32, usize)> = editor
            .nodes()
            .iter()
            .map(|node| (node.key, node.depth))
            .collect();
        assert_eq!(
            depths,
            [
                (INCLUDE, 0),
                (first, 1),
                (group, 1),
                (inner, 2),
                (second, 1),
                (EXCLUDE, 0),
                (out, 1)
            ]
        );
        assert!(!editor.can_remove(Some(INCLUDE)) && !editor.can_remove(Some(EXCLUDE)));
        assert!(!editor.can_remove(None));
        assert_eq!(editor.remove(inner), Some(first), "with its empty group");
        assert_eq!(editor.node(group), None);
        assert_eq!(editor.remove(second), Some(first));
        assert_eq!(editor.remove(first), Some(INCLUDE));
        assert_eq!(editor.remove(INCLUDE), None);
        assert_eq!(editor.remove(second), None, "removed twice");
        assert_eq!(editor.nodes().len(), 3);
        assert_eq!(
            lines(&editor)[0],
            "Take every entry",
            "the last rule may go: the list then shows every entry"
        );
    }

    #[test]
    fn a_value_stays_for_a_condition_that_can_use_it() {
        let mut editor = Editor::new();
        let key = editor.nodes()[1].key;
        let leaf = editor.leaf_mut(key).unwrap();
        leaf.text = "a.txt".into();
        leaf.match_case = true;
        editor.set_condition(key, Condition::Path(TextTest::Glob));
        let leaf = editor.leaf_mut(key).unwrap().clone();
        assert_eq!((leaf.text.as_str(), leaf.match_case), ("a.txt", true));
        editor.set_condition(key, Condition::Size(SizeTest::Is));
        let leaf = editor.leaf_mut(key).unwrap().clone();
        assert_eq!((leaf.text.as_str(), leaf.match_case), ("", false));
        assert_eq!(
            editor.rules().unwrap_err(),
            Problem {
                key: Some(key),
                reason: "enter a whole number with a unit, such as 10 MB or 512 KiB".into(),
            }
        );
    }

    #[test]
    fn sizes_are_read_with_their_units_and_written_exactly() {
        for (text, bytes) in [
            ("0", 0),
            ("12", 12),
            ("12 bytes", 12),
            ("10 MB", 10_000_000),
            ("10m", 10_000_000),
            ("512 kib", 512 << 10),
            (" 3GiB ", 3 << 30),
            ("1 k", 1_000),
        ] {
            assert_eq!(parse_size(text), Ok(bytes), "{text}");
            assert_eq!(parse_size(&size_text(bytes)), Ok(bytes), "{bytes}");
        }
        for text in [
            "",
            "MB",
            "1.5 GB",
            "-1",
            "10 XB",
            "10 MB x",
            "99999999999 GB",
        ] {
            assert!(parse_size(text).is_err(), "{text}");
        }
    }

    #[test]
    fn every_condition_is_offered_once_with_its_own_words() {
        let labels: Vec<String> = Condition::all().into_iter().map(Condition::label).collect();
        assert_eq!(labels.len(), 20);
        let unique: std::collections::BTreeSet<_> = labels.iter().collect();
        assert_eq!(unique.len(), labels.len());
        for condition in Condition::all() {
            assert!(!condition.help().is_empty(), "{condition:?}");
        }
    }
}
