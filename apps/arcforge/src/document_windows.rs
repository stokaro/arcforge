//! The native archive windows of one desktop process.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::time::{Duration, Instant};

use arcforge_core::archive::source::FileKey;
#[cfg(target_os = "macos")]
use arcforge_core::settings::Settings;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
use arcforge_ui_egui::ArchiveFileAction;
use eframe::egui::{self, ViewportCommand, ViewportId};

use crate::open_requests::{OpenRequestRouter, SystemRequest};
use crate::{DesktopApp, configured_workspace, platform};

/// How long after its start a request can be the reason for the program to
/// run.
#[cfg(any(target_os = "macos", target_os = "linux"))]
const STARTING: Duration = Duration::from_secs(2);

/// StoreKit reads local transactions asynchronously. On a cold launch
/// this can outlast the interval for identifying a Finder service request.
/// Never wait for product prices or require a connection to open a file.
#[cfg(target_os = "macos")]
const LOCAL_PURCHASES_TIMEOUT: Duration = Duration::from_secs(10);

struct Child {
    // Inserting and removing a map entry moves the whole Child by value.
    // Keep the large workspace off those call frames, especially on Win32.
    window: Box<DesktopApp>,
    initially_active: bool,
    viewport_requested: bool,
    /// It has nothing to show yet: New Archive stands in front alone.
    #[cfg(target_os = "macos")]
    behind_new_archive: bool,
    pending_open: Option<PathBuf>,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    pending_file_actions: Vec<(PathBuf, ArchiveFileAction)>,
}

enum DocumentRequest {
    System(SystemRequest),
    InWindow {
        path: PathBuf,
        target: ViewportId,
    },
    /// Open the new version of a changed archive as a folder.
    #[cfg(target_os = "macos")]
    NewVersion(PathBuf),
}

impl DocumentRequest {
    fn paths(&self) -> &[PathBuf] {
        match self {
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::System(request) if request.intent == crate::open_requests::Intent::Compress => {
                &[]
            }
            Self::System(request) => &request.paths,
            Self::InWindow { path, .. } => std::slice::from_ref(path),
            #[cfg(target_os = "macos")]
            Self::NewVersion(path) => std::slice::from_ref(path),
        }
    }
}

/// The source paths are resolved together before reserving windows, so two
/// names for one archive in the same request cannot both open it for editing.
struct ResolvedRequests {
    requests: Vec<DocumentRequest>,
    keys: HashMap<PathBuf, Option<FileKey>>,
    /// The setting for archives that Finder opens, read with the requests,
    /// because any window can change it.
    #[cfg(target_os = "macos")]
    as_folders: bool,
}

struct Routing {
    incoming: Receiver<ResolvedRequests>,
    in_window: Vec<(ViewportId, PathBuf)>,
}

impl ResolvedRequests {
    fn resolve(requests: Vec<DocumentRequest>, paths: Vec<PathBuf>) -> Self {
        let mut keys = HashMap::new();
        for path in paths.into_iter().chain(
            requests
                .iter()
                .flat_map(|request| request.paths().iter().cloned()),
        ) {
            keys.entry(path)
                .or_insert_with_key(|path| FileKey::at_path(path).ok());
        }
        Self {
            requests,
            keys,
            #[cfg(target_os = "macos")]
            as_folders: false,
        }
    }

    fn same_source(&self, first: &Path, second: &Path) -> bool {
        first == second
            || self
                .keys
                .get(first)
                .and_then(Option::as_ref)
                .is_some_and(|key| self.keys.get(second).and_then(Option::as_ref) == Some(key))
    }
}

pub(crate) struct DocumentDesktop {
    root: DesktopApp,
    root_hidden: bool,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    started: Instant,
    last_focused: ViewportId,
    #[cfg(windows)]
    windows_focus: Option<ViewportId>,
    #[cfg(target_os = "linux")]
    desktop_activation: Option<(ViewportId, String)>,
    children: BTreeMap<ViewportId, Child>,
    #[cfg(target_os = "macos")]
    title_sources: HashMap<ViewportId, PathBuf>,
    next_child: u64,
    settings: Option<PathBuf>,
    source: OpenRequestRouter,
    queued: Vec<DocumentRequest>,
    resolving: Option<Routing>,
    /// The windows that are closing, and whether each has come back to ask.
    closing: BTreeMap<ViewportId, bool>,
    /// The window that came back for a menu command, and when.
    #[cfg(target_os = "macos")]
    raised: Option<(ViewportId, Instant)>,
    quitting: bool,
    /// A window that is gone has asked about the folders in Finder.
    #[cfg(target_os = "macos")]
    folders_agreed: bool,
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    wayland_targets: crate::wayland_drop::WaylandDropTargets,
}

/// Sort by file name, then by successive parents. Matching suffixes
/// are contiguous, so each path needs only its two neighbors. Include
/// just enough of each parent to distinguish it in the Window menu.
#[cfg(target_os = "macos")]
fn title_depths(sources: &HashMap<ViewportId, PathBuf>) -> HashMap<ViewportId, usize> {
    let mut paths: Vec<_> = sources.iter().collect();
    paths.sort_unstable_by(|(_, a), (_, b)| a.components().rev().cmp(b.components().rev()));
    let mut depths = HashMap::new();
    for pair in paths.windows(2) {
        let [(first, a), (second, b)] = [pair[0], pair[1]];
        let common = a
            .components()
            .rev()
            .zip(b.components().rev())
            .take_while(|(left, right)| left == right)
            .count();
        if common > 0 {
            for id in [*first, *second] {
                let depth = depths.entry(id).or_insert(0_usize);
                *depth = (*depth).max(common);
            }
        }
    }
    depths
}

impl DocumentDesktop {
    pub(crate) fn new(
        root: DesktopApp,
        settings: Option<PathBuf>,
        source: OpenRequestRouter,
        startup: SystemRequest,
    ) -> Self {
        let queued = (!startup.paths.is_empty())
            .then_some(DocumentRequest::System(startup))
            .into_iter()
            .collect();
        Self {
            root,
            root_hidden: false,
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            started: Instant::now(),
            last_focused: ViewportId::ROOT,
            #[cfg(windows)]
            windows_focus: None,
            #[cfg(target_os = "linux")]
            desktop_activation: None,
            children: BTreeMap::new(),
            #[cfg(target_os = "macos")]
            title_sources: HashMap::new(),
            next_child: 0,
            settings,
            source,
            queued,
            resolving: None,
            closing: BTreeMap::new(),
            #[cfg(target_os = "macos")]
            raised: None,
            quitting: false,
            #[cfg(target_os = "macos")]
            folders_agreed: false,
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            wayland_targets: Default::default(),
        }
    }

    #[cfg(target_os = "macos")]
    fn take_after_store(&mut self, ready: bool) -> Option<Vec<DocumentRequest>> {
        (ready || self.started.elapsed() >= LOCAL_PURCHASES_TIMEOUT)
            .then(|| std::mem::take(&mut self.queued))
    }

    fn route(&mut self, context: &egui::Context) {
        if let Some(resolving) = &self.resolving {
            match resolving.incoming.try_recv() {
                Ok(mut resolved) => {
                    self.resolving = None;
                    if self
                        .owned_paths()
                        .any(|path| !resolved.keys.contains_key(path))
                    {
                        resolved.requests.append(&mut self.queued);
                        self.queued = resolved.requests;
                    } else {
                        for request in std::mem::take(&mut resolved.requests) {
                            match request {
                                DocumentRequest::System(request) => {
                                    self.open_request(request, &resolved, context)
                                }
                                DocumentRequest::InWindow { path, target } => {
                                    self.open_in_window(path, target, &resolved, context)
                                }
                                #[cfg(target_os = "macos")]
                                DocumentRequest::NewVersion(path) => {
                                    let action = ArchiveFileAction::NewVersionAsFolder;
                                    self.also_as_folder(path, action, &resolved, context);
                                }
                            }
                        }
                    }
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    let stopped = self
                        .resolving
                        .take()
                        .expect("a routing worker disconnected");
                    self.fail_routing(stopped.in_window, "The archive routing worker stopped.");
                }
            }
        }
        // Let the transport keep its backpressure while a filesystem lookup
        // is pending or waiting to be restarted after a window change.
        if self.queued.is_empty() {
            self.queued
                .extend(self.source.take().into_iter().map(DocumentRequest::System));
        }
        if self.queued.is_empty() {
            return;
        }
        // A Finder open can arrive before StoreKit has read the on-device
        // transactions. Keep the queue intact and let the window draw. A
        // service failure must not block opening free formats indefinitely.
        #[cfg(target_os = "macos")]
        let Some(requests) = self.take_after_store(arcforge_store_macos::entitlements_ready())
        else {
            context.request_repaint_after(Duration::from_millis(50));
            return;
        };
        #[cfg(not(target_os = "macos"))]
        let requests = std::mem::take(&mut self.queued);
        let in_window = requests
            .iter()
            .filter_map(|request| {
                if let DocumentRequest::InWindow { path, target } = request {
                    Some((*target, path.clone()))
                } else {
                    None
                }
            })
            .collect();
        let paths = self.owned_paths().map(Path::to_path_buf).collect();
        let (send, receive) = mpsc::channel();
        let repaint = context.clone();
        #[cfg(target_os = "macos")]
        let settings = self.settings.clone();
        match std::thread::Builder::new()
            .name("archive window routing".into())
            .spawn(move || {
                #[allow(unused_mut, reason = "only macOS has the setting")]
                let mut resolved = ResolvedRequests::resolve(requests, paths);
                #[cfg(target_os = "macos")]
                {
                    resolved.as_folders = settings
                        .and_then(|path| Settings::load(&path).ok())
                        .is_some_and(|settings| settings.opens_archives_as_folders());
                }
                let _ = send.send(resolved);
                repaint.request_repaint_of(ViewportId::ROOT);
            }) {
            Ok(_) => {
                self.resolving = Some(Routing {
                    incoming: receive,
                    in_window,
                })
            }
            Err(error) => self.fail_routing(
                in_window,
                &format!("Could not start archive routing: {error}"),
            ),
        }
    }

    fn fail_routing(&mut self, requests: Vec<(ViewportId, PathBuf)>, reason: &str) {
        self.root.workspace.report_window_open_failure(reason);
        for (target, path) in requests {
            if let Some(workspace) = self.workspace_mut(target)
                && workspace.finish_window_open_request(&path)
            {
                workspace.report_window_open_failure(reason);
            }
        }
    }

    fn workspace_mut(&mut self, id: ViewportId) -> Option<&mut arcforge_ui_egui::ArchiveWorkspace> {
        if id == ViewportId::ROOT {
            Some(&mut self.root.workspace)
        } else {
            self.children
                .get_mut(&id)
                .map(|child| &mut child.window.workspace)
        }
    }

    fn owned_paths(&self) -> impl Iterator<Item = &Path> {
        self.root
            .workspace
            .archive_window_paths()
            .chain(self.children.values().flat_map(|child| {
                child
                    .pending_open
                    .as_deref()
                    .filter(|path| child.window.workspace.is_routing_window_open(path))
                    .into_iter()
                    .chain(child.window.workspace.archive_window_paths())
            }))
    }

    fn new_child(&mut self, path: Option<PathBuf>, context: &egui::Context) -> ViewportId {
        self.next_child += 1;
        let id = ViewportId::from_hash_of(("archive document", self.next_child));
        let mut window = Box::new(DesktopApp {
            workspace: configured_workspace(
                None,
                self.settings.as_deref(),
                context,
                false,
                #[cfg(target_os = "macos")]
                Some(&mut self.root.workspace),
            ),
            ..Default::default()
        });
        #[cfg(target_os = "macos")]
        window
            .workspace
            .share_preview_viewer_with(&self.root.workspace);
        if let Some(path) = path {
            window
                .workspace
                .open_files_from_system(vec![path], 0, context);
        }
        self.children.insert(
            id,
            Child {
                window,
                initially_active: false,
                viewport_requested: false,
                #[cfg(target_os = "macos")]
                behind_new_archive: false,
                pending_open: None,
                #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
                pending_file_actions: Vec::new(),
            },
        );
        context.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::RequestPaintWhileHidden);
        id
    }

    fn activate(&mut self, id: ViewportId, context: &egui::Context) {
        if id == ViewportId::ROOT && self.root_hidden {
            self.root_hidden = false;
            context.send_viewport_cmd_to(id, ViewportCommand::Visible(true));
        }
        if let Some(child) = self.children.get_mut(&id)
            && !child.viewport_requested
        {
            child.initially_active = true;
            return;
        }
        #[cfg(windows)]
        {
            // A minimized second window gets no pass that could restore it.
            context.send_viewport_cmd_to(id, ViewportCommand::Minimized(false));
            self.windows_focus = Some(id);
            context.request_repaint_of(id);
        }
        #[cfg(not(windows))]
        {
            context.send_viewport_cmd_to(id, ViewportCommand::Minimized(false));
            context.send_viewport_cmd_to(id, ViewportCommand::Focus);
        }
    }

    fn activate_from_open(
        &mut self,
        id: ViewportId,
        context: &egui::Context,
        #[cfg(target_os = "linux")] startup_token: Option<String>,
    ) {
        self.activate(id, context);
        #[cfg(target_os = "linux")]
        if let Some(token) = startup_token {
            self.desktop_activation = Some((id, token));
            context.request_repaint_of(id);
        }
    }

    fn advance_quit(&mut self, context: &egui::Context) {
        if !self.quitting || !self.closing.is_empty() {
            return;
        }
        let id = self
            .children
            .keys()
            .next()
            .copied()
            .unwrap_or(ViewportId::ROOT);
        // A window that is not seen comes to the front only when it has a
        // question to ask: see `answer_close_requests`.
        if sight(id, context) != Sight::Hidden {
            self.activate(id, context);
        }
        self.closing.insert(id, false);
        context.send_viewport_cmd_to(id, ViewportCommand::Close);
        context.request_repaint_of(id);
        context.request_repaint_of(ViewportId::ROOT);
    }

    fn stop_quitting(&mut self) {
        self.quitting = false;
        #[cfg(target_os = "macos")]
        {
            self.folders_agreed = false;
            arcforge_platform_macos::session_goes_on();
        }
    }

    /// Tell the windows that the session ends before they are asked to close:
    /// the system does not wait for their questions.
    fn note_session_end(&mut self) {
        let windows = self
            .children
            .values_mut()
            .map(|child| child.window.as_mut());
        let windows: Vec<_> = std::iter::once(&mut self.root).chain(windows).collect();
        let ending = windows
            .iter()
            .any(|window| window.native_shell.session_ends());
        for window in windows {
            window.workspace.set_session_ending(ending);
        }
    }

    /// The end of the program takes the folders in Finder away. Its last
    /// window asks first, and with Quit the first one that closes.
    #[cfg(target_os = "macos")]
    fn tell_quitting(&mut self, id: ViewportId) {
        let windows = self.children.len() + usize::from(!self.root_hidden);
        let quits = !self.folders_agreed && (self.quitting || windows == 1);
        if let Some(workspace) = self.workspace_mut(id) {
            workspace.set_quits_with_window(quits);
        }
    }

    fn finish_root_close(&mut self, context: &egui::Context) {
        let root = ViewportId::ROOT;
        if !self.closing.contains_key(&root) {
            return;
        }
        if self.children.is_empty() {
            // The workspace handles a new native event. If it held the
            // window for a modal result, finish that same request later.
            if !context.input(|input| input.viewport().close_requested())
                && !self.root.workspace.hold_window_close()
            {
                self.closing.remove(&root);
                context.send_viewport_cmd(ViewportCommand::Close);
            }
            return;
        }
        context.send_viewport_cmd(ViewportCommand::CancelClose);
        if !self.root.workspace.hold_window_close() {
            #[cfg(target_os = "macos")]
            {
                self.folders_agreed |= self.root.workspace.agreed_to_eject_folders();
            }
            self.root.workspace.save_layout(context);
            self.root.workspace.release_closed_document();
            self.closing.remove(&root);
            self.retire_root(context);
            self.advance_quit(context);
        }
    }

    /// Hide the first window for good. eframe needs it as long as another
    /// one is open.
    fn retire_root(&mut self, context: &egui::Context) {
        self.root_hidden = true;
        #[cfg(target_os = "macos")]
        {
            self.observe_window_title(ViewportId::ROOT, context);
            self.root.native_shell.forget_commands();
            if self.root.native_shell.shows_menus() {
                self.hand_over_menus();
            }
        }
        context.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Visible(false));
    }

    /// A save can finish in logic with a warning that has to stay visible.
    /// Clear its canceled close before checking whether the window is idle.
    fn forget_canceled_close(&mut self, id: ViewportId, context: &egui::Context) {
        if !self
            .workspace_mut(id)
            .is_some_and(|workspace| workspace.take_window_close_canceled())
        {
            return;
        }
        self.closing.remove(&id);
        self.stop_quitting();
        context.send_viewport_cmd_to(id, ViewportCommand::CancelClose);
        context.input_mut(|input| {
            if let Some(viewport) = input.raw.viewports.get_mut(&id) {
                viewport
                    .events
                    .retain(|event| *event != egui::ViewportEvent::Close);
            }
        });
    }

    /// Close an archive window that has nothing left to ask or to finish.
    fn remove_child(&mut self, id: ViewportId, context: &egui::Context) {
        let Some(mut child) = self.children.remove(&id) else {
            return;
        };
        child.window.workspace.save_layout(context);
        #[cfg(target_os = "macos")]
        {
            self.observe_window_title(id, context);
            self.folders_agreed |= child.window.workspace.agreed_to_eject_folders();
        }
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        self.wayland_targets.forget(id);
        self.closing.remove(&id);
        #[cfg(target_os = "macos")]
        {
            let menus = child.window.native_shell.shows_menus();
            // The shell gives the menu bar back to an older window.
            drop(child);
            if menus {
                self.hand_over_menus();
            }
        }
        if self.root_hidden && self.children.is_empty() {
            context.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
        } else {
            self.advance_quit(context);
        }
        context.request_repaint_of(ViewportId::ROOT);
    }

    /// Answer the close requests that `ui` may not see.
    ///
    /// eframe runs only `logic` while a window is minimized or covered, or
    /// while its repaint is late. A request to close the first window then
    /// ends the program, unless `logic` cancels it, and with the program end
    /// the unsaved changes of every window. The other windows get no call at
    /// all; the first one answers for them here.
    fn answer_close_requests(&mut self, context: &egui::Context) {
        let root = ViewportId::ROOT;
        for id in self.children.keys().copied().collect::<Vec<_>>() {
            if sight(id, context) == Sight::Seen || !self.is_closing(id, context) {
                continue;
            }
            let held = self
                .workspace_mut(id)
                .is_some_and(|workspace| workspace.hold_window_close());
            if held {
                self.show_question(id, context);
            } else {
                self.remove_child(id, context);
                // Only `ui` of the first window ends the native one.
                context.send_viewport_cmd_to(root, ViewportCommand::RequestPaintWhileHidden);
            }
        }
        if !self.is_closing(root, context) {
            return;
        }
        let held = self.root.workspace.hold_window_close();
        if close_requested(root, context) && (held || !self.children.is_empty()) {
            context.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        if sight(root, context) == Sight::Seen {
            // `ui` does the rest, in this pass or in the next one.
        } else if held {
            self.show_question(root, context);
        } else {
            self.finish_root_close(context);
        }
    }

    /// Note a new request to close the window. Whether it is closing.
    fn is_closing(&mut self, id: ViewportId, context: &egui::Context) -> bool {
        self.forget_canceled_close(id, context);
        if close_requested(id, context) {
            self.closing.insert(id, false);
        }
        let closing = self.closing.contains_key(&id);
        #[cfg(target_os = "macos")]
        if closing {
            self.tell_quitting(id);
        }
        closing
    }

    /// Bring a closing window back once it has something to ask. Until then
    /// it only ends its work and can stay where it is.
    fn show_question(&mut self, id: ViewportId, context: &egui::Context) {
        let asks = self
            .workspace_mut(id)
            .is_some_and(|workspace| workspace.close_needs_answer());
        if !asks || self.closing.insert(id, true) == Some(true) {
            return;
        }
        match sight(id, context) {
            Sight::Hidden => self.activate(id, context),
            // No program can bring its window back on Wayland. The task bar
            // or a notification can say that the window waits.
            Sight::Unknown if !has_focus(id, context) => context.send_viewport_cmd_to(
                id,
                ViewportCommand::RequestUserAttention(egui::UserAttentionType::Critical),
            ),
            Sight::Unknown | Sight::Seen => {}
        }
    }

    /// Let the windows that are in the Dock or covered do what the menu bar
    /// and their own Settings and Activity windows ask for. eframe runs no
    /// interface pass for them, and `ui` reads these requests.
    #[cfg(target_os = "macos")]
    fn serve_unseen_windows(&mut self, context: &egui::Context) {
        /// How long a window may take to come back from the Dock.
        const COMING_BACK: Duration = Duration::from_secs(2);
        for id in std::iter::once(ViewportId::ROOT)
            .filter(|_| !self.root_hidden)
            .chain(self.children.keys().copied())
            .collect::<Vec<_>>()
        {
            if sight(id, context) != Sight::Seen {
                self.observe_window_title(id, context);
            }
            let window = match self.children.get(&id) {
                Some(child) => &child.window,
                None => &self.root,
            };
            let waiting = window.native_shell.waiting_commands();
            // `logic` serves the forms of the first window.
            let forms = id != ViewportId::ROOT && !window.form_windows.is_empty();
            let raised = self.raised.filter(|(raised, _)| *raised == id);
            if sight(id, context) != Sight::Hidden || (waiting.is_none() && !forms) {
                if raised.is_some() {
                    self.raised = None;
                }
                continue;
            }
            if waiting == Some(true) {
                if raised.is_none() {
                    self.raised = Some((id, Instant::now()));
                    self.activate(id, context);
                }
                // Another program can keep its window over this one. The
                // command runs anyway then.
                if raised.is_none_or(|(_, since)| since.elapsed() < COMING_BACK) {
                    context.request_repaint_after(Duration::from_millis(100));
                    continue;
                }
            }
            context.send_viewport_cmd_to(id, ViewportCommand::RequestPaintWhileHidden);
        }
    }

    /// Show the archive windows that wait behind New Archive once they have
    /// something to show, and close them when it was canceled.
    #[cfg(target_os = "macos")]
    fn settle_new_archives(&mut self, context: &egui::Context) {
        let waiting = |(id, child): (&ViewportId, &Child)| {
            (child.behind_new_archive && !child.window.workspace.new_archive_window_open())
                .then_some(*id)
        };
        for id in self.children.iter().filter_map(waiting).collect::<Vec<_>>() {
            let Some(child) = self.children.get_mut(&id) else {
                continue;
            };
            if child.window.workspace.has_nothing_to_show() {
                self.remove_child(id, context);
            } else {
                child.behind_new_archive = false;
                context.send_viewport_cmd_to(id, ViewportCommand::Visible(true));
                context.send_viewport_cmd_to(id, ViewportCommand::Focus);
                // The first window registers the others.
                context.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
            }
        }
    }

    /// The menu bar belongs to an archive window that is there.
    #[cfg(target_os = "macos")]
    fn shows_menus(&self) -> bool {
        !self.root_hidden && self.root.native_shell.shows_menus()
            || self
                .children
                .values()
                .any(|child| child.window.native_shell.shows_menus())
    }

    /// Give the menu bar to another archive window, when it still belongs to
    /// one that closes. It follows the key window, and no window becomes key
    /// when the others are in the Dock.
    #[cfg(target_os = "macos")]
    fn hand_over_menus(&self) {
        let children = self.children.get(&self.last_focused);
        let _ = children
            .into_iter()
            .chain(self.children.values())
            .map(|child| child.window.as_ref())
            .chain((!self.root_hidden).then_some(&self.root))
            .any(|window| window.native_shell.show_menus());
    }

    /// Recompute matching names only on open, replacement or close. The
    /// native Window menu also lists minimized documents. Ask them to
    /// refresh their titles without activating or restoring them.
    #[cfg(target_os = "macos")]
    fn observe_window_title(&mut self, id: ViewportId, context: &egui::Context) {
        let current = if id == ViewportId::ROOT {
            (!self.root_hidden).then_some(&self.root)
        } else {
            self.children.get(&id).map(|child| child.window.as_ref())
        };
        let path = current.and_then(|window| window.workspace.macos_title_source());
        if self.title_sources.get(&id).map(PathBuf::as_path) == path {
            return;
        }
        if let Some(path) = path {
            self.title_sources.insert(id, path.to_owned());
        } else {
            self.title_sources.remove(&id);
        }
        let depths = title_depths(&self.title_sources);
        let root = std::iter::once((ViewportId::ROOT, &mut self.root));
        let children = self
            .children
            .iter_mut()
            .map(|(&id, child)| (id, child.window.as_mut()));
        for (window_id, window) in root.chain(children) {
            let depth = depths.get(&window_id).copied().unwrap_or_default();
            if window.workspace.set_macos_title_depth(depth) {
                context.send_viewport_cmd_to(window_id, ViewportCommand::RequestPaintWhileHidden);
                context.request_repaint_of(window_id);
            }
        }
    }

    fn observe_window_requests(&mut self, id: ViewportId, context: &egui::Context) {
        #[cfg(target_os = "macos")]
        self.observe_window_title(id, context);
        let window = if id == ViewportId::ROOT {
            &mut self.root
        } else if let Some(child) = self.children.get_mut(&id) {
            &mut child.window
        } else {
            return;
        };
        let canceled = window.workspace.take_window_close_canceled();
        let quit = window.workspace.take_quit_request();
        let new = window.workspace.take_new_window_request();
        if let Some(path) = window.workspace.take_window_open_request() {
            self.queued
                .push(DocumentRequest::InWindow { path, target: id });
            context.request_repaint_of(ViewportId::ROOT);
        }
        #[cfg(target_os = "macos")]
        if let Some(path) = window.workspace.take_folder_request() {
            self.queued.push(DocumentRequest::NewVersion(path));
            context.request_repaint_of(ViewportId::ROOT);
        }
        if canceled {
            self.closing.remove(&id);
            self.stop_quitting();
        }
        if quit {
            self.quitting = true;
            self.advance_quit(context);
        } else if new && !self.quitting {
            let new = self.new_child(None, context);
            self.activate(new, context);
            context.request_repaint_of(ViewportId::ROOT);
        }
    }

    fn window_holding(
        &self,
        path: &Path,
        resolved: &ResolvedRequests,
    ) -> Option<(ViewportId, &DesktopApp)> {
        let matches = |window: &DesktopApp| {
            window
                .workspace
                .archive_window_paths()
                .any(|other| resolved.same_source(path, other))
        };
        if matches(&self.root) {
            return Some((ViewportId::ROOT, &self.root));
        }
        self.children
            .iter()
            .find(|(_, child)| {
                child.pending_open.as_deref().is_some_and(|other| {
                    child.window.workspace.is_routing_window_open(other)
                        && resolved.same_source(path, other)
                }) || matches(&child.window)
            })
            .map(|(&id, child)| (id, child.window.as_ref()))
    }

    fn open_in_window(
        &mut self,
        path: PathBuf,
        target: ViewportId,
        resolved: &ResolvedRequests,
        context: &egui::Context,
    ) {
        if let Some((id, _)) = self.window_holding(&path, resolved) {
            if let Some(workspace) = self.workspace_mut(target)
                && workspace.finish_window_open_request(&path)
            {
                if id != target {
                    workspace.keep_recovery_for_other_archive_window(&path);
                }
                self.activate(id, context);
            }
            return;
        }
        if target == ViewportId::ROOT && !self.root_hidden {
            self.root.workspace.open_window_request(path, context);
        } else if let Some(child) = self.children.get_mut(&target)
            && child.window.workspace.is_routing_window_open(&path)
        {
            child.pending_open = Some(path);
            context.request_repaint_of(target);
        }
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    fn compress_request(&mut self, request: SystemRequest, context: &egui::Context) {
        let root_is_free = !self.root_hidden
            && self.root.workspace.archive_window_paths().next().is_none()
            && self.root.workspace.toolbar_state().can_open;
        // Finder started the program only for this. The user has not asked
        // for an empty archive window.
        #[cfg(target_os = "macos")]
        let root_is_free = if root_is_free && self.started.elapsed() < STARTING {
            self.retire_root(context);
            false
        } else {
            root_is_free
        };
        let id = if root_is_free {
            self.root
                .workspace
                .new_archive_from_files(request.paths, context);
            #[cfg(target_os = "linux")]
            if self.started.elapsed() < STARTING {
                self.root.workspace.let_new_archive_stand_alone();
            }
            ViewportId::ROOT
        } else {
            let id = self.new_child(None, context);
            if let Some(child) = self.children.get_mut(&id) {
                child
                    .window
                    .workspace
                    .new_archive_from_files(request.paths, context);
                #[cfg(target_os = "linux")]
                child.window.workspace.let_new_archive_stand_alone();
                #[cfg(target_os = "macos")]
                {
                    child.behind_new_archive = child.window.workspace.new_archive_window_open();
                }
            }
            id
        };
        if request.activated {
            self.activate_from_open(
                id,
                context,
                #[cfg(target_os = "linux")]
                request.startup_token,
            );
        }
        context.request_repaint_of(ViewportId::ROOT);
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    fn archive_action_request(
        &mut self,
        mut request: SystemRequest,
        action: ArchiveFileAction,
        resolved: &ResolvedRequests,
        context: &egui::Context,
    ) {
        let Some(path) = request.paths.pop() else {
            return;
        };
        let existing = self.window_holding(&path, resolved).map(|(id, window)| {
            let owned = window
                .workspace
                .archive_window_paths()
                .find(|other| resolved.same_source(&path, other))
                .or_else(|| {
                    self.children
                        .get(&id)
                        .and_then(|child| child.pending_open.as_deref())
                        .filter(|other| {
                            window.workspace.is_routing_window_open(other)
                                && resolved.same_source(&path, other)
                        })
                })
                .unwrap_or(&path);
            (id, owned.to_path_buf())
        });
        let id = match existing {
            Some((ViewportId::ROOT, owned)) => {
                self.root
                    .workspace
                    .file_manager_action_on_owned_archive(&owned, action, context);
                ViewportId::ROOT
            }
            Some((id, owned)) => {
                if let Some(child) = self.children.get_mut(&id) {
                    // Dispatch in the child's viewport so its native chooser
                    // belongs to the archive. The workspace handles busy requests.
                    child.pending_file_actions.push((owned, action));
                }
                id
            }
            None if !self.root_hidden
                && self.root.workspace.archive_window_paths().next().is_none()
                && self.root.workspace.toolbar_state().can_open =>
            {
                self.root
                    .workspace
                    .open_for_file_manager(path, action, context);
                ViewportId::ROOT
            }
            None => {
                let id = self.new_child(None, context);
                if let Some(child) = self.children.get_mut(&id) {
                    child
                        .window
                        .workspace
                        .open_for_file_manager(path, action, context);
                }
                id
            }
        };
        if request.activated {
            self.activate_from_open(
                id,
                context,
                #[cfg(target_os = "linux")]
                request.startup_token,
            );
        }
        context.request_repaint_of(ViewportId::ROOT);
    }

    /// Finder comes forward with the folder, so the window stays behind it.
    #[cfg(target_os = "macos")]
    fn also_as_folder(
        &mut self,
        path: PathBuf,
        action: ArchiveFileAction,
        resolved: &ResolvedRequests,
        context: &egui::Context,
    ) {
        let request = SystemRequest {
            paths: vec![path],
            activated: true,
            ..Default::default()
        };
        self.archive_action_request(request, action, resolved, context);
    }

    fn open_request(
        &mut self,
        request: SystemRequest,
        resolved: &ResolvedRequests,
        context: &egui::Context,
    ) {
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        let request = {
            use crate::open_requests::Intent;
            match request.intent {
                intent if intent != Intent::OpenArchives && request.unresolved != 0 => {
                    // Report the missing selection through the existing open error.
                    SystemRequest {
                        paths: Vec::new(),
                        ..request
                    }
                }
                Intent::Compress => {
                    self.compress_request(request, context);
                    return;
                }
                Intent::Extract | Intent::Test => {
                    let action = if request.intent == Intent::Extract {
                        ArchiveFileAction::Extract
                    } else {
                        ArchiveFileAction::Test
                    };
                    self.archive_action_request(request, action, resolved, context);
                    return;
                }
                #[cfg(any(windows, target_os = "linux"))]
                Intent::OpenAsFolder => {
                    self.archive_action_request(
                        request,
                        ArchiveFileAction::OpenAsFolder,
                        resolved,
                        context,
                    );
                    return;
                }
                Intent::OpenArchives => request,
            }
        };
        if request.paths.is_empty() && request.unresolved == 0 {
            if request.activated {
                let id = if self.children.contains_key(&self.last_focused) {
                    self.last_focused
                } else if self.root_hidden {
                    self.children
                        .keys()
                        .next()
                        .copied()
                        .unwrap_or(ViewportId::ROOT)
                } else {
                    ViewportId::ROOT
                };
                self.activate_from_open(
                    id,
                    context,
                    #[cfg(target_os = "linux")]
                    request.startup_token,
                );
            }
            return;
        }
        let mut activated = None;
        for path in request.paths {
            // An open in the background shows nothing in front.
            #[cfg(target_os = "macos")]
            if resolved.as_folders && request.activated {
                let action = ArchiveFileAction::AlsoAsFolder;
                self.also_as_folder(path, action, resolved, context);
                continue;
            }
            let id = if let Some((id, _)) = self.window_holding(&path, resolved) {
                id
            } else if (!self.root_hidden || request.activated)
                && self.root.workspace.archive_window_paths().next().is_none()
                && self.root.workspace.toolbar_state().can_open
            {
                self.root
                    .workspace
                    .open_files_from_system(vec![path], 0, context);
                ViewportId::ROOT
            } else {
                self.new_child(Some(path), context)
            };
            if request.activated {
                activated = Some(id);
            }
        }
        if request.unresolved > 0 {
            if request.activated && activated.is_none() {
                activated = Some(ViewportId::ROOT);
            }
            self.root
                .workspace
                .open_files_from_system(Vec::new(), request.unresolved, context);
        }
        if let Some(id) = activated {
            self.activate_from_open(
                id,
                context,
                #[cfg(target_os = "linux")]
                request.startup_token,
            );
        }
        context.request_repaint_of(ViewportId::ROOT);
    }

    fn show_children(&mut self, context: &egui::Context) {
        #[cfg(target_os = "macos")]
        let application_hidden = arcforge_platform_macos::application_is_hidden();
        for (&id, child) in &mut self.children {
            // Ordering a newly created window front unhides the whole app,
            // even with Winit's inactive creation flag. Keep existing
            // viewports registered while AppKit hides their native windows.
            #[cfg(target_os = "macos")]
            if application_hidden && !child.viewport_requested {
                continue;
            }
            // Eframe recreates an existing native window when the builder's
            // activation flag changes. Later requests use a focus command.
            child.viewport_requested = true;
            let window = platform::native_options(None)
                .viewport
                .with_title("ArcForge")
                .with_active(child.initially_active);
            #[cfg(target_os = "macos")]
            let window = window.with_visible(!child.behind_new_archive);
            context.show_viewport_deferred(id, window, |_, _| {});
        }
    }
}

/// Whether the user can see a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sight {
    Seen,
    /// Minimized or covered.
    Hidden,
    /// Wayland does not tell.
    Unknown,
}

fn sight(id: ViewportId, context: &egui::Context) -> Sight {
    context.input(|input| match input.raw.viewports.get(&id) {
        Some(info) if info.visible() == Some(false) => Sight::Hidden,
        Some(info) if info.minimized.is_none() => Sight::Unknown,
        _ => Sight::Seen,
    })
}

fn close_requested(id: ViewportId, context: &egui::Context) -> bool {
    context.input(|input| {
        let window = input.raw.viewports.get(&id);
        window.is_some_and(egui::ViewportInfo::close_requested)
    })
}

fn has_focus(id: ViewportId, context: &egui::Context) -> bool {
    context.input(|input| {
        let window = input.raw.viewports.get(&id);
        window.is_some_and(|info| info.focused == Some(true))
    })
}

impl eframe::App for DocumentDesktop {
    fn uses_app_callbacks(&self, id: ViewportId) -> bool {
        self.children.contains_key(&id)
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        self.root.clear_color(visuals)
    }

    fn raw_input_hook(&mut self, context: &egui::Context, input: &mut egui::RawInput) {
        if let Some(child) = self.children.get_mut(&input.viewport_id) {
            child.window.raw_input_hook(context, input);
        } else {
            self.root.raw_input_hook(context, input);
        }
    }

    fn logic(&mut self, context: &egui::Context, frame: &mut eframe::Frame) {
        self.note_session_end();
        #[cfg(windows)]
        if self.windows_focus == Some(context.viewport_id()) {
            self.windows_focus = None;
            arcforge_platform_windows::desktop_open::focus_document(&*frame);
        }
        if context.input(|input| input.viewport().focused == Some(true)) {
            self.last_focused = context.viewport_id();
        }
        if context.viewport_id() == ViewportId::ROOT {
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            self.wayland_targets
                .associate(frame, context, &self.root.wayland_drops);
            self.route(context);
            // While the Finder request waits for StoreKit or file identities,
            // a recovery sheet would make the empty window unavailable. The
            // router would put the archive in a new window above the sheet.
            #[cfg(target_os = "macos")]
            self.root
                .workspace
                .set_open_routing_pending(self.resolving.is_some() || !self.queued.is_empty());
        }
        // A routed file-manager action may start a picker in the same frame.
        // Consume its activation before the owning workspace runs its logic.
        #[cfg(target_os = "linux")]
        if let Some(window) = frame.winit_window()
            && let Some((_, token)) = self
                .desktop_activation
                .take_if(|focus| focus.0 == context.viewport_id())
        {
            use raw_window_handle::HasWindowHandle;
            use winit::platform::startup_notify::WindowExtStartupNotify;
            use winit::window::ActivationToken;

            if let Ok(handle) = window.window_handle() {
                arcforge_platform_linux::focus_x11_from_startup_id(handle.as_raw(), &token);
            }
            let _ = window.apply_activation_token(ActivationToken::from_raw(token));
        }
        if context.viewport_id() == ViewportId::ROOT {
            self.root.logic(context, frame);
            // Nothing else runs for a second window that nobody sees.
            for (&id, child) in &mut self.children {
                if sight(id, context) != Sight::Seen {
                    child.window.finish_work_unseen(context, frame);
                }
            }
            self.answer_close_requests(context);
            #[cfg(target_os = "macos")]
            {
                self.settle_new_archives(context);
                self.serve_unseen_windows(context);
            }
            #[cfg(target_os = "macos")]
            if self
                .children
                .values()
                .any(|child| !child.viewport_requested)
            {
                if arcforge_platform_macos::application_is_hidden() {
                    // Finish any opens offscreen, with no native window to
                    // unhide the application or present a question yet.
                    for child in self
                        .children
                        .values_mut()
                        .filter(|child| !child.viewport_requested)
                    {
                        child.window.workspace.poll_background(context);
                    }
                } else {
                    // The root may itself be retired. Run its UI pass so it
                    // can register new windows after AppKit's unhide event.
                    context.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
                }
            }
            // Some existing workers wake the root; let the owning window
            // consume its own result in its next full UI pass.
            for id in self.children.keys().copied() {
                context.request_repaint_of(id);
            }
            return;
        }
        #[cfg(target_os = "macos")]
        let shows_menus = self.shows_menus();
        if let Some(child) = self.children.get_mut(&context.viewport_id()) {
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            self.wayland_targets
                .associate(frame, context, &child.window.wayland_drops);
            if let Some(path) = child.pending_open.take() {
                child.window.workspace.open_window_request(path, context);
            }
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            for (path, action) in std::mem::take(&mut child.pending_file_actions) {
                child
                    .window
                    .workspace
                    .file_manager_action_on_owned_archive(&path, action, context);
            }
            child.window.logic(context, frame);
            #[cfg(target_os = "macos")]
            if child.behind_new_archive {
                if child.window.workspace.new_archive_window_open() {
                    // The menu bar follows the archive windows, and none of
                    // them is on screen.
                    if !shows_menus {
                        child.window.native_shell.show_menus();
                    }
                } else {
                    context.request_repaint_of(ViewportId::ROOT);
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let context = ui.ctx().clone();
        let id = context.viewport_id();
        self.forget_canceled_close(id, &context);
        #[cfg(target_os = "macos")]
        self.tell_quitting(id);
        let native_close = ui.input(|input| input.viewport().close_requested());
        // `logic` has hidden the first window if it answered this request.
        if native_close && !(id == ViewportId::ROOT && self.root_hidden) {
            self.closing.entry(id).or_insert(false);
        }
        if id == ViewportId::ROOT {
            self.finish_root_close(&context);
            if !self.root_hidden {
                self.root.ui(ui, frame);
            }
            self.observe_window_requests(id, &context);
            self.show_children(&context);
            return;
        }
        if let Some(child) = self.children.get_mut(&id) {
            if self.closing.contains_key(&id) && !child.window.workspace.hold_window_close() {
                self.remove_child(id, &context);
            } else {
                child.window.ui(ui, frame);
                // Nothing brings the next pass of a window that is not seen.
                #[cfg(target_os = "macos")]
                if sight(id, &context) == Sight::Hidden {
                    child.window.serve_forms(&context, frame);
                }
                self.observe_window_requests(id, &context);
            }
        }
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        #[cfg(all(windows, feature = "winui"))]
        arcforge_platform_windows::winui::end_surfaces();
        for child in self.children.values_mut() {
            child
                .window
                .workspace
                .save_layout(&egui::Context::default());
        }
        self.root.on_exit(gl);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn a_matching_parent_needs_only_one_more_part_of_the_path() {
        let sources = [
            "/Outer/A/Photos/Trip.zip",
            "/Outer/B/Photos/Trip.zip",
            "/Other/Drawings/Trip.zip",
            "/Other/Photos/Notes.zip",
        ];
        let ids = sources.map(ViewportId::from_hash_of);
        let names = ids.into_iter().zip(sources.map(PathBuf::from)).collect();
        let depths = title_depths(&names);
        assert_eq!(
            ids.map(|id| depths.get(&id).copied().unwrap_or_default()),
            [2, 2, 1, 0]
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_cold_finder_open_keeps_its_place_until_local_purchases_are_known() {
        let path = PathBuf::from("Field notes.7z");
        let mut desktop = DocumentDesktop::new(
            DesktopApp::default(),
            None,
            OpenRequestRouter::default(),
            SystemRequest {
                paths: vec![path.clone()],
                ..SystemRequest::default()
            },
        );
        desktop.started = Instant::now() - Duration::from_secs(3);
        assert!(desktop.take_after_store(false).is_none());
        let requests = desktop.take_after_store(true).unwrap();
        assert!(matches!(
            &requests[..],
            [DocumentRequest::System(request)] if request.paths == [path]
        ));
        assert!(desktop.queued.is_empty());
        // A broken StoreKit service cannot strand even a free archive.
        desktop.queued = requests;
        desktop.started = Instant::now() - Duration::from_secs(11);
        assert_eq!(desktop.take_after_store(false).unwrap().len(), 1);
        assert!(desktop.queued.is_empty());
    }

    #[test]
    fn a_deferred_close_resumes_for_the_last_archive_window() {
        let mut desktop = DocumentDesktop::new(
            DesktopApp::default(),
            None,
            OpenRequestRouter::default(),
            SystemRequest::default(),
        );
        let context = egui::Context::default();
        // The previous frame intercepted Close while a native question was
        // up. The next frame has no Close event and the workspace is ready.
        desktop.closing.insert(ViewportId::ROOT, false);
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            desktop.finish_root_close(ui.ctx());
        });
        output.textures_delta.clear();
        assert!(
            output.viewport_output[&ViewportId::ROOT]
                .commands
                .contains(&ViewportCommand::Close)
        );
        assert!(desktop.closing.is_empty());
        assert!(!desktop.root_hidden);
    }

    /// ArcForge Unpacker cannot change an archive.
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    mod minimized {
        use super::*;

        /// An archive window with a staged change, in an application whose
        /// windows are all minimized.
        struct Minimized {
            desktop: DocumentDesktop,
            context: egui::Context,
            folder: PathBuf,
        }

        impl Minimized {
            /// The change is in the first window, or in a second one.
            fn new(name: &str, second: bool) -> Self {
                let folder =
                    std::env::temp_dir().join(format!("arcforge-{name}-{}", std::process::id()));
                std::fs::create_dir_all(&folder).unwrap();
                let archive = folder.join("notes.zip");
                // An empty ZIP archive.
                std::fs::write(&archive, [b"PK\x05\x06".as_slice(), &[0; 18]].concat()).unwrap();
                let mut desktop = DocumentDesktop::new(
                    DesktopApp::default(),
                    None,
                    OpenRequestRouter::default(),
                    SystemRequest::default(),
                );
                let context = egui::Context::default();
                let id = if second {
                    desktop.new_child(None, &context)
                } else {
                    ViewportId::ROOT
                };
                let workspace = desktop.workspace_mut(id).unwrap();
                workspace.open_files_from_system(vec![archive], 0, &context);
                Self::wait(workspace, &context, |state| state.can_new_folder);
                workspace.dispatch_command(arcforge_ui_egui::WorkspaceCommand::NewFolder, &context);
                Self::wait(workspace, &context, |state| state.dirty);
                Self {
                    desktop,
                    context,
                    folder,
                }
            }

            fn wait(
                workspace: &mut arcforge_ui_egui::ArchiveWorkspace,
                context: &egui::Context,
                ready: impl Fn(&arcforge_ui_egui::ToolbarState) -> bool,
            ) {
                for _ in 0..500 {
                    workspace.poll_background(context);
                    if ready(&workspace.toolbar_state()) {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                panic!("the archive did not get ready");
            }

            /// Close a window as eframe does when it cannot paint any.
            fn close(&mut self, id: ViewportId) -> Vec<(ViewportId, ViewportCommand)> {
                self.pass(Some(id), Some(true))
            }

            /// What eframe runs for a window that it cannot paint, and what
            /// ArcForge asked of its windows then.
            fn pass(
                &mut self,
                close: Option<ViewportId>,
                minimized: Option<bool>,
            ) -> Vec<(ViewportId, ViewportCommand)> {
                let mut input = egui::RawInput::default();
                for window in
                    std::iter::once(ViewportId::ROOT).chain(self.desktop.children.keys().copied())
                {
                    let info = input.viewports.entry(window).or_default();
                    info.minimized = minimized;
                    if Some(window) == close {
                        info.events.push(egui::ViewportEvent::Close);
                    }
                }
                let mut frame = eframe::Frame::_new_kittest();
                let output = self.context.run_logic(&input, |context| {
                    eframe::App::logic(&mut self.desktop, context, &mut frame);
                });
                output
                    .viewport_commands
                    .into_iter()
                    .flat_map(|(id, commands)| {
                        commands.into_iter().map(move |command| (id, command))
                    })
                    .collect()
            }
        }

        impl Drop for Minimized {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.folder);
            }
        }

        #[test]
        fn a_minimized_window_with_changes_asks_before_it_closes() {
            let mut windows = Minimized::new("minimized-close", false);
            let commands = windows.close(ViewportId::ROOT);
            assert!(
                commands.contains(&(ViewportId::ROOT, ViewportCommand::CancelClose)),
                "eframe ends the program unless the logic cancels: {commands:?}"
            );
            assert!(
                commands.contains(&(ViewportId::ROOT, ViewportCommand::Minimized(false))),
                "the question needs its window: {commands:?}"
            );
        }

        #[test]
        fn a_minimized_window_without_changes_closes_at_once() {
            let mut windows = Minimized::new("minimized-idle", false);
            windows
                .desktop
                .root
                .workspace
                .dispatch_command(arcforge_ui_egui::WorkspaceCommand::Undo, &windows.context);
            Minimized::wait(
                &mut windows.desktop.root.workspace,
                &windows.context,
                |state| !state.dirty,
            );
            let commands = windows.close(ViewportId::ROOT);
            assert!(
                commands.is_empty(),
                "nothing keeps the window: {commands:?}"
            );
        }

        /// A second window that has just started to open the archive.
        fn opening(windows: &mut Minimized) -> ViewportId {
            let archive = windows.folder.join("notes.zip");
            let copy = windows.folder.join("copy.zip");
            std::fs::copy(archive, &copy).unwrap();
            let id = windows.desktop.new_child(Some(copy), &windows.context);
            let child = windows.desktop.children.get_mut(&id).unwrap();
            child.viewport_requested = true;
            id
        }

        #[test]
        fn a_minimized_second_window_finishes_its_work() {
            let mut windows = Minimized::new("minimized-work", false);
            let id = opening(&mut windows);
            for _ in 0..500 {
                windows.pass(None, Some(true));
                let workspace = &windows.desktop.children[&id].window.workspace;
                if workspace.toolbar_state().can_new_folder {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("the archive did not open while the window was minimized");
        }

        #[test]
        fn a_minimized_window_that_only_ends_its_work_stays_minimized() {
            let mut windows = Minimized::new("minimized-ending", true);
            let (&dirty, _) = windows.desktop.children.iter().next().unwrap();
            let clean = windows.desktop.new_child(None, &windows.context);
            for id in [dirty, clean] {
                windows
                    .desktop
                    .children
                    .get_mut(&id)
                    .unwrap()
                    .viewport_requested = true;
            }
            windows.close(dirty);
            let context = windows.context.clone();
            let mut input = egui::RawInput::default();
            input.viewports.entry(clean).or_default().minimized = Some(true);
            let output = context.run_logic(&input, |context| {
                windows.desktop.show_question(clean, context);
            });
            assert!(
                output
                    .viewport_commands
                    .get(&clean)
                    .is_none_or(Vec::is_empty)
            );
            // The question of the other window brings it back once.
            assert_eq!(windows.desktop.closing.get(&dirty), Some(&true));
            assert!(windows.pass(None, Some(true)).is_empty());
        }

        #[test]
        fn a_window_that_cannot_come_back_asks_for_attention_once() {
            let mut windows = Minimized::new("minimized-wayland", false);
            // Wayland does not say whether a window is minimized.
            let commands = windows.pass(Some(ViewportId::ROOT), None);
            let attention =
                ViewportCommand::RequestUserAttention(egui::UserAttentionType::Critical);
            assert!(
                commands.contains(&(ViewportId::ROOT, ViewportCommand::CancelClose)),
                "{commands:?}"
            );
            assert!(
                commands.contains(&(ViewportId::ROOT, attention)),
                "{commands:?}"
            );
            assert_eq!(windows.pass(None, None), []);
        }

        #[cfg(target_os = "macos")]
        #[test]
        fn the_window_menu_distinguishes_matching_archive_names_until_one_closes() {
            let mut windows = Minimized::new("matching-mac-titles", false);
            let desktop = &mut windows.desktop;
            let context = &windows.context;
            let root = ViewportId::ROOT;
            desktop.observe_window_requests(root, context);
            assert_eq!(desktop.root.workspace.toolbar_state().title, "notes.zip");
            let second = windows.folder.join("Sketches");
            std::fs::create_dir(&second).unwrap();
            let copy = second.join("notes.zip");
            std::fs::copy(windows.folder.join("notes.zip"), &copy).unwrap();
            let id = desktop.new_child(Some(copy), context);
            Minimized::wait(desktop.workspace_mut(id).unwrap(), context, |state| {
                state.title.starts_with("notes.zip")
            });
            desktop.observe_window_requests(id, context);
            let first = desktop.root.workspace.toolbar_state();
            let other = desktop.workspace_mut(id).unwrap().toolbar_state();
            assert_ne!(first.title, other.title);
            assert!(first.title.contains("matching-mac-titles"));
            assert!(other.title.contains("Sketches"));
            assert!(first.dirty && !other.dirty);
            desktop.remove_child(id, context);
            let remaining = desktop.root.workspace.toolbar_state();
            assert_eq!(remaining.title, "notes.zip");
            assert!(remaining.dirty);
        }

        #[test]
        fn the_first_window_closes_without_ending_another_one_when_all_are_minimized() {
            let mut windows = Minimized::new("minimized-first", true);
            let commands = windows.close(ViewportId::ROOT);
            let root = |command| (ViewportId::ROOT, command);
            assert!(commands.contains(&root(ViewportCommand::CancelClose)));
            assert!(commands.contains(&root(ViewportCommand::Visible(false))));
            assert_eq!(windows.desktop.children.len(), 1);
        }

        #[test]
        fn a_minimized_second_window_asks_or_closes_as_the_first_one_does() {
            let mut windows = Minimized::new("minimized-second", true);
            let (&id, child) = windows.desktop.children.iter_mut().next().unwrap();
            child.viewport_requested = true;
            let commands = windows.close(id);
            assert!(
                commands.contains(&(id, ViewportCommand::Minimized(false))),
                "the question needs its window: {commands:?}"
            );
            assert_eq!(windows.desktop.children.len(), 1);

            let idle = windows.desktop.new_child(None, &windows.context);
            windows.close(idle);
            assert!(!windows.desktop.children.contains_key(&idle));
        }
    }

    #[test]
    fn equal_names_are_distinct_but_two_links_to_one_archive_share_a_window() {
        let root =
            std::env::temp_dir().join(format!("arcforge-window-identity-{}", std::process::id()));
        let child = root.join("child");
        std::fs::create_dir_all(&child).unwrap();
        let first = root.join("same.zip");
        let second = child.join("same.zip");
        let link = root.join("alias.zip");
        std::fs::write(&first, b"first").unwrap();
        std::fs::write(&second, b"second").unwrap();
        std::fs::hard_link(&first, &link).unwrap();
        let resolved = ResolvedRequests::resolve(
            Vec::new(),
            vec![first.clone(), second.clone(), link.clone()],
        );
        assert!(!resolved.same_source(&first, &second));
        assert!(resolved.same_source(&first, &link));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Finder writes the time of the open into the file.
    #[cfg(target_os = "macos")]
    #[test]
    #[cfg_attr(
        arcforge_variant = "unpacker-free",
        ignore = "it opens no archive as a folder"
    )]
    fn a_repeated_open_as_a_folder_does_not_look_like_a_change() {
        use std::sync::Mutex;
        use std::time::{Duration, Instant, UNIX_EPOCH};
        static CHECKED: Mutex<Option<Result<(), String>>> = Mutex::new(None);
        let work = std::env::temp_dir().join(format!("arcforge-reopen-{}", std::process::id()));
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join("One.txt"), b"one").unwrap();
        let run = |program: &str, args: &[&str]| {
            let mut command = std::process::Command::new(program);
            let status = command.args(args).current_dir(&work).status();
            assert!(status.unwrap().success(), "{program}");
        };
        run("/usr/bin/zip", &["-q", "One.zip", "One.txt"]);
        let path = work.join("One.zip");
        let mut desktop = DocumentDesktop::new(
            DesktopApp::default(),
            None,
            OpenRequestRouter::default(),
            SystemRequest::default(),
        );
        let context = egui::Context::default();
        let workspace = &mut desktop.root.workspace;
        workspace.set_archive_folders(
            |path, _, check, _| {
                let now = UNIX_EPOCH.elapsed().unwrap();
                let mut stamp = Vec::new();
                stamp.extend((now.as_secs() as i64).to_le_bytes());
                stamp.extend(i64::from(now.subsec_nanos()).to_le_bytes());
                let hex: String = stamp.iter().map(|byte| format!("{byte:02x}")).collect();
                let written = std::process::Command::new("/usr/bin/xattr")
                    .args(["-wx", "com.apple.lastuseddate#PS", &hex])
                    .arg(path)
                    .status();
                assert!(written.unwrap().success());
                *CHECKED.lock().unwrap() = Some(check());
                Ok(0)
            },
            |_, _| Ok(()),
        );
        workspace.open_files_from_system(vec![path.clone()], 0, &context);
        let end = Instant::now() + Duration::from_secs(20);
        while !desktop.root.workspace.toolbar_state().can_open_as_folder {
            desktop.root.workspace.poll_background(&context);
            assert!(Instant::now() < end, "the archive does not open");
            std::thread::sleep(Duration::from_millis(5));
        }
        // Later stamps are changes of the file, unless Finder opens it.
        std::thread::sleep(Duration::from_millis(1200));
        let mut resolved = ResolvedRequests::resolve(Vec::new(), vec![path.clone()]);
        resolved.as_folders = true;
        let request = SystemRequest {
            paths: vec![path],
            activated: true,
            ..Default::default()
        };
        desktop.open_request(request, &resolved, &context);
        assert!(desktop.children.is_empty());
        let checked = loop {
            if let Some(checked) = CHECKED.lock().unwrap().take() {
                break checked;
            }
            assert!(Instant::now() < end, "the folder does not open");
            std::thread::sleep(Duration::from_millis(5));
        };
        std::fs::remove_dir_all(&work).unwrap();
        assert_eq!(checked, Ok(()));
    }
}
