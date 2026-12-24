//! The Formats page of Settings (#144): what this build does with each
//! format, what does it, and which application the system opens it with.
//!
//! The formats come from the support records, checked on this machine. The
//! default application comes from the system each time Settings opens.

use std::fmt::Write as _;
use std::sync::{Arc, mpsc};

use arcforge_core::archive::escape_display;
use arcforge_core::archive::support::{
    Distribution, FormatReport, PackageRecord, ProviderAvailability, SupportOperation,
    SupportReport, support_report, support_report_known,
};
use arcforge_core::{BuildVariant, EditionFeature};
use arcforge_form::{Control, Row, Table, TableRow};

use super::settings::{column, table_button};
use crate::ArchiveWorkspace;
use crate::open_with::{Applications, BASE_ICON_PIXELS, DefaultChange, Listing};

pub(super) const MAKE_DEFAULT: u16 = 1;

/// The rows of packages count from here, those of formats from 0.
const PACKAGE_ROWS: u32 = 1 << 16;

#[derive(Clone, Copy, Eq, PartialEq)]
enum Filter {
    All,
    Creates,
    Edits,
    OpenedByArcForge,
    /// Only when a format has a provider the user installs.
    NeedsHelper,
}

impl Filter {
    fn title(self) -> &'static str {
        match self {
            Self::All => "All formats",
            Self::Creates => "Can create",
            Self::Edits => "Can edit",
            Self::OpenedByArcForge => "Opened by ArcForge",
            Self::NeedsHelper => "Needs a helper",
        }
    }
}

#[derive(Default)]
pub(in crate::forms) struct State {
    selected: Option<u32>,
    filter: usize,
    report: Option<Arc<SupportReport>>,
    /// Gives the full report, whose optional providers were checked on
    /// another thread; until then `report` has what is known without
    /// running them.
    checked: Option<mpsc::Receiver<SupportReport>>,
    /// Gives the notice of a running change, or None when it worked.
    change: Option<mpsc::Receiver<Option<String>>>,
    /// How the last change of a default application went.
    notice: Option<String>,
}

impl State {
    pub(super) fn select(&mut self, item: Option<u32>) {
        self.selected = item;
    }

    pub(super) fn filter(&mut self, filter: usize) {
        self.filter = filter;
    }
}

/// What the window says a format can do, in the order of the operations.
const OPERATIONS: [(SupportOperation, &str); 6] = [
    (SupportOperation::List, "browse"),
    (SupportOperation::RawExtract, "extract"),
    (SupportOperation::Test, "test"),
    (SupportOperation::Create, "create"),
    (SupportOperation::Rewrite, "edit"),
    (SupportOperation::Repair, "repair"),
];

/// Whether the full edition writes this format and `edition` does not.
fn left_out(edition: BuildVariant, format: &FormatReport, operation: SupportOperation) -> bool {
    matches!(
        operation,
        SupportOperation::Create | SupportOperation::Rewrite
    ) && format.record.status(operation).offered()
        && !edition.writes(format.record.id)
}

/// One row: a format, or files of another name that hold it.
#[derive(Clone, Copy)]
struct Listed<'a> {
    key: u32,
    format: &'a FormatReport,
    package: Option<&'static PackageRecord>,
}

impl<'a> Listed<'a> {
    fn all(report: &'a SupportReport) -> impl Iterator<Item = Self> {
        report.formats.iter().zip(0..).flat_map(|(format, key)| {
            let packages = report
                .packages
                .iter()
                .zip(PACKAGE_ROWS..)
                .filter(|(package, _)| package.format == format.record.id)
                .map(move |(package, key)| Self {
                    key,
                    format,
                    package: Some(package),
                });
            std::iter::once(Self {
                key,
                format,
                package: None,
            })
            .chain(packages)
        })
    }

    fn label(self) -> &'static str {
        self.package
            .map_or(self.format.record.label, |package| package.label)
    }

    fn extensions(self) -> &'static [&'static str] {
        self.package
            .map_or(self.format.record.extensions, |package| package.extensions)
    }

    /// New Archive makes archives of a format and no packages.
    fn can(self, edition: BuildVariant, operation: SupportOperation) -> bool {
        can(edition, self.format, operation)
            && !(self.package.is_some() && operation == SupportOperation::Create)
    }
}

fn can(edition: BuildVariant, format: &FormatReport, operation: SupportOperation) -> bool {
    format.record.status(operation).offered()
        && !left_out(edition, format, operation)
        && !format
            .unavailable_here
            .iter()
            .any(|missing| missing.operation == operation)
}

/// What opens the files of one extension.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Opener {
    ArcForge,
    /// Also while the system has not answered.
    Another,
    Nobody,
}

fn not_changed(reason: &str) -> String {
    format!(
        "The default application was not changed: {}",
        escape_display(reason)
    )
}

/// What the window says after a change that failed for `reason`. The system
/// can ask about each type on its own, so ArcForge may open some of `names`
/// now, or all of them, which needs no notice. Runs on a worker thread.
fn change_notice(provider: &dyn Applications, names: &[String], reason: &str) -> Option<String> {
    let mut ours = false;
    let mut others = Vec::new();
    for name in names {
        let applications = provider.list(name, None).unwrap_or_default();
        match applications.iter().find(|application| application.default) {
            Some(application) if provider.is_arcforge(application) => ours = true,
            Some(_) => others.push(name.trim_start_matches("archive")),
            None => {}
        }
    }
    match (ours, others.is_empty()) {
        (false, _) => Some(not_changed(reason)),
        (true, true) => None,
        (true, false) => Some(format!(
            "Another application still opens {}: {}",
            others.join(", "),
            escape_display(reason)
        )),
    }
}

/// "Extract, create, edit", or why the format is unavailable here. A format
/// that can be extracted can nearly always be browsed and tested too, so the
/// column names those two only when one is missing; the details have them all.
fn abilities(edition: BuildVariant, listed: Listed<'_>) -> String {
    let (reading, writing) = OPERATIONS.split_at(3);
    let reads = reading
        .iter()
        .all(|(operation, _)| listed.can(edition, *operation));
    let reading = if reads { &reading[1..2] } else { reading };
    let names: Vec<&str> = reading
        .iter()
        .chain(writing)
        .filter(|(operation, _)| listed.can(edition, *operation))
        .map(|(_, name)| *name)
        .collect();
    let mut text = names.join(", ");
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    if text.is_empty() {
        return listed.format.unavailable_here.first().map_or_else(
            || "Unavailable".into(),
            |missing| format!("Unavailable: {}", missing.reason),
        );
    }
    text
}

fn extensions(listed: Listed<'_>) -> String {
    listed
        .extensions()
        .iter()
        .map(|extension| format!(".{extension}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The provider, every operation and its limits, for the text field.
fn details(edition: BuildVariant, listed: Listed<'_>, report: &SupportReport) -> String {
    let format = listed.format;
    let record = format.record;
    if listed.package.is_some() {
        return format!(
            "{}\nArcForge opens it as the {} archive in it. It does not install packages or check their signatures.",
            listed.label(),
            record.label
        );
    }
    let mut text = record.label.to_owned();
    if let Some(provider) = report
        .providers
        .iter()
        .find(|provider| Some(provider.record.id) == record.provider)
    {
        let _ = write!(
            text,
            "\nProvider: {} {}, {}, {}",
            provider.record.id,
            provider.record.version,
            provider.record.route.label(),
            match provider.record.distribution {
                Distribution::Bundled => "part of ArcForge",
                Distribution::Optional => "installed separately",
            }
        );
        match &provider.availability {
            ProviderAvailability::Available => {}
            ProviderAvailability::Missing(reason) => {
                let _ = write!(text, "\nUnavailable here: {reason}");
            }
            ProviderAvailability::NotBuilt => {
                text.push_str("\nUnavailable here: this build does not include it");
            }
        }
    }
    for codec in &format.unavailable_codecs {
        let _ = write!(
            text,
            "\nUnavailable method: {} ({})",
            codec.codec, codec.reason
        );
    }
    text.push('\n');
    let mut whole = true;
    for (operation, name) in OPERATIONS {
        let _ = write!(text, "\n{}{}: ", name[..1].to_uppercase(), &name[1..]);
        if left_out(edition, format, operation) {
            whole = false;
            text.push_str("not in this edition");
            continue;
        }
        text.push_str(record.status(operation).name());
        if let Some(missing) = format
            .unavailable_here
            .iter()
            .find(|missing| missing.operation == operation)
        {
            let _ = write!(text, ", unavailable here: {}", missing.reason);
        }
        if let Some(note) = record
            .operation(operation)
            .map(|record| record.note)
            .filter(|note| !note.is_empty())
        {
            let _ = write!(text, ". {note}");
        }
        // The notes are about the format, so they speak of renaming too.
        if operation == SupportOperation::Rewrite
            && record.status(operation).offered()
            && !edition.has(EditionFeature::Renaming)
        {
            text.push_str(" Renaming is not in this edition.");
        }
    }
    // It sums up every operation, also the ones this edition leaves out.
    if whole && !record.boundary.is_empty() {
        let _ = write!(text, "\n\n{}", record.boundary);
    }
    text
}

impl ArchiveWorkspace {
    #[cfg(test)]
    pub(crate) fn checking_format_providers(&self) -> bool {
        self.forms
            .settings
            .as_ref()
            .is_some_and(|settings| settings.formats.checked.is_some())
    }

    /// The default application for files with this extension, and whether it
    /// is ArcForge.
    fn default_application(
        &mut self,
        extension: Option<&&str>,
        context: &egui::Context,
    ) -> (String, Opener) {
        let (Some(extension), Some(open_with)) = (extension, &mut self.open_with) else {
            return (String::new(), Opener::Nobody);
        };
        let listing =
            open_with.listing_at(&format!("archive.{extension}"), BASE_ICON_PIXELS, context);
        match listing {
            Listing::Looking => ("…".into(), Opener::Another),
            Listing::Unavailable(_) => ("Unknown".into(), Opener::Another),
            Listing::Found(applications) => applications
                .iter()
                .find(|application| application.default)
                .map_or_else(
                    || ("None".into(), Opener::Nobody),
                    |application| {
                        (
                            escape_display(&application.name),
                            if open_with.provider.is_arcforge(application) {
                                Opener::ArcForge
                            } else {
                                Opener::Another
                            },
                        )
                    },
                ),
        }
    }

    pub(super) fn formats_row(
        &mut self,
        key: u16,
        state: &mut State,
        context: &egui::Context,
    ) -> Row {
        self.poll_default_change(state);
        let edition = self.edition();
        if let Some(checked) = &state.checked
            && let Ok(full) = checked.try_recv()
        {
            state.report = Some(Arc::new(full));
            state.checked = None;
        }
        let report = if let Some(report) = &state.report {
            report.clone()
        } else {
            // Checking a helper program runs it, which takes up to seconds;
            // the pane shows what is known and takes the full report when
            // the check ends.
            let known = Arc::new(support_report_known());
            state.report = Some(known.clone());
            let (sender, receiver) = mpsc::channel();
            let repaint = context.clone();
            let started = std::thread::Builder::new()
                .name("formats-report".into())
                .spawn(move || {
                    if sender.send(support_report()).is_ok() {
                        repaint.request_repaint();
                    }
                });
            if started.is_ok() {
                state.checked = Some(receiver);
            }
            known
        };
        let change = self
            .open_with
            .as_ref()
            .map_or(DefaultChange::Unavailable, |open_with| {
                open_with.provider.default_change()
            });
        let needs_helper = |format: &FormatReport| {
            report.providers.iter().any(|provider| {
                Some(provider.record.id) == format.record.provider
                    && provider.record.distribution == Distribution::Optional
            })
        };
        let mut filters = vec![
            Filter::All,
            Filter::Creates,
            Filter::Edits,
            Filter::OpenedByArcForge,
        ];
        if report.formats.iter().any(needs_helper) {
            filters.push(Filter::NeedsHelper);
        }
        let filter = state.filter.min(filters.len() - 1);
        let mut rows = Vec::new();
        for listed in Listed::all(&report) {
            let Listed { key, format, .. } = listed;
            // A planned format has nothing to show here.
            if !OPERATIONS
                .iter()
                .any(|(operation, _)| format.record.status(*operation).offered())
            {
                continue;
            }
            let (application, opener) =
                self.default_application(listed.extensions().first(), context);
            let passes = match filters[filter] {
                Filter::All => true,
                Filter::Creates => listed.can(edition, SupportOperation::Create),
                Filter::Edits => listed.can(edition, SupportOperation::Rewrite),
                Filter::OpenedByArcForge => opener == Opener::ArcForge,
                Filter::NeedsHelper => needs_helper(format),
            };
            if !passes {
                continue;
            }
            let selected = state.selected == Some(key);
            rows.push(TableRow {
                key,
                cells: vec![
                    listed.label().into(),
                    extensions(listed),
                    abilities(edition, listed),
                    application,
                ],
                checked: false,
                detail: if selected {
                    details(edition, listed, &report)
                } else {
                    String::new()
                },
                keywords: format.record.aliases.join(" "),
                enabled: true,
            });
        }
        let selected = state
            .selected
            .and_then(|selected| rows.iter().position(|row| row.key == selected));
        let extensions = state
            .selected
            .and_then(|selected| Listed::all(&report).find(|listed| listed.key == selected))
            .map_or(&[][..], Listed::extensions);
        let can_change = state.change.is_none() && !extensions.is_empty();
        let buttons = match change {
            DefaultChange::Unavailable => Vec::new(),
            DefaultChange::Direct => {
                // Nothing to do when every extension opens with ArcForge.
                // The system may not know one of them, such as .tb2 on
                // macOS, and then nothing opens it whatever ArcForge asks.
                let openers: Vec<Opener> = extensions
                    .iter()
                    .map(|extension| self.default_application(Some(extension), context).1)
                    .collect();
                let others = can_change
                    && (openers.contains(&Opener::Another) || !openers.contains(&Opener::ArcForge));
                vec![table_button(
                    MAKE_DEFAULT,
                    "Always Open with ArcForge",
                    others,
                )]
            }
            DefaultChange::SystemSettings(title) => {
                vec![table_button(MAKE_DEFAULT, title, can_change)]
            }
        };
        Row {
            key,
            label: "Formats".into(),
            detail: state.notice.clone().unwrap_or_else(|| {
                match change {
                    DefaultChange::Direct if cfg!(target_os = "macos") => {
                        "What ArcForge can do with each format. macOS may ask you to confirm a new default application."
                    }
                    DefaultChange::SystemSettings(_) => {
                        "What ArcForge can do with each format. The system’s settings choose the default application."
                    }
                    _ => "What ArcForge can do with each format.",
                }
                .into()
            }),
            icon_choices: None,
            keywords: &["type", "extension", "default application", "association", "helper"],
            enabled: true,
            control: Control::Table(Table {
                columns: vec![
                    column("Format", 30),
                    column("Extensions", 20),
                    column("ArcForge Can", 30),
                    column("Opens With", 20),
                ],
                rows,
                selected,
                filters: filters.iter().map(|filter| filter.title().into()).collect(),
                filter,
                checkable: false,
                buttons,
                empty: "No format matches.".into(),
                shows_detail: true,
                short: false,
            }),
        }
    }

    fn poll_default_change(&mut self, state: &mut State) {
        let Some(notice) = state
            .change
            .as_ref()
            .and_then(|change| match change.try_recv() {
                Ok(notice) => Some(notice),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Some(not_changed("the request stopped")))
                }
            })
        else {
            return;
        };
        state.change = None;
        // The list shows what the system says now, whatever the answer was.
        if let Some(open_with) = &mut self.open_with {
            open_with.forget_lists();
        }
        state.notice = notice;
    }

    /// The system has not answered yet whether ArcForge is the default now.
    #[cfg(test)]
    pub(crate) fn default_change_runs(&self) -> bool {
        self.forms
            .settings
            .as_ref()
            .is_some_and(|state| state.formats.change.is_some())
    }

    pub(super) fn make_default_for(&mut self, item: Option<u32>, context: &egui::Context) {
        let (Some(open_with), Some(state)) = (&self.open_with, &mut self.forms.settings) else {
            return;
        };
        let formats = &mut state.formats;
        let Some(names) = item
            .and_then(|item| {
                Listed::all(formats.report.as_ref()?).find(|listed| listed.key == item)
            })
            .map(|listed| {
                let names = listed.extensions().iter();
                names
                    .map(|extension| format!("archive.{extension}"))
                    .collect::<Vec<_>>()
            })
            .filter(|names| !names.is_empty())
        else {
            return;
        };
        if formats.change.is_some() {
            return;
        }
        let provider = open_with.provider.clone();
        let repaint = context.clone();
        let (reply, change) = mpsc::channel();
        formats.notice = None;
        match std::thread::Builder::new()
            .name("arcforge-default-app".into())
            .spawn(move || {
                let result = provider.make_default(&names);
                let notice = result
                    .err()
                    .and_then(|reason| change_notice(provider.as_ref(), &names, &reason));
                let _ = reply.send(notice);
                repaint.request_repaint();
            }) {
            Ok(_) => formats.change = Some(change),
            Err(error) => formats.notice = Some(not_changed(&error.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FormHost, FormWindow, SettingsPage};
    use arcforge_core::archive::backends::{BackendState, BackendStatus};
    use arcforge_core::archive::support::support_report_with;
    use arcforge_form::FormEvent;

    #[test]
    fn a_failed_gzip_backend_is_visible_with_its_reason_on_the_formats_page() {
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        workspace.set_form_host(FormHost::Modeless);
        workspace.open_settings(Some(SettingsPage::Formats));
        let reason = "The deflate self-check did not reproduce the expected bytes.";
        let report = support_report_with(&[BackendStatus {
            id: "flate2",
            codecs: &["deflate"],
            state: BackendState::Failed(reason.into()),
        }]);
        workspace.forms.settings.as_mut().unwrap().formats.report = Some(Arc::new(report));

        fn formats(workspace: &mut ArchiveWorkspace, context: &egui::Context) -> Row {
            workspace
                .form(FormWindow::Settings, context)
                .unwrap()
                .pages
                .into_iter()
                .flat_map(|page| page.rows)
                .find(|row| row.label == "Formats")
                .expect("Formats page")
        }

        let page = formats(&mut workspace, &context);
        let Control::Table(table) = page.control else {
            panic!("Formats page must have a table");
        };
        let gzip = table.rows.iter().find(|row| row.cells[1] == ".gz").unwrap();
        assert!(
            gzip.cells[2].starts_with("Unavailable: "),
            "{}",
            gzip.cells[2]
        );
        assert!(gzip.cells[2].contains(reason), "{}", gzip.cells[2]);

        workspace.apply_form_event(
            FormWindow::Settings,
            FormEvent::Select {
                row: page.key,
                item: Some(gzip.key),
            },
            &context,
        );
        let Control::Table(table) = formats(&mut workspace, &context).control else {
            panic!("Formats page must have a table");
        };
        let detail = &table.selection().expect("selected gzip row").detail;
        assert!(detail.contains("Unavailable method: deflate"), "{detail}");
        assert!(detail.contains(reason), "{detail}");
    }
}
