//! Native choice and review of a single extraction's metadata policy, and
//! the question about its macOS metadata when the settings are Ask (#1108).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::{
    AppleDoubleChoice, ExtractionMetadataItem, ExtractionPermissionsAction, ExtractionPreview,
    ExtractionSelection, ExtractionTimeAction, MetadataPolicy, ModifiedTime, OutputAction,
    escape_display, local_zone,
};
use arcforge_core::settings::AppleDoublePolicy;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};
use super::{
    Appearance, ArchiveWorkspace, ExtractionState, PickerRepaint, counted, native_path, nested,
    preferences,
};

#[cfg(target_os = "macos")]
mod outputs;

/// Who made the choice for the macOS metadata of an extraction, which is in
/// its options.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum MacMetadataAnswer {
    /// The settings or the preset.
    #[default]
    Given,
    /// Nobody yet: the user is asked once the extraction found some.
    Wanted,
    /// The user, when asked.
    Asked,
    /// Nobody could be asked, so it is the default of the system.
    Unavailable,
}

pub(super) struct Review {
    stage: Stage,
    policy: Option<MetadataPolicy>,
    /// For a TAR with AppleDouble members: the macOS metadata choice that
    /// applies and the command that changes it.
    mac_metadata: Option<String>,
    alert: Option<(NativeAlertFuture, Waker)>,
}

enum Stage {
    Choose,
    #[cfg(target_os = "macos")]
    Outputs(Box<outputs::List>),
    Preview(Preview),
    MacMetadata(MacMetadataQuestion),
}

/// What to do with the `._` files that a running extraction found among the
/// selected entries.
struct MacMetadataQuestion {
    /// What has the files, at the start of the title.
    subject: String,
    count: u64,
    /// The job checks the destination, and goes on with that.
    checking: bool,
}

/// The choices of the question, with the default of the system first.
fn mac_metadata_choices() -> impl Iterator<Item = AppleDoubleChoice> {
    let default = AppleDoubleChoice::default();
    let others = AppleDoubleChoice::AVAILABLE.iter().copied();
    std::iter::once(default).chain(others.filter(move |choice| *choice != default))
}

impl MacMetadataQuestion {
    fn title(&self) -> String {
        let Self { subject, count, .. } = self;
        format!(
            "{subject} {} with macOS metadata.",
            counted(*count, "file", "files")
        )
    }

    fn detail(&self) -> &'static str {
        if self.count == 1 {
            "This ._ file holds the Finder tags, the icon or other attributes of the file or folder it belongs to."
        } else {
            "These ._ files hold Finder tags, icons and other attributes of the files and folders they belong to."
        }
    }
}

struct Preview {
    entries: Vec<ExtractionMetadataItem>,
    time_count: u64,
    permission_count: u64,
    /// What the extraction cannot do as asked, from the core's review.
    warnings: Vec<String>,
    /// What happens to the AppleDouble members, when there are any.
    apple_double: Option<String>,
    page: usize,
}

impl Review {
    pub(super) fn choose(policy: Option<MetadataPolicy>, mac_metadata: Option<String>) -> Self {
        Self {
            stage: Stage::Choose,
            policy,
            mac_metadata,
            alert: None,
        }
    }

    fn preview(plan: ExtractionPreview, mac_metadata: Option<String>) -> Self {
        Self {
            policy: plan.metadata_policy,
            stage: Stage::Preview(Preview::new(plan)),
            mac_metadata,
            alert: None,
        }
    }

    pub(super) fn native_alert(
        &self,
        target: &Path,
        appearance: Appearance,
        scroll: bool,
    ) -> NativeAlert {
        let destination = target;
        let target = native_path::bounded(destination);
        let (question, detail, details, actions) = match &self.stage {
            #[cfg(target_os = "macos")]
            Stage::Outputs(list) => list.content(&native_path::display(destination)),
            Stage::Choose => {
                let mut detail = format!("Destination\n{target}");
                if let Some(policy) = self.policy {
                    let _ = write!(detail, "\n\n{}", policy.summary);
                }
                if let Some(line) = &self.mac_metadata {
                    let _ = write!(detail, "\n\n{line}");
                }
                (
                    "Extract archive entries".into(),
                    detail,
                    None,
                    vec![
                        AlertAction {
                            label: "Extract".into(),
                            access_key: 'E',
                        },
                        AlertAction {
                            label: "Review Metadata…".into(),
                            access_key: 'M',
                        },
                    ],
                )
            }
            Stage::Preview(preview) => {
                preview.content(&target, scroll, self.policy, self.mac_metadata.as_deref())
            }
            Stage::MacMetadata(question) => (
                question.title(),
                question.detail().into(),
                None,
                mac_metadata_choices()
                    .map(preferences::mac_metadata_action)
                    .collect(),
            ),
        };
        NativeAlert {
            question,
            detail,
            details,
            actions,
            close_requested: None,
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: AlertKind::Question,
            dismiss: Dismiss::Cancel,
            appearance,
        }
    }
}

impl Preview {
    fn new(plan: ExtractionPreview) -> Self {
        let apple_double = super::extract_into::preview_apple_double(&plan);
        let renamed: BTreeMap<_, _> = plan
            .items
            .iter()
            .filter_map(|item| match &item.action {
                OutputAction::KeepBoth { written } => Some((item.path.as_str(), written.as_str())),
                _ => None,
            })
            .collect();
        let mut entries = plan.metadata.unwrap_or_default();
        let mut time_count = 0;
        let mut permission_count = 0;
        for entry in &mut entries {
            // A newly named folder takes its descendants with it. The
            // nearest renamed path applies to the row, including the row itself.
            if !renamed.is_empty() {
                let mut paths = std::iter::successors(Some(entry.path.as_str()), |path| {
                    path.rsplit_once('/').map(|(parent, _)| parent)
                });
                if let Some(path) = paths.find_map(|prefix| {
                    let written = renamed.get(prefix)?;
                    Some(format!("{written}{}", &entry.path[prefix.len()..]))
                }) {
                    entry.path = path;
                }
            }
            time_count += u64::from(matches!(
                entry.metadata.modification_time,
                ExtractionTimeAction::Restore { .. } | ExtractionTimeAction::RestoreLocal { .. }
            ));
            permission_count += u64::from(matches!(
                entry.metadata.permissions,
                ExtractionPermissionsAction::Restore { .. }
            ));
        }
        Self {
            entries,
            time_count,
            permission_count,
            warnings: plan.warnings,
            apple_double,
            page: 0,
        }
    }

    fn page_size(scroll: bool) -> usize {
        if scroll { 128 } else { 4 }
    }

    fn pages(&self, scroll: bool) -> usize {
        self.entries.len().div_ceil(Self::page_size(scroll)).max(1)
    }

    fn content(
        &self,
        target: &str,
        scroll: bool,
        policy: Option<MetadataPolicy>,
        mac_metadata: Option<&str>,
    ) -> (String, String, Option<String>, Vec<AlertAction>) {
        let mut detail = format!(
            "Destination\n{target}\n\nRestore {} and apply {}. ArcForge checks the destination again before writing.",
            counted(self.time_count, "modification time", "modification times"),
            counted(
                self.permission_count,
                "permission setting",
                "permission settings"
            ),
        );
        if let Some(policy) = policy {
            let _ = write!(detail, "\n\n{}", policy.summary);
        }
        // On every page: a folder these name gets no metadata, so it is not
        // listed below.
        for warning in &self.warnings {
            let _ = write!(detail, "\n\n{}", escape_display(warning));
        }
        if let Some(line) = &self.apple_double {
            let _ = write!(detail, "\n\n{line}");
            if let Some(choice) = mac_metadata {
                let _ = write!(detail, "\n{choice}");
            }
        }
        let mut actions = vec![AlertAction {
            label: "Extract with Metadata".into(),
            access_key: 'E',
        }];
        let pages = self.pages(scroll);
        if pages > 1 {
            let _ = write!(detail, "\n\nPage {} of {pages}", self.page + 1);
            actions.push(if self.page + 1 == pages {
                AlertAction {
                    label: "First Page".into(),
                    access_key: 'F',
                }
            } else {
                AlertAction {
                    label: "Next Page".into(),
                    access_key: 'N',
                }
            });
        }
        let size = Self::page_size(scroll);
        let entries = self.entries.iter().skip(self.page * size).take(size);
        let mut abbreviated = false;
        let mut rows = String::new();
        let mut brief = String::new();
        for entry in entries {
            let path = escape_display(&entry.path);
            let time = time_description(entry.metadata.modification_time);
            let permissions = permissions_description(entry.metadata.permissions);
            let _ = write!(rows, "{path}\n{time} · {permissions}\n\n");
            if !scroll {
                let shown = short_path(&path);
                abbreviated |= shown != path;
                let _ = write!(brief, "{shown}\n{time} · {permissions}\n\n");
            }
        }
        if !brief.is_empty() {
            let _ = write!(detail, "\n\n{}", brief.trim_end());
        }
        let details =
            ((scroll || abbreviated) && !rows.is_empty()).then(|| rows.trim_end().to_owned());
        (
            "Review Extraction Metadata".into(),
            detail,
            details,
            actions,
        )
    }
}

fn short_path(path: &str) -> std::borrow::Cow<'_, str> {
    let Some((keep_head, _)) = path.char_indices().nth(55) else {
        return path.into();
    };
    let Some((keep_tail, _)) = path.char_indices().rev().nth(104) else {
        return path.into();
    };
    if keep_tail <= keep_head {
        return path.into();
    }
    format!("{}…{}", &path[..keep_head], &path[keep_tail..]).into()
}

fn time_description(time: ExtractionTimeAction) -> String {
    match time {
        ExtractionTimeAction::Restore { utc_seconds }
        | ExtractionTimeAction::RestoreLocal { utc_seconds } => {
            let time = ModifiedTime {
                utc_seconds: Some(utc_seconds),
                dos_seconds: None,
            };
            let clock = time
                .in_zone(&local_zone())
                .unwrap_or_else(|| format!("{utc_seconds} seconds from the Unix epoch"));
            format!("Set modification time to {clock}")
        }
        ExtractionTimeAction::Unsupported { .. } => {
            "Archive time unsupported on this platform".into()
        }
        ExtractionTimeAction::Unknown => "Archive time unknown".into(),
    }
}

fn permissions_description(permissions: ExtractionPermissionsAction) -> String {
    match permissions {
        ExtractionPermissionsAction::Restore {
            source_mode,
            safe_mode,
        } if source_mode != safe_mode => {
            format!("Use permissions {safe_mode:04o} from archive mode {source_mode:04o}")
        }
        ExtractionPermissionsAction::Restore { safe_mode, .. } => {
            format!("Set permissions to {safe_mode:04o}")
        }
        ExtractionPermissionsAction::Unsupported { source_mode } => {
            format!("Archive permissions {source_mode:04o} unsupported on this platform")
        }
        ExtractionPermissionsAction::Unknown => "Archive permissions unknown".into(),
    }
}

#[cfg(target_os = "macos")]
impl super::ExtractionDialog {
    // Activity can reopen a sheet over a different document. Use the same
    // archive chain and protected-name rules as the original job.
    pub(super) fn background_source_line(&self) -> Option<String> {
        let request = self.request.as_ref().filter(|_| self.background_review)?;
        let source = nested::chain_label(&request.document.snapshot);
        Some(format!("Extract from “{source}”\n"))
    }
}

impl ArchiveWorkspace {
    pub(super) fn cancel_extraction_review(&mut self) {
        if self.extraction.background_review {
            self.cancel_background_review();
            return;
        }
        self.release_held_extraction();
        self.extraction.checking = false;
        self.extraction.recheck = false;
        self.extraction.metadata_review = None;
        self.extraction.request = None;
        self.extraction.state = ExtractionState::Editing;
        self.extraction.open = true;
        self.status = "Extraction canceled.".into();
        self.error = None;
    }

    pub(super) fn apply_extraction_preview(&mut self, preview: ExtractionPreview) {
        self.extraction.checking = false;
        self.extraction.open = true;
        self.error = None;
        #[cfg(target_os = "macos")]
        if let Some(request) = &self.extraction.request
            && request.options.list_outputs
        {
            self.extraction.metadata_review = Some(Review {
                stage: Stage::Outputs(Box::new(outputs::List::new(
                    preview,
                    request.choose_metadata,
                    Arc::clone(&request.document.snapshot),
                    self.extraction.background_source_line(),
                ))),
                policy: None,
                mac_metadata: None,
                alert: None,
            });
            self.extraction.state = ExtractionState::Editing;
            self.status = "Review the proposed paths before extracting.".into();
            return;
        }
        self.review_extraction_choices(preview);
    }

    fn review_extraction_choices(&mut self, preview: ExtractionPreview) {
        if preview.blocked == 0 && preview.metadata.is_some() {
            self.status = "Review the metadata ArcForge will apply.".into();
            self.extraction.state = ExtractionState::Editing;
            let mac_metadata =
                (!preview.apple_double.is_empty()).then(|| match &self.extraction.request {
                    Some(request) if request.mac_metadata == MacMetadataAnswer::Asked => format!(
                        "macOS metadata in ._ files: {}, as you chose for this extraction.",
                        preferences::mac_metadata_name(request.options.apple_double)
                    ),
                    Some(request) => preferences::mac_metadata_line(AppleDoublePolicy::Always(
                        request.options.apple_double,
                    )),
                    None => preferences::mac_metadata_line(self.extraction_apple_double()),
                });
            self.extraction.metadata_review = Some(Review::preview(preview, mac_metadata));
        } else {
            // A held worker can return multiple conflict lists on the same
            // request. Give each list a separate native response identity.
            self.extraction_conflict_serial = self.extraction_conflict_serial.wrapping_add(1);
            let conflicts = super::extract_into::Conflicts::new(preview);
            self.status = match conflicts.rows.len() {
                0 => "Nothing in the folder needs a choice now.".into(),
                1 => "1 item already exists. Choose what to do with it.".into(),
                count => format!("{count} items already exist. Choose what to do with each."),
            };
            self.extraction.state = ExtractionState::Conflicts(Box::new(conflicts));
        }
    }

    /// The job of the presented extraction found `count` `._` files with
    /// macOS metadata and waits for what to do with them.
    pub(super) fn ask_mac_metadata(&mut self, count: u64) {
        let Some(request) = &self.extraction.request else {
            return;
        };
        let subject = if self.extraction.background_review {
            // The window may show another archive by now.
            format!("“{}” has", nested::chain_label(&request.document.snapshot))
        } else if request.selection == ExtractionSelection::All && request.filter.is_none() {
            "This archive has".into()
        } else {
            "The selection has".into()
        };
        let checking = std::mem::take(&mut self.extraction.checking);
        self.extraction.open = true;
        self.extraction.state = ExtractionState::Editing;
        self.extraction.metadata_review = Some(Review {
            stage: Stage::MacMetadata(MacMetadataQuestion {
                subject,
                count,
                checking,
            }),
            policy: None,
            mac_metadata: None,
            alert: None,
        });
        self.status = "Choose what to do with the macOS metadata.".into();
        self.error = None;
    }

    /// Go on with the extraction that asked, with `choice` for its macOS
    /// metadata.
    fn extract_with_mac_metadata(
        &mut self,
        choice: AppleDoubleChoice,
        answer: MacMetadataAnswer,
        checking: bool,
        context: &egui::Context,
    ) {
        if let Some(request) = &mut self.extraction.request {
            request.options.apple_double = choice;
            request.mac_metadata = answer;
        }
        self.run_extraction(checking, context);
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn capture_extraction_metadata_alert(&self) -> Option<NativeAlert> {
        let review = self.extraction.metadata_review.as_ref()?;
        review.alert.as_ref()?;
        let request = self.extraction.request.as_ref()?;
        Some(review.native_alert(
            &request.destination,
            self.appearance,
            self.native_input_review.is_some(),
        ))
    }

    pub(super) fn service_extraction_metadata<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(review) = &mut self.extraction.metadata_review else {
            return;
        };
        if review.alert.is_none() {
            let scroll = self.native_input_review.is_some();
            let Some(request) = &self.extraction.request else {
                self.extraction.metadata_review = None;
                return;
            };
            let alert = review.native_alert(&request.destination, self.appearance, scroll);
            let presenter = if scroll {
                &mut self.native_input_review
            } else {
                &mut self.native_alerts
            };
            let Some(future) = present_alert(presenter, alert, parent) else {
                self.answer_extraction_metadata(
                    NativeAlertAnswer::Unavailable(
                        "No native presenter accepted the review.".into(),
                    ),
                    context,
                );
                return;
            };
            review.alert = Some((
                future,
                Waker::from(Arc::new(PickerRepaint(context.clone()))),
            ));
        }
        let (future, waker) = review.alert.as_mut().expect("review is presented");
        if let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
            self.answer_extraction_metadata(answer, context);
        }
    }

    pub(super) fn answer_extraction_metadata(
        &mut self,
        answer: NativeAlertAnswer,
        context: &egui::Context,
    ) {
        let Some(mut review) = self.extraction.metadata_review.take() else {
            return;
        };
        #[cfg(target_os = "macos")]
        if let Stage::Outputs(mut list) = review.stage {
            match answer {
                NativeAlertAnswer::Action(0) if list.plan.blocked > 0 => {
                    // Enter the exact conflict list shown. A choice requests
                    // another full check before the Extract button appears.
                    self.review_extraction_choices(list.plan);
                }
                NativeAlertAnswer::Action(0) => {
                    let Some(request) = &mut self.extraction.request else {
                        return;
                    };
                    // A blanket replacement policy can resolve a file without
                    // visiting the conflict sheet. Bind replacements shown in
                    // the final list to those same files as well. Drop a
                    // previous decision if this plan now shows Create.
                    request.options.reviewed_outputs = true;
                    let targets = Arc::make_mut(&mut request.options.reviewed_targets);
                    targets.clear();
                    for item in &list.plan.items {
                        if let Some(target) = item.observed
                            && (item.action == OutputAction::Replace
                                || request.options.choices.contains_key(&item.path))
                        {
                            targets.insert(item.path.clone(), (item.entry_id, target));
                        }
                    }
                    if list.plan.metadata.is_some() {
                        self.review_extraction_choices(list.plan);
                    } else if list.choose_metadata {
                        request.choose_metadata = false;
                        self.extraction.metadata_review = Some(Review::choose(
                            list.plan.metadata_policy,
                            super::extract_into::preview_apple_double(&list.plan),
                        ));
                    } else {
                        self.run_extraction(false, context);
                    }
                }
                NativeAlertAnswer::Action(1) if self.extraction.background_review => {
                    self.return_background_paths_to_activity(list.plan);
                }
                NativeAlertAnswer::Action(2) => {
                    list.advance();
                    review.alert = None;
                    review.stage = Stage::Outputs(list);
                    self.extraction.metadata_review = Some(review);
                }
                NativeAlertAnswer::Unavailable(reason) => {
                    if self.extraction.background_review {
                        self.return_background_paths_to_activity(list.plan);
                    } else {
                        self.cancel_extraction_review();
                    }
                    self.error = Some(format!(
                        "Could not show extraction paths. {}",
                        escape_display(&reason)
                    ));
                }
                _ => self.cancel_extraction_review(),
            }
            context.request_repaint();
            return;
        }
        match (&mut review.stage, answer) {
            (Stage::MacMetadata(question), NativeAlertAnswer::Action(index)) => {
                let checking = question.checking;
                match mac_metadata_choices().nth(index) {
                    Some(choice) => self.extract_with_mac_metadata(
                        choice,
                        MacMetadataAnswer::Asked,
                        checking,
                        context,
                    ),
                    None => self.cancel_extraction_review(),
                }
            }
            // The extraction can go on without the question.
            (Stage::MacMetadata(question), NativeAlertAnswer::Unavailable(reason)) => {
                eprintln!("arcforge: could not ask about macOS metadata: {reason}");
                self.extract_with_mac_metadata(
                    AppleDoubleChoice::default(),
                    MacMetadataAnswer::Unavailable,
                    question.checking,
                    context,
                );
            }
            (Stage::Choose, NativeAlertAnswer::Action(1)) => {
                if let Some(request) = &mut self.extraction.request {
                    request.options.preserve_metadata = true;
                    self.run_extraction(true, context);
                }
            }
            (_, NativeAlertAnswer::Action(0)) => {
                self.run_extraction(false, context);
            }
            (Stage::Preview(preview), NativeAlertAnswer::Action(1)) => {
                let pages = preview.pages(self.native_input_review.is_some());
                if pages > 1 {
                    preview.page = (preview.page + 1) % pages;
                    review.alert = None;
                    self.extraction.metadata_review = Some(review);
                }
            }
            (_, NativeAlertAnswer::Unavailable(reason)) => {
                self.cancel_extraction_review();
                self.extraction.metadata_review_unavailable = true;
                self.error = Some(format!(
                    "Could not show the extraction review. {}",
                    escape_display(&reason)
                ));
            }
            _ => {
                self.cancel_extraction_review();
            }
        }
        context.request_repaint();
    }
}
