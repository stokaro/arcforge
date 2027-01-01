//! Converting the open archive to a verified new archive from a native review.

use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::Arc,
    task::{Context as TaskContext, Poll, Waker},
};

use arcforge_core::archive::{
    ArchiveCapability, ArchiveError, ConversionConsent, ConversionFeature, ConversionFormat,
    ConversionOptions, ConversionProgress, ConversionReport, ConversionReview, CreatePhase,
    ExtractionLimits, LeftOut, MetadataAction, PasswordStatus, ReviewedConversionTarget,
    StreamLimits, escape_display,
};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::{
    Appearance, ArchiveWorkspace, NativePickerPurpose, PickerRepaint, archive_label, format_bytes,
    jobs::{PreparedDocument, Task},
    native_path,
    password_prompt::{Purpose, Resume, Retry},
};
use super::{
    file_picker::{SaveFormat, SaveFormats},
    lifecycle::{
        AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
        present_alert,
    },
};

const FORMATS: [(ConversionFormat, &str, &str); 3] = [
    (ConversionFormat::Zip, "ZIP Archive", "zip"),
    (ConversionFormat::SevenZip, "7z Archive", "7z"),
    (ConversionFormat::Tar, "TAR Archive (PAX)", "tar"),
];
const ENTRIES_PER_PAGE: usize = 6;
#[cfg(target_os = "macos")]
const OMISSIONS_PER_PAGE: usize = 64;

#[cfg(target_os = "macos")]
type ApprovalPresenter =
    Box<dyn FnMut(NativeAlert, super::AlertParent, &[&str]) -> NativeAlertFuture>;

#[derive(Default)]
pub(super) struct Conversion {
    pub running: Option<Running>,
    review: Option<Review>,
    #[cfg(target_os = "macos")]
    approvals: Option<ApprovalPresenter>,
}

impl Conversion {
    pub(super) fn reviewing(&self) -> bool {
        self.review.is_some()
    }

    pub(super) fn cancel_requested(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|job| job.cancel_requested)
    }
}

pub(super) struct Running {
    /// An approved request to resume when decoding asks for the password.
    writing: Option<Request>,
    pub cancel_requested: bool,
}

impl Running {
    pub(super) fn resume(&self) -> Option<Resume> {
        if self.cancel_requested {
            return None;
        }
        let request = self.writing.clone()?;
        Some(Resume::ConvertArchive(Box::new(request)))
    }
}

#[derive(Clone)]
pub(super) struct Request {
    pub document: Arc<PreparedDocument>,
    pub destination: PathBuf,
    pub options: ConversionOptions,
    target: Option<Arc<ReviewedConversionTarget>>,
    #[cfg(target_os = "macos")]
    omissions: Arc<Vec<LeftOut>>,
}

pub(super) enum Completed {
    Reviewed {
        request: Box<Request>,
        review: Box<ConversionReview>,
        #[cfg(target_os = "macos")]
        approvals: Vec<&'static str>,
    },
    Written(Box<ConversionReport>),
}

struct Review {
    request: Request,
    review: ConversionReview,
    #[cfg(target_os = "macos")]
    approvals: Vec<&'static str>,
    /// None shows the effects and the confirmation. An entry page has no
    /// action that starts writing.
    page: Option<ReviewPage>,
    alert: Option<(NativeAlertFuture, Waker)>,
}

#[derive(Clone, Copy)]
enum ReviewPage {
    Entries(usize),
    #[cfg(target_os = "macos")]
    Omissions(usize),
}

impl ArchiveWorkspace {
    /// The Mac sheet can confirm action zero only after each listed loss
    /// has been checked. An ordinary confirmation cannot stand in for it.
    #[cfg(target_os = "macos")]
    pub fn set_native_conversion_review(&mut self, presenter: ApprovalPresenter) {
        self.conversion.approvals = Some(presenter);
    }

    pub(super) fn can_convert_archive(&self) -> bool {
        self.has(arcforge_core::EditionFeature::Conversion)
            && self.workspace_idle()
            && !self.blocks_selection
            && !self.source_changed
            && !self.has_unsaved_changes()
            && self.document.as_ref().is_some_and(|document| {
                document
                    .snapshot
                    .capabilities()
                    .format
                    .supports(ArchiveCapability::Extract)
            })
    }

    pub(super) fn choose_conversion_destination(&mut self, context: &egui::Context) {
        if self.can_convert_archive() {
            self.native_picker_request = Some(NativePickerPurpose::ConvertArchive);
            context.request_repaint();
        }
    }

    pub(super) fn conversion_picker_request(&self) -> Option<(String, SaveFormats)> {
        let snapshot = &self.document.as_ref()?.snapshot;
        let format = &snapshot.capabilities().format.id;
        let selected = usize::from(matches!(format.as_str(), "zip" | "zip64"));
        let filename = snapshot
            .location
            .as_ref()
            .filter(|location| location.is_nested())
            .and_then(|location| location.current())
            .and_then(|layer| layer.entry.as_ref())
            .map_or_else(
                || {
                    snapshot
                        .path()
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                },
                |entry| std::borrow::Cow::Borrowed(super::nested::file_name(&entry.name)),
            );
        let stem = if format.starts_with("tar-") {
            arcforge_core::archive::tar::split_name(&filename).0
        } else {
            Path::new(filename.as_ref())
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("Archive")
        };
        let name = format!("{stem} converted.{}", FORMATS[selected].2);
        let name = arcforge_core::archive::local_file_name(&name);
        let formats = SaveFormats {
            label: "Format:".into(),
            formats: FORMATS
                .iter()
                .map(|(_, label, extension)| SaveFormat {
                    name: super::new_archive::platform_case(label),
                    extension: (*extension).into(),
                    separated: false,
                })
                .collect(),
            selected,
            input: None,
        };
        Some((name, formats))
    }

    pub(super) fn conversion_destination_picked(
        &mut self,
        destination: Option<PathBuf>,
        format: Option<usize>,
        context: &egui::Context,
    ) {
        let Some(mut destination) = destination else {
            return;
        };
        if !self.can_convert_archive() {
            return;
        }
        let (Some((suggested, formats)), Some(document)) =
            (self.conversion_picker_request(), self.document.clone())
        else {
            return;
        };
        let fallback = format
            .filter(|index| *index < FORMATS.len())
            .unwrap_or(formats.selected);
        let Some(name) = destination.file_name() else {
            return;
        };
        let chosen = if let Some(name) = name.to_str() {
            let (name, chosen) = formats.answer(name, &suggested, fallback);
            destination.set_file_name(name);
            chosen
        } else if let Some(chosen) = destination
            .extension()
            .and_then(|extension| extension.to_str())
            .and_then(|extension| {
                FORMATS
                    .iter()
                    .position(|(_, _, suffix)| extension.eq_ignore_ascii_case(suffix))
            })
        {
            chosen
        } else {
            // Keep the units typed into the system panel.
            let mut name = name.to_owned();
            name.push(".");
            name.push(FORMATS[fallback].2);
            destination.set_file_name(name);
            fallback
        };
        let request = Request {
            document,
            destination,
            options: ConversionOptions {
                format: FORMATS[chosen].0,
                consent: ConversionConsent::default(),
            },
            target: None,
            #[cfg(target_os = "macos")]
            omissions: Arc::default(),
        };
        let previous = self.current;
        self.submit(
            Task::ReviewConversion(request),
            true,
            "Reviewing archive conversion…",
            context,
        );
        if self.current.is_some() && self.current != previous {
            self.conversion.running = Some(Running {
                writing: None,
                cancel_requested: false,
            });
        }
    }

    pub(super) fn service_conversion_review<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(review) = &mut self.conversion.review else {
            return;
        };
        if review.alert.is_none() {
            let scroll = review.page.is_some() && self.native_input_review.is_some();
            let alert = review.native_alert(self.appearance, scroll);
            let presenter = if scroll {
                &mut self.native_input_review
            } else {
                &mut self.native_alerts
            };
            #[cfg(target_os = "macos")]
            let future = if review.page.is_none() && !review.approvals.is_empty() {
                #[cfg(test)]
                super::alert_inventory::record(&alert);
                let Some(approve) = &mut self.conversion.approvals else {
                    self.answer_conversion_review(
                        NativeAlertAnswer::Unavailable(
                            "The conversion approval sheet is unavailable.".into(),
                        ),
                        context,
                    );
                    return;
                };
                Some(approve(
                    alert,
                    super::AlertParent::of(parent),
                    &review.approvals,
                ))
            } else {
                present_alert(presenter, alert, parent)
            };
            #[cfg(not(target_os = "macos"))]
            let future = present_alert(presenter, alert, parent);
            let Some(future) = future else {
                self.answer_conversion_review(
                    NativeAlertAnswer::Unavailable(
                        "The native conversion review is unavailable.".into(),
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
        let (future, waker) = review
            .alert
            .as_mut()
            .expect("conversion review was presented");
        if let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
            self.answer_conversion_review(answer, context);
            context.request_repaint();
        }
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn capture_conversion_alert(&self) -> Option<NativeAlert> {
        self.conversion
            .review
            .as_ref()
            .filter(|review| review.alert.is_some() && review.page.is_none())
            .map(|review| review.native_alert(self.appearance, false))
    }

    pub(super) fn answer_conversion_review(
        &mut self,
        answer: NativeAlertAnswer,
        context: &egui::Context,
    ) {
        let Some(mut review) = self.conversion.review.take() else {
            return;
        };
        match answer {
            NativeAlertAnswer::Action(0) if review.page.is_none() => {
                #[cfg(target_os = "macos")]
                {
                    review.request.omissions = Arc::new(review.review.left_out);
                }
                let losses = &review.review.blocked_by;
                review.request.options.consent = ConversionConsent {
                    allow_comment_loss: losses.contains(&ConversionFeature::Comments),
                    allow_encryption_loss: losses.contains(&ConversionFeature::Encryption),
                    ..ConversionConsent::default()
                };
                self.start_conversion(review.request, context);
            }
            NativeAlertAnswer::Action(0) => {
                review.page = None;
                review.alert = None;
                self.conversion.review = Some(review);
            }
            NativeAlertAnswer::Action(action) if review.advance(action) => {
                review.alert = None;
                self.conversion.review = Some(review);
            }
            NativeAlertAnswer::Unavailable(reason) => {
                self.status = "Conversion review could not be opened.".into();
                self.error = Some(escape_display(&reason));
            }
            _ => self.status = "Conversion canceled.".into(),
        }
    }

    pub(super) fn start_conversion(&mut self, request: Request, context: &egui::Context) {
        if !self.can_convert_archive()
            || !self
                .document
                .as_ref()
                .is_some_and(|document| Arc::ptr_eq(document, &request.document))
        {
            self.status =
                "The archive changed or another operation started. Review the conversion again."
                    .into();
            return;
        }
        if request.document.snapshot.password_status() == PasswordStatus::Missing {
            self.ask_conversion_password(request, None, None);
            return;
        }
        // It reads the archive and writes the new one: another job that
        // writes either waits for it (#46). The window goes on meanwhile.
        let label = archive_label(request.document.snapshot.path());
        let claims = arcforge_core::jobs::Claims::default()
            .read(request.document.source.path())
            .write(&request.destination);
        let operation = super::operations::Operation::Convert {
            label: label.clone(),
            request: Box::new(request),
        };
        match self.submit_operation(operation, &format!("Convert “{label}”"), claims, context) {
            Ok((id, _)) => {
                self.error = None;
                self.status =
                    if self.operations.state(id) == Some(arcforge_core::jobs::JobState::Queued) {
                        format!("The conversion of “{label}” waits for the operations before it.")
                    } else {
                        format!("Converting “{label}”…")
                    };
            }
            Err(reason) => self.error = Some(reason),
        }
    }

    /// The conversion job ended. Its result goes to the status line; a
    /// question about the password is asked only while its archive is
    /// still the open one. Returns how it ended and whether it is over.
    pub(super) fn finish_conversion_job(
        &mut self,
        request: Request,
        canceled: bool,
        result: Result<super::jobs::Completed, ArchiveError>,
    ) -> (arcforge_core::jobs::JobOutcome, bool) {
        use arcforge_core::jobs::JobOutcome;
        let open = self
            .document
            .as_ref()
            .is_some_and(|document| Arc::ptr_eq(document, &request.document));
        match result {
            Ok(super::jobs::Completed::Conversion(completed)) => {
                #[cfg(target_os = "macos")]
                if matches!(&*completed, Completed::Reviewed { .. }) {
                    if canceled || !open || !self.can_convert_archive() {
                        self.status =
                            "Conversion stopped before writing. Review the archive again.".into();
                        return (JobOutcome::Canceled, true);
                    }
                    self.finish_conversion(
                        *completed,
                        Some(Running {
                            writing: None,
                            cancel_requested: false,
                        }),
                    );
                    self.status =
                        "The list of omitted items changed. Review it before converting.".into();
                    return (JobOutcome::Canceled, true);
                }
                self.finish_conversion(
                    *completed,
                    Some(Running {
                        writing: None,
                        cancel_requested: canceled,
                    }),
                );
                (JobOutcome::Completed, true)
            }
            Ok(_) => (JobOutcome::Failed, true),
            Err(error) if open => {
                let outcome = if error == ArchiveError::Cancelled || canceled {
                    JobOutcome::Canceled
                } else {
                    JobOutcome::Failed
                };
                let over = self.conversion_failed(
                    error,
                    Running {
                        writing: Some(request),
                        cancel_requested: canceled,
                    },
                );
                (outcome, over)
            }
            Err(error) => {
                let canceled = canceled || error == ArchiveError::Cancelled;
                self.status = if canceled {
                    "Conversion canceled."
                } else {
                    "Conversion did not publish an archive."
                }
                .into();
                self.error = (!canceled).then(|| native_path::archive_error(&error));
                let outcome = if canceled {
                    JobOutcome::Canceled
                } else {
                    JobOutcome::Failed
                };
                (outcome, true)
            }
        }
    }

    fn ask_conversion_password(
        &mut self,
        request: Request,
        entry: Option<arcforge_core::archive::EntryId>,
        retry: Option<Retry>,
    ) {
        self.ask_password(
            Purpose::Unlock {
                document: request.document.clone(),
                entry,
                resume: Resume::ConvertArchive(Box::new(request)),
            },
            retry,
        );
    }

    pub(super) fn finish_conversion(&mut self, result: Completed, running: Option<Running>) {
        match result {
            Completed::Reviewed {
                request,
                review,
                #[cfg(target_os = "macos")]
                approvals,
            } => {
                if running.is_none_or(|running| running.cancel_requested) {
                    self.status = "Conversion canceled.".into();
                    return;
                }
                self.status = "Review the new archive.".into();
                self.conversion.review = Some(Review {
                    request: *request,
                    review: *review,
                    #[cfg(target_os = "macos")]
                    approvals,
                    page: None,
                    alert: None,
                });
            }
            Completed::Written(report) => {
                let output = archive_label(&report.review.destination.native_path);
                let files = super::counted(report.written.files as u64, "file", "files");
                let folders = super::counted(report.written.folders as u64, "folder", "folders");
                let links = match report.written.links {
                    0 => String::new(),
                    links => format!(", {}", super::counted(links as u64, "link", "links")),
                };
                self.status = format!(
                    "Converted to “{output}” · {files}, {folders}{links} · {} · Source archive unchanged",
                    format_bytes(report.written.bytes_written),
                );
                if let Some(missing) = left_out_line(&report.review.left_out, "is not in it") {
                    self.status.push_str(" · ");
                    self.status.push_str(&missing);
                }
                if !report.written.post_commit_warnings.is_empty() {
                    self.status =
                        "Conversion finished with warnings. Check the recovery details below."
                            .into();
                    self.error = Some(escape_display(
                        &report.written.post_commit_warnings.join("\n"),
                    ));
                }
            }
        }
    }

    pub(super) fn conversion_worker_stopped(&mut self) {
        if let Some(job) = self.conversion.running.take() {
            self.status = if job.writing.is_some() {
                "Conversion worker stopped. Check the chosen filename."
            } else {
                "Conversion review stopped."
            }
            .into();
        }
    }

    pub(super) fn conversion_failed(&mut self, error: ArchiveError, job: Running) -> bool {
        if let Some(request) = job.writing
            && !job.cancel_requested
        {
            match error {
                ArchiveError::PasswordRequired { entry_id } => {
                    self.ask_conversion_password(request, entry_id, None);
                    return false;
                }
                ArchiveError::DamagedOrEncrypted { entry_id, .. } => {
                    self.ask_conversion_password(request, Some(entry_id), None);
                    return false;
                }
                ArchiveError::WrongPassword { entry_id, evidence } => {
                    self.ask_conversion_password(request, entry_id, Some(Retry::Wrong(evidence)));
                    return false;
                }
                _ => {}
            }
        }
        self.source_changed |= error == ArchiveError::SourceChanged;
        self.status = if job.cancel_requested || error == ArchiveError::Cancelled {
            "Conversion canceled."
        } else if matches!(error, ArchiveError::DestinationExists(_)) {
            "Choose a new filename to convert this archive."
        } else {
            "Conversion did not publish an archive."
        }
        .into();
        self.error = (error != ArchiveError::Cancelled).then(|| native_path::archive_error(&error));
        true
    }

    pub(super) fn show_conversion_progress(&mut self, sample: ConversionProgress) {
        if self.conversion.cancel_requested() {
            return;
        }
        self.status = match sample {
            ConversionProgress::Decoding {
                done,
                total,
                sample,
            } => {
                let bytes = format_bytes(sample.total_bytes_written);
                if sample.bytes_discarded > 0 {
                    format!(
                        "Reading source · {done} of {total} entries · {bytes} copied · {} decoded to reach them",
                        format_bytes(sample.bytes_discarded)
                    )
                } else {
                    format!("Reading source · {done} of {total} entries · {bytes} copied")
                }
            }
            ConversionProgress::Creating(sample) => {
                let phase = if sample.phase == CreatePhase::Verifying {
                    "Verifying"
                } else {
                    "Writing"
                };
                format!(
                    "{phase} new archive · {} of {} entries · {}",
                    sample.entries_done,
                    sample.entries_total,
                    format_bytes(sample.bytes_done)
                )
            }
            ConversionProgress::Publishing => {
                "Checking the source and publishing the verified archive…".into()
            }
        }
    }

    pub(super) fn stop_conversion(&mut self) -> bool {
        let Some(running) = &mut self.conversion.running else {
            return false;
        };
        if let Some(worker) = &mut self.worker {
            worker.cancel();
        }
        running.cancel_requested = true;
        self.status = "Cancellation requested; waiting for the conversion result…".into();
        true
    }
}

/// The first item that the new archive does not have, and how many there are.
fn left_out_line(left_out: &[LeftOut], verb: &str) -> Option<String> {
    let first = left_out.first()?;
    let name = super::bounded_display(first.path.trim_end_matches('/'));
    let more = left_out.len() as u64 - 1;
    Some(if more == 0 {
        format!("“{name}” {verb}: it {}.", first.reason)
    } else {
        let verb = verb.replacen("is", "are", 1);
        let more = super::counted(more, "more item", "more items");
        format!("“{name}” and {more} {verb}. The first {}.", first.reason)
    })
}

/// The full path of the new archive when it is long, and every item that is
/// left out.
fn details(target: Option<String>, left_out: &[LeftOut]) -> Option<String> {
    const SHOWN: usize = 500;
    let mut lines: Vec<String> = target.into_iter().collect();
    if !left_out.is_empty() {
        lines.push("Not in the new archive:".into());
    }
    let shown = left_out.iter().take(SHOWN);
    lines.extend(shown.map(|item| format!("{}: {}", escape_display(&item.path), item.reason)));
    if left_out.len() > SHOWN {
        lines.push(format!("and {} more", left_out.len() - SHOWN));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

impl Review {
    fn advance(&mut self, action: usize) -> bool {
        let included = !self.review.entries.is_empty();
        self.page = Some(match self.page {
            None if action == 1 && included => ReviewPage::Entries(0),
            Some(ReviewPage::Entries(page)) if action == 1 && self.pages() > 1 => {
                ReviewPage::Entries((page + 1) % self.pages())
            }
            #[cfg(target_os = "macos")]
            None if action == 1 + usize::from(included) && self.has_omission_pages() => {
                ReviewPage::Omissions(0)
            }
            #[cfg(target_os = "macos")]
            Some(ReviewPage::Omissions(page))
                if action == 1 && page + 1 < self.omission_pages() =>
            {
                ReviewPage::Omissions(page + 1)
            }
            _ => return false,
        });
        true
    }

    #[cfg(target_os = "macos")]
    fn has_omission_pages(&self) -> bool {
        self.review.left_out.len() > ENTRIES_PER_PAGE
    }

    #[cfg(target_os = "macos")]
    fn omission_pages(&self) -> usize {
        self.review.left_out.len().div_ceil(OMISSIONS_PER_PAGE)
    }

    fn pages(&self) -> usize {
        self.review.entries.len().div_ceil(ENTRIES_PER_PAGE)
    }

    fn native_alert(&self, appearance: Appearance, scroll: bool) -> NativeAlert {
        let (question, detail, details, actions, loses_data) = match self.page {
            Some(ReviewPage::Entries(page)) => self.entry_page(page, scroll),
            #[cfg(target_os = "macos")]
            Some(ReviewPage::Omissions(page)) => self.omissions(page),
            None => self.summary(),
        };
        #[cfg(target_os = "macos")]
        let loses_data = loses_data || (self.page.is_none() && !self.approvals.is_empty());
        NativeAlert {
            question,
            detail,
            actions,
            loses_data,
            details,
            destructive: None,
            document_close: false,
            kind: if loses_data {
                AlertKind::Warning
            } else {
                AlertKind::Question
            },
            dismiss: Dismiss::Cancel,
            appearance,
            close_requested: None,
        }
    }

    fn summary(&self) -> (String, String, Option<String>, Vec<AlertAction>, bool) {
        let review = &self.review;
        let source = super::nested::chain_label(&self.request.document.snapshot);
        let target = native_path::display(&review.destination.native_path);
        let long_path = target.chars().nth(250).is_some();
        let name = if long_path {
            format!(
                "“{}” (see Details for the full path)",
                archive_label(&review.destination.native_path)
            )
        } else {
            target.clone()
        };
        let to = FORMATS
            .iter()
            .find_map(|(format, label, _)| {
                (*format == self.request.options.format).then_some(*label)
            })
            .expect("conversion format is offered in the picker");
        let entries = review.entries.len();
        let size = review
            .total_bytes
            .map_or_else(|| "Decoded size unknown".into(), format_bytes);
        let count = super::counted(entries as u64, "entry", "entries");
        let mut detail = format!(
            "From “{source}” · {} ({})\nTo {name} · {to} ({})\n{count} · {size}\n\n",
            review.source.format, review.source.provider, review.destination.provider,
        );
        let _ = writeln!(
            detail,
            "ArcForge keeps the source archive and writes a new file."
        );
        if review.source.has_solid_entries {
            let _ = writeln!(
                detail,
                "The source contains solid blocks; entries in them are decoded in order."
            );
        }
        if review.source.nested_depth > 0 {
            let _ = writeln!(
                detail,
                "The source is an archive inside another archive (depth {}).",
                review.source.nested_depth
            );
        }
        detail.push('\n');
        for effect in &review.effects {
            let action = match effect.action {
                MetadataAction::Preserve => "Keep",
                MetadataAction::Transform => "Change",
                MetadataAction::Drop => "Omit",
                MetadataAction::Unsupported => "Unsupported",
            };
            let _ = writeln!(detail, "{action} · {}", effect.description);
        }
        match review.changed_names.len() {
            0 => {}
            1 => detail.push_str(
                "1 entry gets a number in its name, because another has the same path.\n",
            ),
            count => {
                let _ = writeln!(
                    detail,
                    "{count} entries get a number in their names, because others have the same paths."
                );
            }
        }
        match review.relative_paths {
            0 => {}
            1 => detail.push_str("1 path is made relative.\n"),
            count => {
                let _ = writeln!(detail, "{count} paths are made relative.");
            }
        }
        #[cfg(target_os = "macos")]
        let left_out = if self.has_omission_pages() {
            let _ = writeln!(
                detail,
                "{} items are left out. Review Omissions lists each item and its reason.",
                review.left_out.len()
            );
            &[][..]
        } else {
            review.left_out.as_slice()
        };
        #[cfg(not(target_os = "macos"))]
        let left_out = review.left_out.as_slice();
        if let Some(line) = left_out_line(left_out, "is left out") {
            let _ = writeln!(detail, "{line} Details has every such item.");
        }
        let mut actions = vec![AlertAction {
            label: "Convert".into(),
            access_key: 'v',
        }];
        if entries > 0 {
            actions.push(AlertAction {
                label: super::new_archive::platform_case("Review Entries…").into(),
                access_key: 'R',
            });
        }
        #[cfg(target_os = "macos")]
        if self.has_omission_pages() {
            actions.push(AlertAction {
                label: "Review Omissions…".into(),
                access_key: 'O',
            });
        }
        (
            "Convert this archive?".into(),
            detail.trim_end().to_owned(),
            details(long_path.then_some(target), left_out),
            actions,
            !review.blocked_by.is_empty(),
        )
    }

    #[cfg(target_os = "macos")]
    fn omissions(&self, page: usize) -> (String, String, Option<String>, Vec<AlertAction>, bool) {
        let items = &self.review.left_out;
        let start = page * OMISSIONS_PER_PAGE;
        let end = (start + OMISSIONS_PER_PAGE).min(items.len());
        let mut actions = vec![AlertAction {
            label: "Back to Review".into(),
            access_key: 'B',
        }];
        if end < items.len() {
            actions.push(AlertAction {
                label: "Next Omissions".into(),
                access_key: 'N',
            });
        }
        (
            "Items omitted from the new archive".into(),
            format!("Items {}–{} of {}", start + 1, end, items.len()),
            details(None, &items[start..end]),
            actions,
            false,
        )
    }

    fn entry_page(
        &self,
        page: usize,
        scroll: bool,
    ) -> (String, String, Option<String>, Vec<AlertAction>, bool) {
        let mut paths = String::new();
        let title = format!("Page {} of {}", page + 1, self.pages());
        for entry in self
            .review
            .entries
            .iter()
            .skip(page * ENTRIES_PER_PAGE)
            .take(ENTRIES_PER_PAGE)
        {
            let _ = writeln!(
                paths,
                "[{}]  {}",
                entry.entry_id,
                escape_display(&entry.path)
            );
        }
        let mut actions = vec![AlertAction {
            label: super::new_archive::platform_case("Back to Review").into(),
            access_key: 'B',
        }];
        if self.pages() > 1 {
            actions.push(AlertAction {
                label: super::new_archive::platform_case("Next Entries").into(),
                access_key: 'N',
            });
        }
        let paths = paths.trim_end_matches('\n');
        let (detail, details) = if scroll {
            (title, Some(paths.to_owned()))
        } else if paths.lines().any(|line| line.chars().nth(150).is_some()) {
            (
                format!("{title} · See Details for the full paths."),
                Some(paths.to_owned()),
            )
        } else {
            (format!("{title}\n\n{paths}"), None)
        };
        (
            "Entries in the new archive".into(),
            detail,
            details,
            actions,
            false,
        )
    }
}

fn limits(request: &Request, zip_limits: &StreamLimits) -> ExtractionLimits {
    let mut limits = ExtractionLimits::default();
    if request.options.format == ConversionFormat::Zip {
        limits.stream = zip_limits.clone();
    }
    limits.stream.decoder_memory = request.document.decoder_memory();
    limits
}

// The generic effects also describe format limits when nothing in this
// document has the affected metadata. Ask about actual losses, once per
// kind. Inspect the listing here on the worker, never in the AppKit loop.
#[cfg(target_os = "macos")]
fn approvals(
    plan: &ConversionReview,
    source: &arcforge_core::archive::ArchiveSnapshot,
    cancel: &arcforge_core::archive::CancellationToken,
) -> Result<Vec<&'static str>, ArchiveError> {
    use arcforge_core::archive::InputSkip;
    let mut labels = Vec::new();
    if plan.blocked_by.contains(&ConversionFeature::Comments) {
        labels.push("Omit archive and file comments");
    }
    if plan.blocked_by.contains(&ConversionFeature::Encryption) {
        labels.push("Write readable names and unencrypted files");
    }
    let mut links = false;
    let mut special = false;
    let mut other = false;
    for item in &plan.left_out {
        if cancel.is_cancelled() {
            return Err(ArchiveError::Cancelled);
        }
        match item.reason {
            InputSkip::Link | InputSkip::LinkTarget { .. } => links = true,
            InputSkip::Special => special = true,
            _ => other = true,
        }
    }
    if links {
        labels.push("Leave out the listed links");
    }
    if special {
        labels.push("Leave out the listed special files");
    }
    if other {
        labels.push("Leave out the other listed entries");
    }
    let drops_modes = plan.effects.iter().any(|effect| {
        effect.feature == ConversionFeature::Permissions && effect.action == MetadataAction::Drop
    });
    let mut modes = false;
    let mut privileged = false;
    let mut local_times = false;
    let mut extras = false;
    for item in &plan.entries {
        if cancel.is_cancelled() {
            return Err(ArchiveError::Cancelled);
        }
        if let Some(entry) = source.entry(item.entry_id) {
            modes |= drops_modes && entry.posix_permissions.is_some();
            privileged |= !drops_modes
                && entry
                    .posix_permissions
                    .is_some_and(|mode| mode & 0o7000 != 0);
            local_times |= entry.modified_time.dos_seconds.is_some()
                && entry.modified_time.utc_seconds.is_none();
            extras |= !entry.raw_extra_hex.is_empty() || !entry.raw_local_extra_hex.is_empty();
        }
    }
    if modes {
        labels.push("Omit stored file permissions");
    }
    if privileged {
        labels.push("Remove special permission bits");
    }
    if local_times {
        labels.push("Discard local modification times without a time zone");
    }
    if extras {
        labels.push("Rebuild entries without the original ZIP extra fields");
    }
    Ok(labels)
}

pub(super) fn review(
    request: &Request,
    zip_limits: &StreamLimits,
    cancel: &arcforge_core::archive::CancellationToken,
) -> Result<Completed, ArchiveError> {
    let (review, target) = arcforge_core::archive::prepare_conversion(
        &request.document.snapshot,
        &request.destination,
        request.options.format,
        request.options.consent,
        &limits(request, zip_limits),
        cancel,
    )?;
    let mut request = request.clone();
    request.target = Some(Arc::new(target));
    Ok(Completed::Reviewed {
        #[cfg(target_os = "macos")]
        approvals: approvals(&review, &request.document.snapshot, cancel)?,
        request: Box::new(request),
        review: Box::new(review),
    })
}

pub(super) fn write(
    request: &Request,
    zip_limits: &StreamLimits,
    cancel: &arcforge_core::archive::CancellationToken,
    progress: &super::jobs::ReportProgress,
) -> Result<Completed, ArchiveError> {
    let mut last = std::time::Instant::now();
    let mut previous_phase = None;
    let target = request
        .target
        .as_deref()
        .expect("conversion destination reviewed");
    let mut report_progress = |sample| {
        let phase = match sample {
            ConversionProgress::Decoding { .. } => ConversionPhase::Decoding,
            ConversionProgress::Creating(sample) => ConversionPhase::Creating(sample.phase),
            ConversionProgress::Publishing => ConversionPhase::Publishing,
        };
        if previous_phase != Some(phase) || last.elapsed() >= std::time::Duration::from_millis(100)
        {
            progress(super::jobs::JobProgress::Conversion(sample));
            previous_phase = Some(phase);
            last = std::time::Instant::now();
        }
    };
    #[cfg(not(target_os = "macos"))]
    {
        target
            .convert(
                &request.document.snapshot,
                request.options,
                &limits(request, zip_limits),
                cancel,
                &mut report_progress,
            )
            .map(|report| Completed::Written(Box::new(report)))
    }
    #[cfg(target_os = "macos")]
    match target.convert_reviewed(
        &request.document.snapshot,
        request.options,
        &limits(request, zip_limits),
        cancel,
        &mut report_progress,
        &request.omissions,
    )? {
        arcforge_core::archive::ConversionOutcome::Written(report) => {
            Ok(Completed::Written(report))
        }
        arcforge_core::archive::ConversionOutcome::Revised(review) => {
            let mut request = request.clone();
            request.options.consent = ConversionConsent::default();
            request.omissions = Arc::default();
            Ok(Completed::Reviewed {
                approvals: approvals(&review, &request.document.snapshot, cancel)?,
                request: Box::new(request),
                review,
            })
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConversionPhase {
    Decoding,
    Creating(CreatePhase),
    Publishing,
}
