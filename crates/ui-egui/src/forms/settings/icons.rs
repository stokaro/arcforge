//! Explorer uses a per-user style shared by all Settings windows.
//! A write belongs to the workspace even after its Settings window closes.

use super::{key, row};
use crate::{ArchiveIconPicker, ArchiveIconStyle, ArchiveWorkspace};
use arcforge_form::{Control, Row};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::JoinHandle;

const STYLES: [ArchiveIconStyle; 2] =
    [ArchiveIconStyle::Documents, ArchiveIconStyle::ZippedFolders];
const STOPPED: &str = "Could not update the icons. Reopen Settings to try again.";
type Outcome = Result<Option<ArchiveIconStyle>, String>;
type Request = (u64, Option<ArchiveIconStyle>);
type Reply = (u64, u64, Outcome);

/// One serial worker while this Settings window is interested in icons.
/// The UI never waits for a registry call. On shutdown, close the channel
/// and finish any accepted write before the process exits.
struct Worker {
    requests: Sender<Request>,
    replies: Receiver<Reply>,
    thread: JoinHandle<()>,
}

impl Worker {
    fn start(picker: &'static ArchiveIconPicker) -> std::io::Result<Self> {
        let (requests, queue) = mpsc::channel::<Request>();
        let (send, replies) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("arcforge-archive-icons".into())
            .spawn(move || {
                while let Ok(first) = queue.recv() {
                    // Windows can deliver several choices before the next
                    // frame. Keep the last even if it matches the old value.
                    let (serial, choice) = queue.try_iter().last().unwrap_or(first);
                    let (revision, answer) = picker.run(choice);
                    if send.send((serial, revision, answer)).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            requests,
            replies,
            thread,
        })
    }
}

#[derive(Default)]
pub(in crate::forms) struct State {
    last: Option<Outcome>,
    revision: u64,
    serial: u64,
    worker: Option<Worker>,
    pending: bool,
    // Keep a slow commit visible in both the menu and its preview.
    writing: Option<ArchiveIconStyle>,
}

impl Drop for State {
    fn drop(&mut self) {
        if self.writing.is_some()
            && let Some(worker) = self.worker.take()
        {
            drop(worker.requests);
            let _ = worker.thread.join();
        }
    }
}

impl State {
    fn request(
        &mut self,
        picker: &'static ArchiveIconPicker,
        choice: Option<ArchiveIconStyle>,
        ctx: &egui::Context,
    ) {
        if self.worker.is_none() {
            self.worker = Worker::start(picker).ok();
        }
        self.serial = self.serial.wrapping_add(1);
        if self
            .worker
            .as_ref()
            .is_some_and(|worker| worker.requests.send((self.serial, choice)).is_ok())
        {
            self.pending = true;
            self.writing = choice;
            ctx.request_repaint();
        } else {
            self.last = Some(Err(STOPPED.into()));
            self.revision = picker.revision();
            self.pending = false;
            self.writing = None;
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(worker) = &self.worker else { return };
        while self.pending {
            match worker.replies.try_recv() {
                Ok((serial, revision, result)) => {
                    if serial != self.serial {
                        continue;
                    }
                    self.revision = revision;
                    self.last = Some(result);
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(32));
                    return;
                }
                Err(TryRecvError::Disconnected) => self.last = Some(Err(STOPPED.into())),
            }
            self.pending = false;
            self.writing = None;
        }
    }

    pub(in crate::forms) fn reopen(&mut self) {
        if self.writing.is_none() {
            *self = Self::default();
        }
    }

    /// Keep a failed write visible if the originating window is gone.
    pub(in crate::forms) fn after_close(&mut self, ctx: &egui::Context) -> Option<String> {
        self.worker.as_ref()?;
        let writing = self.writing.is_some();
        self.poll(ctx);
        if self.writing.is_some() {
            return None;
        }
        let result = if writing {
            self.last.take().and_then(Result::err)
        } else {
            None
        };
        *self = Self::default();
        result
    }

    pub(super) fn choose(
        &mut self,
        picker: &'static ArchiveIconPicker,
        index: usize,
        context: &egui::Context,
    ) {
        if matches!(self.last, Some(Ok(_)))
            && let Some(&choice) = STYLES.get(index)
        {
            self.request(picker, Some(choice), context);
        }
    }

    pub(super) fn row(
        &mut self,
        picker: &'static ArchiveIconPicker,
        context: &egui::Context,
    ) -> Row {
        self.poll(context);
        if !self.pending && (self.last.is_none() || self.revision != picker.revision()) {
            self.request(picker, None, context);
        }
        let (detail, control) = match &self.last {
            Some(Ok(current)) => {
                let mut options = vec!["Documents".into(), "Zipped folders".into()];
                let selected = match self.writing.or(*current) {
                    Some(ArchiveIconStyle::Documents) => 0,
                    Some(ArchiveIconStyle::ZippedFolders) => 1,
                    None => {
                        options.push("Mixed".into());
                        2
                    }
                };
                let detail = if self.pending {
                    "Changing icons…"
                } else {
                    "For archives that open in ArcForge. The default app stays the same."
                };
                (detail, Control::Choice { options, selected })
            }
            Some(Err(reason)) => (
                reason.as_str(),
                Control::Choice {
                    options: vec!["Unavailable".into()],
                    selected: 0,
                },
            ),
            None => (
                "Reading the installed icons…",
                Control::Choice {
                    options: vec!["Checking…".into()],
                    selected: 0,
                },
            ),
        };
        let mut item = row(key::EXPLORER_ICONS, "File Explorer icons", detail, control);
        let installed = matches!(self.last, Some(Ok(_)));
        item.icon_choices = Some(if installed { &STYLES } else { &[] });
        item.enabled = !self.pending && installed;
        item.keywords = &["Windows", "archive", "documents", "zipped folders"];
        item
    }
}

impl ArchiveWorkspace {
    pub(super) fn archive_icon_picker(&self) -> Option<&'static ArchiveIconPicker> {
        self.open_with.as_ref()?.provider.archive_icon_picker()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ArchiveIconStyle::{Documents, ZippedFolders};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    fn shown(state: &mut State, picker: &'static ArchiveIconPicker, ctx: &egui::Context) -> usize {
        let expires = Instant::now() + Duration::from_secs(5);
        loop {
            let item = state.row(picker, ctx);
            if item.enabled {
                let Control::Choice { selected, .. } = item.control else {
                    panic!()
                };
                return selected;
            }
            assert!(Instant::now() < expires, "{}", item.detail);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn another_window_refreshes_and_a_quick_second_choice_wins() {
        static FOLDERS: AtomicUsize = AtomicUsize::new(1);
        static PICKER: ArchiveIconPicker = ArchiveIconPicker::new(|request| {
            if let Some(style) = request {
                FOLDERS.store(usize::from(style == ZippedFolders), Ordering::SeqCst);
            }
            Ok(Some(if FOLDERS.load(Ordering::SeqCst) == 1 {
                ZippedFolders
            } else {
                Documents
            }))
        });
        let picker = &PICKER;
        let ctx = egui::Context::default();
        let mut a = State::default();
        let mut b = State::default();
        assert_eq!(shown(&mut a, picker, &ctx), 1);
        assert_eq!(shown(&mut b, picker, &ctx), 1);
        a.choose(picker, 0, &ctx);
        assert_eq!(shown(&mut a, picker, &ctx), 0);
        assert_eq!(shown(&mut b, picker, &ctx), 0);
        b.choose(picker, 1, &ctx);
        b.choose(picker, 0, &ctx);
        assert_eq!(shown(&mut b, picker, &ctx), 0);
        assert_eq!(FOLDERS.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn preview_keeps_the_latest_choice_until_the_installer_settings_catch_up() {
        static HOLD: std::sync::Mutex<()> = std::sync::Mutex::new(());
        static PICKER: ArchiveIconPicker = ArchiveIconPicker::new(|request| {
            if request.is_some() {
                let _guard = HOLD.lock().unwrap();
            }
            Ok(request)
        });
        let ctx = egui::Context::default();
        let mut state = State::default();
        assert_eq!(shown(&mut state, &PICKER, &ctx), 2); // Mixed
        for (changes, choice) in [(&[0][..], 0), (&[0, 1][..], 1)] {
            let hold = HOLD.lock().unwrap();
            for &index in changes {
                state.choose(&PICKER, index, &ctx);
            }
            let pending = state.row(&PICKER, &ctx);
            drop(hold);
            assert!(!pending.enabled);
            let Control::Choice { selected, .. } = pending.control else {
                panic!()
            };
            assert_eq!(selected, choice);
            assert_eq!(pending.icon_choices.unwrap()[selected], STYLES[choice]);
            assert_eq!(shown(&mut state, &PICKER, &ctx), choice);
        }
    }

    #[test]
    fn dropping_the_workspace_finishes_an_accepted_write() {
        static DONE: AtomicUsize = AtomicUsize::new(0);
        static PICKER: ArchiveIconPicker = ArchiveIconPicker::new(|request| {
            if request.is_some() {
                std::thread::sleep(Duration::from_millis(30));
                DONE.store(1, Ordering::SeqCst);
            }
            Ok(request.or(Some(ZippedFolders)))
        });
        let picker = &PICKER;
        let ctx = egui::Context::default();
        let mut state = State::default();
        assert_eq!(shown(&mut state, picker, &ctx), 1);
        state.choose(picker, 0, &ctx);
        drop(state);
        assert_eq!(DONE.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn closing_settings_keeps_late_errors_and_allows_another_attempt() {
        static PICKER: ArchiveIconPicker = ArchiveIconPicker::new(|request| {
            if request.is_some() {
                Err("The icons changed.".into())
            } else {
                Ok(Some(ZippedFolders))
            }
        });
        let ctx = egui::Context::default();
        let mut state = State::default();
        assert_eq!(shown(&mut state, &PICKER, &ctx), 1);
        state.choose(&PICKER, 0, &ctx);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(reason) = state.after_close(&ctx) {
                assert_eq!(reason, "The icons changed.");
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(shown(&mut state, &PICKER, &ctx), 1);
    }
}
