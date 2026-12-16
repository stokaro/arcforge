//! Hosted experiment only. Prepare files for one stable selection on a
//! worker. Revoke them when selection changes. No passwords or folders.
use super::*;

struct Prepared(Option<AppCopies>);

impl Drop for Prepared {
    fn drop(&mut self) {
        if let Some(copies) = self.0.take() {
            copies.withdraw();
        }
    }
}

struct Pending {
    cancel: CancellationToken,
    result: std::sync::mpsc::Receiver<Prepared>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

#[derive(Default)]
pub(crate) struct Trial {
    selection: Option<(CopyOrigin, Vec<RowKey>)>,
    pending: Option<Pending>,
    spent: bool,
}

impl ArchiveWorkspace {
    pub fn trial_prepare_on_selection(&mut self, context: &egui::Context) {
        if std::env::var("RUNNER_ENVIRONMENT").as_deref() != Ok("github-hosted")
            || std::env::var_os("ARCFORGE_EAGER_URL_PROBE").is_none()
        {
            return;
        }
        let origin = CopyOrigin {
            document: self.document_token,
            generation: self.generation,
        };
        let keys = self.selected_keys();
        let same = self
            .eager_trial
            .selection
            .as_ref()
            .is_some_and(|(source, which)| *source == origin && *which == keys);
        if !self.can_begin_archive_drag() {
            self.eager_trial.pending = None;
            self.eager_trial.spent = true;
            return;
        }
        if same && !(self.eager_trial.spent && context.input(|i| i.pointer.primary_pressed())) {
            return;
        }
        self.eager_trial.pending = None;
        self.eager_trial.spent = false;
        self.eager_trial.selection = Some((origin, keys.clone()));
        if keys.is_empty() || !keys.iter().all(|key| matches!(key, RowKey::Entry(_))) {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        let selections: Option<Vec<_>> = keys
            .iter()
            .map(|key| {
                let RowKey::Entry(entry) = key else {
                    return None;
                };
                let file = document.entry(*entry)?;
                if file.encrypted || file.name.state != NameState::Resolved || file.is_directory {
                    return None;
                }
                let name = file.name.display.rsplit('/').next()?;
                if matches!(name, "" | "." | "..") || name.contains(['\\', '\0']) {
                    return None;
                }
                Some((
                    name.to_owned(),
                    Selection {
                        path: file.name.display.clone(),
                        directory: false,
                        entry: Some(*entry),
                    },
                ))
            })
            .collect();
        let Some(selections) = selections.filter(|list| offers_apps(&document, list)) else {
            return;
        };
        let Ok(session) = self.temporary.session() else {
            return;
        };
        let cancel = CancellationToken::new();
        let plan = AppCopyPlan {
            document,
            selections,
            session,
            copy_options: CopyOptions {
                origin,
                ..CopyOptions::default()
            },
            cancel: cancel.clone(),
            progress: Arc::default(),
            repaint: context.clone(),
        };
        let (sender, result) = std::sync::mpsc::channel();
        self.eager_trial.pending = Some(Pending { cancel, result });
        std::thread::spawn(move || {
            let at = std::time::Instant::now();
            let copies = plan.write();
            eprintln!(
                "TRIAL selection count={} prepared={} elapsed_us={}",
                keys.len(),
                copies.is_ok(),
                at.elapsed().as_micros()
            );
            if let Ok(copies) = copies {
                let _ = sender.send(Prepared(Some(copies)));
            }
        });
    }

    pub(super) fn trial_take(
        &mut self,
        selections: &[(String, Selection)],
        work: &ArchiveDragWork,
    ) -> Option<Vec<std::path::PathBuf>> {
        self.eager_trial.spent = true;
        let pending = self.eager_trial.pending.take()?;
        let (origin, keys) = self.eager_trial.selection.as_ref()?;
        if self.document_token != origin.document
            || self.generation != origin.generation
            || !keys.iter().eq(selections
                .iter()
                .map(|(_, item)| item.entry.map(RowKey::Entry))
                .collect::<Option<Vec<_>>>()?
                .iter())
        {
            return None;
        }
        let mut prepared = pending.result.try_recv().ok()?;
        let mut copies = prepared.0.take()?;
        let paths = copies.paths.clone();
        copies.progress = work.state.clone();
        work.state.lock().ok()?.pending.push(copies);
        Some(paths)
    }
}

// Measurements are confined to the hosted experiment.
#[cfg(test)]
impl ArchiveWorkspace {
    pub(crate) fn trial_measure_ready(&self, count: usize) {
        let p = self.eager_trial.pending.as_ref().unwrap();
        let reply = p
            .result
            .recv_timeout(std::time::Duration::from_secs(120))
            .unwrap();
        let paths = reply.0.as_ref().unwrap().paths.clone();
        assert_eq!(paths.len(), count);
        assert!(paths.iter().all(|p| p.is_file()));
        let start = std::time::Instant::now();
        drop(reply);
        eprintln!(
            "MEASURE withdraw count={count} elapsed_us={}",
            start.elapsed().as_micros()
        );
        assert!(
            paths
                .iter()
                .all(|p| !p.exists() && !p.parent().unwrap().exists())
        );
    }
}
