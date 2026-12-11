//! The macOS Extract sheet keeps one panel for all its forms. Before scene
//! 35 opens its own form, this shows and closes two others and checks the
//! folder name of each: a field editor that stays open carries the earlier
//! name into the next form.

use std::path::Path;
use std::time::Duration;

use crate::{ArchiveWorkspace, ExtractionScope};

const EARLIER_NAMES: [&str; 2] = ["Field notes-extracted", "Field photos-extracted"];
/// Long enough for AppKit to give the sheet the keyboard, in seconds.
const SETTLED: f64 = 0.5;

#[derive(Default)]
pub(crate) struct EarlierForms {
    done: usize,
    /// The name in the sheet on screen, and since when it is there.
    shown: Option<String>,
    since: Option<f64>,
}

impl ArchiveWorkspace {
    /// The folder name in the platform's Extract sheet while it is visible.
    pub fn capture_extraction_form_name(&mut self, shown: Option<String>) {
        self.capture_earlier_forms.shown = shown;
    }

    /// Returns whether the earlier forms have come and gone.
    pub(super) fn earlier_extraction_forms(
        &mut self,
        folder: &Path,
        context: &egui::Context,
    ) -> Result<bool, String> {
        if !cfg!(target_os = "macos") {
            return Ok(true);
        }
        let now = context.input(|input| input.time);
        let earlier = &mut self.capture_earlier_forms;
        let Some(&name) = EARLIER_NAMES.get(earlier.done) else {
            return Ok(true);
        };
        context.request_repaint_after(Duration::from_millis(25));
        let Some(shown) = &earlier.shown else {
            earlier.since = None;
            if !self.extraction.open {
                self.review_extraction_parent(ExtractionScope::All, folder.to_owned(), false);
                self.extraction.name_input = name.into();
            }
            return Ok(false);
        };
        if !self.extraction.open || now - *earlier.since.get_or_insert(now) < SETTLED {
            return Ok(false);
        }
        if shown != name {
            return Err(format!(
                "the Extract sheet shows the folder name {shown:?} instead of {name:?}"
            ));
        }
        earlier.done += 1;
        self.close_extraction_sheet();
        Ok(false)
    }
}
