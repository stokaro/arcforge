//! Extraction into a folder that exists: where the items go, what happens to
//! items that are already there, and the list that asks for a choice when
//! nothing was chosen. The core checks the destination; this module only
//! collects the choices and shows the result.
//!
//! Finder's Archive Utility and The Unarchiver put an archive with a single
//! top-level item straight into the folder and wrap several items in a new
//! folder. BetterZip and Windows Explorer ask about existing files with
//! Replace, Skip and Keep Both. ArcForge does both: the sheet proposes the
//! placement, and nothing is written while an existing item has no action.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, RwLock};

use arcforge_core::archive::{
    AppleDoubleAction, AppleDoubleChoice, AppleDoubleResult, AppleDoubleSkip, ArchiveEntry,
    BlockReason, ChangedName, ConflictChoice, EntryId, EntryKind, ExistingKind, ExtractionOptions,
    ExtractionPreview, ExtractionReport, NameChoice, NameProblem, OutputAction, Placement,
    PreviewItem, SEQUESTERED_FOLDER, escape_display,
};

use super::jobs::PreparedDocument;
use super::row_menu::native_choice_button;

/// The options the sheet remembers while the application runs. Placement is
/// proposed again for every extraction from what it contains, and Replace
/// applies only to the extraction it was chosen for.
#[derive(Clone, Debug)]
pub(super) struct ExtractionDefaults {
    pub files: ConflictChoice,
    pub folders: ConflictChoice,
    pub flatten: bool,
    pub skip_empty_folders: bool,
}

impl Default for ExtractionDefaults {
    fn default() -> Self {
        let options = ExtractionOptions::default();
        Self {
            files: options.files,
            folders: options.folders,
            flatten: options.flatten,
            skip_empty_folders: options.skip_empty_folders,
        }
    }
}

impl ExtractionDefaults {
    /// Start a new extraction at Ask instead of Replace or Replace if newer.
    /// With the proposed Directly in, a remembered Replace would replace the
    /// user's files in another folder, or for another archive, without a list.
    pub(super) fn forget_replacing(&mut self) {
        if matches!(
            self.files,
            ConflictChoice::Replace | ConflictChoice::KeepNewer
        ) {
            self.files = ConflictChoice::Stop;
        }
    }

    pub(super) fn options(
        &self,
        placement: Placement,
        apple_double: AppleDoubleChoice,
    ) -> ExtractionOptions {
        ExtractionOptions {
            placement,
            apple_double,
            preserve_metadata: false,
            flatten: self.flatten,
            skip_empty_folders: self.skip_empty_folders,
            // In a new folder only equal names in a flat extraction can meet;
            // Skip and Keep Both resolve them, the others refuse them.
            files: self.files,
            folders: self.folders,
            // The review shows the new names first.
            names: NameChoice::Stop,
            choices: BTreeMap::new(),
            leave_out_download_mark: false,
            remove_unfinished: false,
        }
    }
}

/// The top-level outputs of an extraction, as far as the placement needs
/// them.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) enum TopLevel {
    #[default]
    Nothing,
    /// One top-level item: a folder, or a single file.
    One {
        name: String,
        folder: bool,
    },
    Several,
}

impl TopLevel {
    /// Wrap several items in a new folder; put a single item directly in the
    /// chosen folder, as Archive Utility does. Leaving out the archive's
    /// folders spreads a single folder's files out, so then only a single
    /// file goes directly in.
    pub(super) fn placement(&self, flatten: bool) -> Placement {
        match self {
            Self::One { folder, .. } if !(flatten && *folder) => Placement::ExistingDirectory,
            _ => Placement::NewDirectory,
        }
    }
}

/// Whether extracting `entry` writes it. An AppleDouble member (`._name`)
/// is the metadata of another item and is an output only when `apple_double`
/// keeps it as a file, and `._.`, a name that ends in a dot, never is.
pub(super) fn is_output(
    document: &PreparedDocument,
    entry: &ArchiveEntry,
    apple_double: AppleDoubleChoice,
) -> bool {
    document.snapshot.apple_double(entry.id).is_none()
        || (apple_double == AppleDoubleChoice::Keep
            && entry.name.display != "._."
            && !entry.name.display.ends_with("/._."))
}

/// The folders of the `__MACOSX` tree that extraction leaves out, as the
/// core's plan does: unless `apple_double` keeps the members as files, a
/// folder there that holds a member read as metadata and no file that is
/// written is not an output.
pub(super) fn metadata_folders(
    document: &PreparedDocument,
    apple_double: AppleDoubleChoice,
) -> BTreeSet<EntryId> {
    if apple_double == AppleDoubleChoice::Keep {
        return BTreeSet::new();
    }
    let sequestered = |path: &str| {
        path == SEQUESTERED_FOLDER
            || path
                .strip_prefix(SEQUESTERED_FOLDER)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    let entries = || {
        document
            .snapshot
            .entries
            .iter()
            .filter(|entry| !document.edits.removed.contains(&entry.id))
            .map(|entry| (entry, entry.name.display.trim_end_matches('/')))
            .filter(|(_, path)| sequestered(path))
    };
    let mut held = BTreeSet::new();
    let mut written = BTreeSet::new();
    for (entry, path) in entries() {
        if document.snapshot.apple_double(entry.id).is_some() {
            held.insert(path);
        } else if entry.kind != EntryKind::Directory {
            written.insert(path);
        }
    }
    let under = |set: &BTreeSet<&str>, folder: &str| {
        let prefix = format!("{folder}/");
        set.range(prefix.as_str()..)
            .next()
            .is_some_and(|path| path.starts_with(&prefix))
    };
    entries()
        .filter(|(entry, path)| {
            entry.kind == EntryKind::Directory && under(&held, path) && !under(&written, path)
        })
        .map(|(entry, _)| entry.id)
        .collect()
}

/// The top-level outputs of the whole archive, or of the selected rows. The
/// scan ends at the second distinct name. AppleDouble members count as
/// [`is_output`] says, and the folders [`metadata_folders`] finds do not
/// count.
pub(super) fn top_level<'a>(
    document: &'a PreparedDocument,
    paths: impl IntoIterator<Item = &'a str>,
    all: bool,
    apple_double: AppleDoubleChoice,
) -> TopLevel {
    let mut found: Option<&str> = None;
    // A path with a slash after its first name, or a folder path, makes the
    // top-level item a folder.
    let mut folder = false;
    let mut check = |path: &'a str| -> bool {
        let path = path.trim_start_matches('/');
        let (name, nested) = path
            .split_once('/')
            .map_or((path, false), |(name, _)| (name, true));
        if name.is_empty() {
            return true;
        }
        folder |= nested;
        match found {
            None => {
                found = Some(name);
                true
            }
            Some(seen) => name == seen,
        }
    };
    let single = if all {
        let metadata = metadata_folders(document, apple_double);
        document
            .snapshot
            .entries
            .iter()
            .filter(|entry| !document.edits.removed.contains(&entry.id))
            .filter(|entry| is_output(document, entry, apple_double))
            .filter(|entry| !metadata.contains(&entry.id))
            .all(|entry| check(&entry.name.display))
    } else {
        paths.into_iter().all(&mut check)
    };
    match (single, found) {
        (true, Some(name)) => TopLevel::One {
            name: name.to_owned(),
            folder,
        },
        (true, None) => TopLevel::Nothing,
        (false, _) => TopLevel::Several,
    }
}

/// The items of a preview that need a choice, and the choices made so far.
pub(super) struct Conflicts {
    pub preview: Arc<ExtractionPreview>,
    /// Indices into `preview.items` of the blocked items.
    pub rows: Arc<[usize]>,
    /// Indices into `preview.changed_names` by the new path.
    names: Arc<BTreeMap<String, usize>>,
    choices: Arc<RwLock<BTreeMap<String, ConflictChoice>>>,
    summary: String,
    bulk: [bool; BULK_CHOICES.len()],
    revision: u64,
    /// The rows with a choice that fits, kept so a long list is not counted
    /// on every frame.
    chosen: usize,
}

impl Conflicts {
    /// The blocked items of `preview`. Choices made before a recheck stay in
    /// the extraction request; the preview already applied them, so every
    /// row here starts without a choice. A row for a new name starts with
    /// that name, which replaces nothing.
    pub(super) fn new(preview: ExtractionPreview) -> Self {
        let rows: Arc<[usize]> = preview
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| matches!(item.action, OutputAction::Blocked { .. }))
            .map(|(index, _)| index)
            .collect();
        let bulk = BULK_CHOICES.map(|choice| {
            rows.iter()
                .any(|&index| allowed(&preview.items[index]).contains(&choice))
        });
        let summary = conflict_summary(&preview);
        let mut names = BTreeMap::new();
        for (index, name) in preview.changed_names.iter().enumerate() {
            names.entry(name.written.clone()).or_insert(index);
        }
        let choices: BTreeMap<_, _> = rows
            .iter()
            .map(|&index| &preview.items[index])
            .filter(|item| needs_name(item))
            .map(|item| (item.path.clone(), allowed(item)[0]))
            .collect();
        Self {
            preview: Arc::new(preview),
            rows,
            names: Arc::new(names),
            chosen: choices.len(),
            choices: Arc::new(RwLock::new(choices)),
            summary,
            bulk,
            revision: 0,
        }
    }

    pub(super) fn native_rows(&self, serial: u64) -> super::ExtractionConflictRows {
        super::ExtractionConflictRows {
            serial,
            revision: self.revision,
            count: self.rows.len(),
            preview: Arc::clone(&self.preview),
            rows: Arc::clone(&self.rows),
            names: Arc::clone(&self.names),
            choices: Arc::clone(&self.choices),
        }
    }

    /// Choose for one row; a choice that does not fit the row is ignored.
    pub(super) fn set(&mut self, row: usize, choice: ConflictChoice) {
        let item = self.item(row);
        if !allowed(item).contains(&choice) {
            return;
        }
        let selected = self.choice(row);
        if selected == Some(choice) {
            return;
        }
        let path = item.path.clone();
        if selected.is_none() {
            self.chosen += 1;
        }
        self.choices
            .write()
            .expect("only the workspace changes choices")
            .insert(path, choice);
        self.revision = self.revision.wrapping_add(1);
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn has_choices(&self) -> bool {
        self.chosen != 0
    }

    pub(super) fn item(&self, row: usize) -> &PreviewItem {
        &self.preview.items[self.rows[row]]
    }

    /// The rows that are there because of a name.
    pub(super) fn name_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|&&index| needs_name(&self.preview.items[index]))
            .count()
    }

    /// The choice for a blocked row, if one was made and still fits.
    pub(super) fn choice(&self, row: usize) -> Option<ConflictChoice> {
        let choices = self
            .choices
            .read()
            .expect("only the workspace changes choices");
        choice_for(self.item(row), &choices)
    }

    pub(super) fn chosen(&self) -> usize {
        self.chosen
    }

    pub(super) fn complete(&self) -> bool {
        self.chosen() == self.rows.len()
    }

    /// Give every blocked row that allows it the same choice.
    pub(super) fn apply_to_all(&mut self, choice: ConflictChoice) {
        let mut choices = self
            .choices
            .write()
            .expect("only the workspace changes choices");
        for &index in self.rows.iter() {
            let item = &self.preview.items[index];
            if allowed(item).contains(&choice) {
                choices.insert(item.path.clone(), choice);
            }
        }
        self.revision = self.revision.wrapping_add(1);
        self.chosen = self
            .rows
            .iter()
            .filter(|&&index| choice_for(&self.preview.items[index], &choices).is_some())
            .count();
    }

    /// Whether any blocked row allows `choice`, which decides if its
    /// apply-to-all button is offered.
    pub(super) fn any_allows(&self, choice: ConflictChoice) -> bool {
        BULK_CHOICES
            .iter()
            .position(|&candidate| candidate == choice)
            .is_some_and(|index| self.bulk[index])
    }

    /// The label of an apply-to-all button.
    pub(super) fn bulk_label(&self, choice: ConflictChoice) -> &'static str {
        super::extraction_choice_label(choice, self.only_names())
    }

    /// Whether every row is there because of a name.
    pub(super) fn only_names(&self) -> bool {
        self.name_count() == self.rows.len()
    }

    /// The choices to extract with: every made choice that fits its path.
    /// A new name is accepted for the whole extraction instead, so that an
    /// existing item at the new path is still asked about.
    pub(super) fn selected_choices(&self) -> BTreeMap<String, ConflictChoice> {
        let choices = self
            .choices
            .read()
            .expect("only the workspace changes choices");
        self.rows
            .iter()
            .filter_map(|&index| {
                let item = &self.preview.items[index];
                let choice = choice_for(item, &choices)?;
                (!needs_name(item) || choice == ConflictChoice::Skip)
                    .then(|| (item.path.clone(), choice))
            })
            .collect()
    }

    /// "14 new items · 1 folder merged · 2 replaced", from the preview.
    pub(super) fn summary(&self) -> &str {
        &self.summary
    }
}

pub(super) fn choice_for(
    item: &PreviewItem,
    choices: &BTreeMap<String, ConflictChoice>,
) -> Option<ConflictChoice> {
    choices
        .get(&item.path)
        .copied()
        .filter(|choice| allowed(item).contains(choice))
}

/// Whether the row is there because the destination cannot use the name in
/// the archive.
pub(super) fn needs_name(item: &PreviewItem) -> bool {
    matches!(
        item.action,
        OutputAction::Blocked {
            reason: BlockReason::ChangedName | BlockReason::SameFolder
        }
    )
}

/// The path of a row. For a new name it has the path in the archive too.
pub(super) fn row_path(
    item: &PreviewItem,
    preview: &ExtractionPreview,
    names: &BTreeMap<String, usize>,
) -> String {
    match changed_name(item, preview, names) {
        Some(name) => changed_name_line(name),
        None => escape_display(&item.path),
    }
}

fn changed_name<'a>(
    item: &PreviewItem,
    preview: &'a ExtractionPreview,
    names: &BTreeMap<String, usize>,
) -> Option<&'a ChangedName> {
    if !needs_name(item) {
        return None;
    }
    preview.changed_names.get(*names.get(&item.path)?)
}

/// "net/xt_mark.h → xt_mark 2.h": the path in the archive and the new name,
/// or the new path when a folder above has another name too.
pub(super) fn changed_name_line(name: &ChangedName) -> String {
    let folder = |path: &str| path.rfind('/').map_or(0, |end| end + 1);
    let (old, new) = (folder(&name.path), folder(&name.written));
    let written = if name.path[..old] == name.written[..new] {
        &name.written[new..]
    } else {
        &name.written
    };
    format!(
        "{} → {}",
        escape_display(&name.path),
        escape_display(written)
    )
}

pub(super) const BULK_CHOICES: [ConflictChoice; 3] = [
    ConflictChoice::Replace,
    ConflictChoice::KeepBoth,
    ConflictChoice::Skip,
];

fn conflict_summary(preview: &ExtractionPreview) -> String {
    let mut merged = 0u64;
    let mut replaced = 0u64;
    let mut kept = 0u64;
    let mut skipped = 0u64;
    for item in &preview.items {
        match item.action {
            OutputAction::Merge => merged += 1,
            OutputAction::Replace => replaced += 1,
            OutputAction::KeepBoth { .. } => kept += 1,
            OutputAction::Skip { .. } => skipped += 1,
            OutputAction::Blocked { .. } => {}
        }
    }
    let mut parts = vec![super::counted(preview.created, "new item", "new items")];
    if !preview.changed_names.is_empty() {
        parts.push(super::counted(
            preview.changed_names.len() as u64,
            "new name",
            "new names",
        ));
    }
    if merged > 0 {
        parts.push(format!(
            "{} merged",
            super::counted(merged, "folder", "folders")
        ));
    }
    if replaced > 0 {
        parts.push(format!("{replaced} replaced"));
    }
    if kept > 0 {
        parts.push(format!("{kept} kept with a new name"));
    }
    if skipped > 0 {
        parts.push(format!("{skipped} skipped"));
    }
    parts.join(" · ")
}

/// The choices that can resolve a blocked item. A folder is never replaced
/// by a file, nothing is merged into a file, and the source archive is never
/// replaced, so those items can only be skipped or kept with a new name.
pub(super) fn allowed(item: &PreviewItem) -> &'static [ConflictChoice] {
    use ConflictChoice as C;
    let OutputAction::Blocked { reason } = item.action else {
        return &[];
    };
    let folder_there = item.existing == Some(ExistingKind::Directory);
    match reason {
        // Without a stage the item cannot be replaced safely; the review's
        // warning says why.
        BlockReason::FolderInTheWay
        | BlockReason::NotAFolder
        | BlockReason::SourceArchive
        | BlockReason::StageUnavailable => &[C::KeepBoth, C::Skip],
        BlockReason::ChangedName => &[C::KeepBoth, C::Skip],
        BlockReason::SameFolder => &[C::Merge],
        // The core names the kind mismatch; this also covers an item whose
        // kind does not match the output.
        BlockReason::Exists if item.directory != folder_there => &[C::KeepBoth, C::Skip],
        BlockReason::Exists if item.directory => &[C::Merge, C::KeepBoth, C::Skip],
        BlockReason::Exists if item.existing == Some(ExistingKind::File) => {
            &[C::Replace, C::KeepNewer, C::KeepBoth, C::Skip]
        }
        // A link's own time says nothing about the item it names.
        BlockReason::Exists => &[C::Replace, C::KeepBoth, C::Skip],
    }
}

/// The label of `choice` for one row.
pub(super) fn row_choice_label(item: &PreviewItem, choice: ConflictChoice) -> &'static str {
    super::extraction_choice_label(choice, needs_name(item))
}

pub(super) const NEW_NAME: &str = "Use new name";

/// The label of a choice in the sheet. The interface asks instead of
/// stopping, so Stop reads "Ask".
pub(super) fn choice_label(choice: ConflictChoice) -> &'static str {
    match choice {
        ConflictChoice::Stop => "Ask",
        ConflictChoice::Skip => "Skip",
        ConflictChoice::Replace => "Replace",
        ConflictChoice::KeepBoth => "Keep both",
        ConflictChoice::KeepNewer => "Replace if newer",
        ConflictChoice::Merge => "Merge",
    }
}

pub(super) const FILE_CHOICES: [ConflictChoice; 5] = [
    ConflictChoice::Stop,
    ConflictChoice::Replace,
    ConflictChoice::KeepNewer,
    ConflictChoice::KeepBoth,
    ConflictChoice::Skip,
];

/// What a flat extraction into a new folder does with two files of the same
/// name.
pub(super) const DUPLICATE_CHOICES: [ConflictChoice; 3] = [
    ConflictChoice::Stop,
    ConflictChoice::KeepBoth,
    ConflictChoice::Skip,
];

pub(super) fn duplicate_label(choice: ConflictChoice) -> &'static str {
    match choice {
        ConflictChoice::Skip => "Skip the later file",
        other => choice_label(other),
    }
}

pub(super) const FOLDER_CHOICES: [ConflictChoice; 4] = [
    ConflictChoice::Merge,
    ConflictChoice::Stop,
    ConflictChoice::KeepBoth,
    ConflictChoice::Skip,
];

/// A choice in the extraction options, before any destination checks or writes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExtractionPolicy {
    ExistingFile,
    ExistingFolder,
    DuplicateName,
}

impl ExtractionPolicy {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::ExistingFile => "If a file exists",
            Self::ExistingFolder => "If a folder exists",
            Self::DuplicateName => "If names repeat",
        }
    }

    pub(super) fn choices(self) -> &'static [ConflictChoice] {
        match self {
            Self::ExistingFile => &FILE_CHOICES,
            Self::ExistingFolder => &FOLDER_CHOICES,
            Self::DuplicateName => &DUPLICATE_CHOICES,
        }
    }

    fn labels(self) -> fn(ConflictChoice) -> &'static str {
        match self {
            Self::ExistingFile | Self::ExistingFolder => choice_label,
            Self::DuplicateName => duplicate_label,
        }
    }

    pub(super) fn label(self, choice: ConflictChoice) -> &'static str {
        self.labels()(choice)
    }

    pub(super) fn current(self, defaults: &ExtractionDefaults) -> ConflictChoice {
        match self {
            Self::ExistingFolder => defaults.folders,
            Self::DuplicateName if !DUPLICATE_CHOICES.contains(&defaults.files) => {
                ConflictChoice::Stop
            }
            Self::ExistingFile | Self::DuplicateName => defaults.files,
        }
    }

    pub(super) fn set(self, defaults: &mut ExtractionDefaults, choice: ConflictChoice) {
        match self {
            Self::ExistingFolder => defaults.folders = choice,
            Self::ExistingFile | Self::DuplicateName => defaults.files = choice,
        }
    }

    pub(super) fn is_visible(self, placement: Placement, flatten: bool) -> bool {
        match self {
            Self::ExistingFile | Self::ExistingFolder => placement == Placement::ExistingDirectory,
            Self::DuplicateName => placement == Placement::NewDirectory && flatten,
        }
    }
}

/// Why a row needs a choice, in the list's second column.
pub(super) fn reason_label(
    item: &PreviewItem,
    preview: &ExtractionPreview,
    names: &BTreeMap<String, usize>,
) -> &'static str {
    if let Some(name) = changed_name(item, preview, names) {
        return match name.problem {
            NameProblem::NotAllowed => "Not allowed",
            NameProblem::TooLong => "Too long",
            NameProblem::Taken => "Name in use",
            NameProblem::SameFolder => "Same folder",
            NameProblem::GoesWith => "File renamed",
        };
    }
    if matches!(
        item.action,
        OutputAction::Blocked {
            reason: BlockReason::SourceArchive
        }
    ) {
        return "This archive";
    }
    match item.existing {
        Some(ExistingKind::File) => "File exists",
        Some(ExistingKind::Directory) => "Folder exists",
        Some(ExistingKind::Link) => "Link exists",
        Some(ExistingKind::Other) | None => "Item exists",
    }
}

/// The counts a finished report adds for an existing folder, or `None` when
/// it has none.
pub(super) fn report_counts(report: &ExtractionReport) -> Option<String> {
    let mut parts = Vec::new();
    if !report.replaced.is_empty() {
        parts.push(format!("{} replaced", report.replaced.len()));
    }
    if !report.kept_both.is_empty() {
        parts.push(format!("{} kept with a new name", report.kept_both.len()));
    }
    if !report.changed_names.is_empty() {
        parts.push(super::counted(
            report.changed_names.len() as u64,
            "new name",
            "new names",
        ));
    }
    // Those that cannot be read have a line of their own.
    let skipped = report.skipped.len() as u64 - report.unread();
    if skipped > 0 {
        parts.push(format!("{skipped} skipped"));
    }
    if report.directories_merged > 0 {
        parts.push(format!(
            "{} merged",
            super::counted(report.directories_merged, "folder", "folders")
        ));
    }
    if let Some(metadata) = &report.metadata {
        parts.push(format!(
            "{} restored",
            super::counted(
                metadata.modification_times_restored,
                "modification time",
                "modification times"
            ),
        ));
        parts.push(format!(
            "{} applied",
            super::counted(
                metadata.permissions_restored,
                "permission setting",
                "permission settings"
            ),
        ));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// What became of one AppleDouble member, for [`apple_double_line`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AppleDoubleFate {
    Applied,
    Kept,
    LeftOut(AppleDoubleSkip),
}

/// What happens to AppleDouble members (`._name`, macOS metadata), or `None`
/// when there are none: how many are applied, how many are kept as `._`
/// files, and why the rest are left out.
pub(super) fn apple_double_line(
    fates: impl IntoIterator<Item = AppleDoubleFate>,
) -> Option<String> {
    let mut applied = 0;
    let mut kept = 0;
    let mut reasons: Vec<(AppleDoubleSkip, u64)> = Vec::new();
    for fate in fates {
        match fate {
            AppleDoubleFate::Applied => applied += 1,
            AppleDoubleFate::Kept => kept += 1,
            AppleDoubleFate::LeftOut(reason) => {
                match reasons.iter_mut().find(|(seen, _)| *seen == reason) {
                    Some((_, count)) => *count += 1,
                    None => reasons.push((reason, 1)),
                }
            }
        }
    }
    if applied == 0 && kept == 0 && reasons.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    if applied > 0 {
        parts.push(format!("{applied} applied as macOS metadata"));
    }
    if kept > 0 {
        parts.push(format!("{kept} kept as ._ files"));
    }
    for (reason, count) in reasons {
        parts.push(format!("{count} left out ({})", reason.label()));
    }
    Some(format!(
        "AppleDouble members (._ files): {}",
        parts.join(" · ")
    ))
}

/// The AppleDouble line of a preview.
pub(super) fn preview_apple_double(preview: &ExtractionPreview) -> Option<String> {
    apple_double_line(preview.apple_double.iter().map(|item| match item.action {
        AppleDoubleAction::Apply => AppleDoubleFate::Applied,
        AppleDoubleAction::Keep { .. } => AppleDoubleFate::Kept,
        AppleDoubleAction::Skip { reason } => AppleDoubleFate::LeftOut(reason),
    }))
}

/// The AppleDouble line of a finished extraction.
pub(super) fn report_apple_double(report: &ExtractionReport) -> Option<String> {
    apple_double_line(
        report
            .apple_double
            .iter()
            .map(|outcome| match &outcome.result {
                AppleDoubleResult::Applied { .. } => AppleDoubleFate::Applied,
                AppleDoubleResult::Kept { .. } => AppleDoubleFate::Kept,
                AppleDoubleResult::Skipped { reason } => AppleDoubleFate::LeftOut(*reason),
            }),
    )
}

/// The pop-up button of an extraction policy. The caller opens its menu
/// with [`ArchiveWorkspace::open_extraction_policy_menu`] when the returned
/// button was clicked.
pub(super) fn option_picker(
    ui: &mut egui::Ui,
    policy: ExtractionPolicy,
    defaults: &ExtractionDefaults,
) -> Option<egui::Response> {
    let current = policy.current(defaults);
    let button = native_choice_button(ui, policy.title(), policy.label(current), 160.0);
    button.clicked().then_some(button)
}

/// `text` in the body font, cut at its start with "…" to fit `width`. A
/// path keeps its last folder names, which tell folders apart.
pub(super) fn tail_to_fit(ui: &egui::Ui, text: &str, width: f32) -> String {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let color = ui.visuals().text_color();
    let fits = |shown: &str| {
        ui.ctx().fonts_mut(|fonts| {
            fonts
                .layout_no_wrap(shown.to_owned(), font.clone(), color)
                .size()
                .x
        }) <= width
    };
    if fits(text) {
        return text.to_owned();
    }
    let starts: Vec<usize> = text.char_indices().map(|(start, _)| start).collect();
    // The first start whose tail fits; shorter tails fit too.
    let (mut low, mut high) = (1, starts.len());
    while low < high {
        let middle = (low + high) / 2;
        if fits(&format!("…{}", &text[starts[middle]..])) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    starts
        .get(low)
        .map_or_else(|| "…".to_owned(), |start| format!("…{}", &text[*start..]))
}

/// The height of a button with one line of text.
pub(super) fn control_height(ui: &egui::Ui) -> f32 {
    (ui.text_style_height(&egui::TextStyle::Button) + 2.0 * ui.spacing().button_padding.y)
        .max(ui.spacing().interact_size.y)
}

/// A row whose labels share the center line of its buttons and fields. egui
/// centers each widget in the height the row has so far, so a label before
/// a taller control would stay above the control's text.
pub(super) fn control_row<R>(
    ui: &mut egui::Ui,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let height = control_height(ui);
    ui.horizontal(|ui| {
        ui.set_min_height(height);
        contents(ui)
    })
}

/// A label that starts at the left of a cell of `width`, cut at its end.
fn cell_label(ui: &mut egui::Ui, width: f32, height: f32, text: &str) -> egui::Response {
    ui.allocate_ui_with_layout(
        egui::vec2(width, height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_width(width);
            ui.add(egui::Label::new(text).truncate())
        },
    )
    .inner
}

/// What the conflict list asks the sheet to do next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ConflictStep {
    Stay,
    ShowChoices {
        row: usize,
        anchor: egui::Pos2,
        button: egui::Id,
    },
    Extract,
    Back,
    Dismiss,
}

/// The last component of a destination path, for headings.
pub(super) fn folder_name(path: &Path) -> String {
    super::native_path::bounded(Path::new(path.file_name().unwrap_or(path.as_os_str())))
}

/// The heading for `count` rows, `names` of them because of a name.
pub(super) fn conflict_heading(count: usize, names: usize, folder: &str) -> String {
    match (count, names) {
        (0, _) => format!("Nothing in “{folder}” needs a choice now"),
        (1, 0) => format!("1 item already exists in “{folder}”"),
        (count, 0) => format!("{count} items already exist in “{folder}”"),
        (1, _) => format!("1 item needs a new name in “{folder}”"),
        (count, names) if count == names => {
            format!("{count} items need a new name in “{folder}”")
        }
        (count, _) => format!("{count} items need a choice in “{folder}”"),
    }
}

/// What the list is for, below its heading.
pub(super) fn conflict_notice(count: usize, names: usize) -> &'static str {
    match (count, names) {
        (0, _) => "The items that were in the way are gone. Nothing has been written yet.",
        (count, 0) if count > 0 => {
            "Choose what to do with each item. Nothing has been written yet."
        }
        (count, names) if count == names => {
            "The folder cannot use these names from the archive. Check the new ones. Nothing has been written yet."
        }
        _ => {
            "Some items exist, and some names from the archive cannot be used. Choose what to do with each item. Nothing has been written yet."
        }
    }
}

/// The list of items that need a choice, with a choice per row and buttons
/// that apply one choice to every row. `can_extract` is false while another
/// task of the workspace runs.
pub(super) fn conflicts_ui(
    ui: &mut egui::Ui,
    conflicts: &mut Conflicts,
    destination: &Path,
    can_extract: bool,
) -> ConflictStep {
    let folder = folder_name(destination);
    let count = conflicts.rows.len();
    let names = conflicts.name_count();
    ui.heading(conflict_heading(count, names, &folder));
    ui.add_space(6.0);
    ui.label(conflict_notice(count, names));
    ui.small(conflicts.summary());
    // Why an item cannot be replaced, or a folder gets no metadata.
    for warning in &conflicts.preview.warnings {
        ui.add_space(6.0);
        ui.label(escape_display(warning));
    }
    let mut step = ConflictStep::Stay;
    if count > 0 {
        ui.add_space(8.0);
        control_row(ui, |ui| {
            ui.label("Apply to all:");
            for choice in BULK_CHOICES {
                if conflicts.any_allows(choice) && ui.button(conflicts.bulk_label(choice)).clicked()
                {
                    conflicts.apply_to_all(choice);
                }
            }
        });
        ui.add_space(4.0);
        // `show_rows` places rows by this height, so it must be the drawn one.
        let row_height = control_height(ui);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("extraction_conflicts")
                .max_height(row_height * 8.0)
                .auto_shrink([false, true])
                .show_rows(ui, row_height, count, |ui, rows| {
                    for row in rows {
                        let item = conflicts.item(row);
                        let shown = row_path(item, &conflicts.preview, &conflicts.names);
                        let kind = reason_label(item, &conflicts.preview, &conflicts.names);
                        let choice = conflicts.choice(row);
                        control_row(ui, |ui| {
                            let width = (ui.available_width() - 250.0).max(80.0);
                            cell_label(ui, width, row_height, &super::bounded_display(&shown))
                                .on_hover_text(shown.as_str());
                            cell_label(ui, 90.0, row_height, kind);
                            let label =
                                choice.map_or("Choose…", |choice| row_choice_label(item, choice));
                            let button = native_choice_button(
                                ui,
                                &format!("Action for {shown}"),
                                label,
                                140.0,
                            );
                            if button.clicked() {
                                step = ConflictStep::ShowChoices {
                                    row,
                                    anchor: button.rect.left_bottom(),
                                    button: button.id,
                                };
                            }
                        });
                    }
                });
        });
        let chosen = conflicts.chosen();
        if chosen < count {
            ui.small(format!("{chosen} of {count} items have a choice."));
        } else if !can_extract {
            ui.small("Extract is available when the current task finishes.");
        }
    }
    ui.add_space(10.0);
    let action = if conflicts.preview.metadata.is_some() {
        "Review Metadata…"
    } else {
        "Extract"
    };
    ui.horizontal(|ui| {
        if ui.button("Back").clicked() {
            step = ConflictStep::Back;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(
                    can_extract && conflicts.complete(),
                    egui::Button::new(action),
                )
                .clicked()
            {
                step = ConflictStep::Extract;
            }
            if ui.button("Cancel").clicked() {
                step = ConflictStep::Dismiss;
            }
        });
    });
    step
}
