//! Review exactly the names the settings worker will try to insert.
//! Validation and reading happen once. A changed or removed transfer file
//! cannot substitute a different program after the user sees the sheet.

use arcforge_core::settings::ImportedPreset;

use super::*;
use crate::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};

pub(super) struct Review {
    path: PathBuf,
    names: Vec<ImportedPreset>,
    items: Arc<[Saved<Preset>]>,
    programs: bool,
    alert: Option<(NativeAlertFuture, Waker)>,
}

impl Review {
    fn question(&self, appearance: arcforge_core::settings::Appearance) -> NativeAlert {
        let count = self.names.len();
        let what = if count == 1 {
            "one preset".into()
        } else {
            format!("{count} presets")
        };
        // Keep the system sheet usable even with 100 long names. Give the
        // new names of collisions priority over unchanged names.
        let mut lines = Vec::new();
        let renamed = |name: &&ImportedPreset| name.original != name.name;
        for entry in self
            .names
            .iter()
            .filter(renamed)
            .chain(self.names.iter().filter(|name| !renamed(name)))
            .take(4)
        {
            let from = escape_display(&entry.original);
            if entry.original == entry.name {
                lines.push(format!("“{from}”"));
            } else {
                lines.push(format!("“{from}” → “{}”", escape_display(&entry.name)));
            }
        }
        if count > lines.len() {
            lines.push(format!("And {} more.", count - lines.len()));
        }
        lines.push("Your current presets and defaults will stay in place.".into());
        if self.programs {
            lines.push(if BuildVariant::CURRENT.runs_programs() {
                "Imported programs need your approval on this Mac before use."
            } else {
                "This edition cannot run programs. Remove them in Afterward before using those presets."
            }.into());
        }
        NativeAlert {
            question: format!("Import {what} from “{}”?", file_name(&self.path)),
            detail: lines.join("\n"),
            details: None,
            actions: vec![AlertAction {
                label: "Import".into(),
                access_key: 'I',
            }],
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: AlertKind::Question,
            dismiss: Dismiss::Cancel,
            appearance,
            close_requested: None,
        }
    }
}

impl ArchiveWorkspace {
    pub(super) fn review_import(
        &mut self,
        path: &Path,
        names: Vec<ImportedPreset>,
        list: &SavedList<Preset>,
        context: &egui::Context,
    ) {
        if self.forms.settings.is_none()
            || self.preset_work.import_busy()
            || self.settings_read_only()
            || self.native_picker_pending()
            || self.question_window().is_some()
            || self.new_archive_window_open()
            || !self.has(crate::EditionFeature::Automation)
        {
            self.note_presets("Nothing was imported. Try again from Presets in Settings.".into());
            return;
        }
        let Some(items) = names
            .iter()
            .map(|name| list.get(&name.id).cloned())
            .collect::<Option<Vec<_>>>()
        else {
            self.note_presets("Nothing was imported. Check the names and try again.".into());
            return;
        };
        let programs = items.iter().any(|item| {
            item.value
                .as_ref()
                .ok()
                .and_then(Preset::after)
                .is_some_and(|plan| !plan.programs.is_empty())
        });
        self.leave_for_a_question(FormWindow::Settings);
        self.preset_work.review = Some(Review {
            path: path.into(),
            names,
            items: items.into(),
            programs,
            alert: None,
        });
        context.request_repaint();
    }

    pub(crate) fn service_preset_import<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        if self.preset_work.review.is_none() {
            return;
        }
        if self.question_window() != Some(FormWindow::Settings) {
            self.preset_work.review = None;
            self.note_presets("Nothing was imported. Reopen Presets to try again.".into());
            return;
        }
        let review = self.preset_work.review.as_mut().expect("checked above");
        if review.alert.is_none() {
            let question = review.question(self.appearance);
            review.alert = present_alert(&mut self.native_alerts, question, parent).map(|future| {
                (
                    future,
                    Waker::from(Arc::new(PickerRepaint(context.clone()))),
                )
            });
        }
        let answer = match &mut review.alert {
            Some((future, waker)) => {
                match future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
                    Poll::Pending => return,
                    Poll::Ready(answer) => answer,
                }
            }
            None => NativeAlertAnswer::Unavailable(String::new()),
        };
        let mut review = self.preset_work.review.take().expect("pending review");
        context.request_repaint();
        match answer {
            NativeAlertAnswer::Action(0) if self.has(crate::EditionFeature::Automation) => {
                review.alert = None;
                if self.queue_preset_import(Arc::clone(&review.items), context) {
                    self.preset_work.saving_import = Some(review);
                    self.note_presets("Saving presets…".into());
                } else {
                    self.note_presets(
                        "Nothing was imported. Check that settings can be saved.".into(),
                    );
                }
            }
            NativeAlertAnswer::Cancel => self.note_presets("Import canceled.".into()),
            _ => self.note_presets(
                "Nothing was imported. ArcForge could not confirm the import.".into(),
            ),
        }
    }

    pub(crate) fn preset_import_result(&mut self, saved: bool) {
        let Some(review) = self.preset_work.saving_import.take() else {
            return;
        };
        if !saved {
            self.note_presets(
                "Nothing was imported. Check the current presets and try again.".into(),
            );
            return;
        }
        // A later queued save can delay publication of the list. Retain
        // the reviewed ID and kind so that row is selected when it arrives.
        self.imported_presets(
            &review.path,
            &review.names,
            review.items.first(),
            review.programs,
        );
    }
}
