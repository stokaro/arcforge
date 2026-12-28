//! Translate WinUI events to the shared document commands. The native list
//! sees an immutable snapshot. The application owns the worker and settings.

use std::{
    cell::{Cell, RefCell},
    path::Path,
    process::ExitCode,
    rc::Rc,
    sync::Arc,
};

use super::DocumentDesktop;
use arcforge_core::archive::UpdateMode;
use arcforge_core::settings::Appearance;
use arcforge_form::{Form, FormEvent};
use arcforge_platform_windows::MenuAppearance;
use arcforge_platform_windows::winui::desktop::{
    self, Action, Bitmap, Command, Controller, Inspector, Listing, Owner, Preview, Rename, Row,
    Update,
};
use arcforge_ui_egui::{
    ArchiveWorkspace, Column, FormUpdate, FormWindow, MenuEntry, WorkspaceCommand as Work,
};
use eframe::egui::{self, ViewportId};

use crate::open_requests::SystemRequest;
use crate::{DesktopApp, platform, startup_failure};

pub(crate) fn run(
    settings: Option<&Path>,
    listener: platform::OpenRequestListener,
    request: &SystemRequest,
) -> Result<ExitCode, platform::OpenRequestListener> {
    let context = egui::Context::default();
    let workspace = crate::configured_workspace(None, settings, &context, true);
    let router = DocumentDesktop::new(
        DesktopApp {
            workspace,
            ..Default::default()
        },
        settings.map(Path::to_owned),
        Default::default(),
        request.clone(),
    );
    let result = super::try_primary_shell(listener, |pending| {
        let controller = Document {
            pending: Some(pending),
            router: Rc::new(RefCell::new(router)),
            context,
            id: ViewportId::ROOT,
            state: View::default(),
            registered: false,
        };
        desktop::run(Box::new(controller))
    })
    .map_err(|(listener, error)| {
        eprintln!("arcforge: WinUI could not start ({error}). Using the compatibility window.");
        listener
    })?;
    if arcforge_core::BuildVariant::CURRENT.attaches_disk_images() {
        crate::archive_folders::shutdown();
    }
    arcforge_platform_windows::remove_notifications();
    Ok(match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("arcforge: WinUI: {error}");
            platform::report_startup_failure(&startup_failure::report(
                startup_failure::Cause::Window,
                error,
                platform::runs_on_arm(),
            ));
            ExitCode::FAILURE
        }
    })
}

// The same routing worker, file identities and pending requests serve
// both Windows shells. Every native window owns its own controls and
// command indices. The router owns the live workspaces.
struct Document {
    pending: Option<Rc<Cell<Option<platform::OpenRequestListener>>>>,
    router: Rc<RefCell<DocumentDesktop>>,
    context: egui::Context,
    id: ViewportId,
    state: View,
    registered: bool,
}

#[derive(Default)]
struct View {
    settings: Option<Arc<Form>>,
    assistant: Option<Arc<Form>>,
    activate_assistant: bool,
    extraction: crate::windows_extract_panel::Presentation,
    compatibility_extraction: bool,
    row_drag: Option<(u64, usize)>,
    revision: Option<u64>,
    menu: Vec<MenuEntry>,
    closing: bool,
    picture: Option<Picture>,
}

impl View {
    fn perform(
        &mut self,
        action: Action,
        workspace: &mut ArchiveWorkspace,
        context: &egui::Context,
    ) {
        match action {
            Action::HideInspector => {
                if workspace.toolbar_state().inspector_visible {
                    workspace.dispatch_command(Work::ToggleInspector, context);
                }
            }
            Action::DismissPreview => workspace.dismiss_native_preview(),
            Action::Assistant(event) if self.assistant.is_none() => {
                self.extraction.answer(event, workspace, context);
            }
            Action::Assistant(event) => {
                if event == FormEvent::Closed {
                    self.assistant = None;
                }
                workspace.apply_form_event(FormWindow::NewArchive, event, context);
            }
            Action::AssistantFailed(reason) if self.assistant.is_none() => {
                eprintln!("arcforge: using the compatibility extraction dialog: {reason}");
                self.compatibility_extraction = true;
                self.extraction = Default::default();
            }
            Action::AssistantFailed(reason) => {
                self.assistant = None;
                workspace.form_window_failed(FormWindow::NewArchive, &reason, context);
            }
            Action::Settings(event) => {
                if event == FormEvent::Closed {
                    self.settings = None;
                }
                workspace.apply_form_event(FormWindow::Settings, event, context);
            }
            Action::Select(revision, ranges) => workspace.select_native_rows(revision, &ranges),
            Action::Open(revision, index) => {
                workspace.activate_native_row(revision, index, context)
            }
            Action::RowMenu(revision, index) => workspace.request_native_row_menu(revision, index),
            Action::AnswerRowMenu(answer) => workspace.answer_context_menu(answer, context),
            Action::EndRename(revision, name) => {
                workspace.answer_native_rename(revision, name, context)
            }
            Action::PressRow(revision, index) => self.row_drag = Some((revision, index)),
            Action::DropFiles(revision, paths) => {
                workspace.receive_native_drop(revision, paths, context)
            }
            Action::DropFailed => workspace.report_window_open_failure(
                "Could not read the dropped paths. Choose files or folders from disk.",
            ),
            Action::Search(query) => workspace.search_native_list(query, context),
            Action::Menu(index) => workspace.activate_desktop_menu(&self.menu, index, context),
            Action::Invoke(command) => {
                let work = match command {
                    Command::New => Work::NewArchive,
                    Command::Open => Work::OpenArchive,
                    Command::Extract if workspace.toolbar_state().can_extract_selected => {
                        Work::ExtractSelected
                    }
                    Command::Extract => Work::ExtractAll,
                    Command::Inspector => Work::ToggleInspector,
                    Command::Preview => Work::OpenPreviewWindow,
                    Command::Test => Work::TestArchive,
                    Command::Add => Work::AddFiles(UpdateMode::AddReplace),
                    Command::Save => Work::Save,
                    Command::SaveAs => Work::SaveAs,
                    Command::Cut => Work::Cut,
                    Command::Copy => Work::Copy,
                    Command::Paste => Work::Paste,
                    Command::NewFolder => Work::NewFolder,
                    Command::FindCommand => Work::FindCommand,
                    Command::Undo => Work::Undo,
                    Command::Redo => Work::Redo,
                    Command::Forward => Work::GoForward,
                    Command::Delete => Work::DeleteSelected,
                    Command::Rename => Work::RenameSelected,
                    Command::Settings => Work::OpenSettings,
                    Command::Activity => Work::ShowActivity,
                    Command::Back => Work::GoBack,
                    Command::Close => {
                        self.closing = true;
                        return;
                    }
                    Command::SortName => return workspace.sort_native_list(Column::Name, context),
                    Command::SortSize => return workspace.sort_native_list(Column::Size, context),
                    Command::SortKind => return workspace.sort_native_list(Column::Kind, context),
                    Command::SortModified => {
                        return workspace.sort_native_list(Column::Modified, context);
                    }
                };
                workspace.dispatch_command(work, context);
            }
        }
    }

    fn listing(&mut self, workspace: &ArchiveWorkspace) -> Option<Listing> {
        let revision = workspace.native_list_revision();
        if self.revision.replace(revision) == Some(revision) {
            return None;
        }
        let snapshot = workspace.native_list();
        Some(Listing {
            revision,
            count: snapshot.len(),
            selected: workspace.native_selected_rows(),
            read: Box::new(move |index| {
                let row = snapshot.row(index)?;
                Some(Row {
                    name: row.name,
                    kind: row.kind,
                    size: row.size,
                    modified: row.modified,
                    folder: row.folder,
                })
            }),
        })
    }

    fn step(
        &mut self,
        window: &mut DesktopApp,
        context: &egui::Context,
        owner: &Owner,
        assistant: Option<&Owner>,
        actions: Vec<Action>,
    ) {
        let DesktopApp {
            workspace,
            native_shell: shell,
            form_windows: forms,
            ..
        } = window;
        shell.prepare_winui(workspace, context, owner);
        for action in actions {
            self.perform(action, workspace, context);
        }
        workspace.service_document(context, owner.foreground());
        workspace.resume_disk_drop(context);
        if !owner.foreground() || assistant.is_some() {
            self.row_drag = None;
        }
        shell.poll_winui_drag(workspace, context, &mut self.row_drag);
        forms.service_with(workspace, owner, context, |window, update| {
            let target = match window {
                FormWindow::Settings => &mut self.settings,
                FormWindow::NewArchive => &mut self.assistant,
                _ => return Some(update),
            };
            match update {
                FormUpdate::Show { form, .. } | FormUpdate::Update(form) => {
                    *target = Some(Arc::new(form));
                }
                FormUpdate::Activate => self.activate_assistant |= window == FormWindow::NewArchive,
                FormUpdate::Close => *target = None,
            }
            None
        });
        if !self.compatibility_extraction {
            self.extraction.refresh(workspace);
        }
        shell.present_windows_open_path(workspace, context, owner);
        if workspace.new_archive_window_open() {
            // The picker service also advances the plan and starts writing
            // after a successful check, even when there is no question.
            // Wait for the XAML window so it can own any Shell panels.
            if let Some(parent) = assistant {
                workspace.service_native_picker(parent, context);
            }
        } else if assistant.is_none()
            && self.extraction.form().is_none()
            && !forms.present_question(workspace, context)
            && (!self.compatibility_extraction
                || shell.service_windows_extraction_form(workspace, context, owner))
        {
            workspace.service_native_picker(owner, context);
        }
    }

    fn snapshot(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &egui::Context,
        close: bool,
    ) -> Update {
        let state = workspace.toolbar_state();
        let enabled = [
            (Command::Open, state.can_open),
            (Command::New, state.can_open),
            (
                Command::Extract,
                state.can_extract_all || state.can_extract_selected,
            ),
            (Command::Add, state.can_add),
            (Command::Inspector, state.inspector_has_archive),
            (Command::Preview, state.can_open_preview_window),
            (Command::Test, state.can_test),
            (Command::Delete, state.can_delete),
            (Command::Save, state.can_save),
            (Command::Back, state.can_go_back),
            (Command::Settings, state.can_open_settings),
            (Command::SortName, state.inspector_has_archive),
            (Command::SortKind, state.inspector_has_archive),
            (Command::SortSize, state.inspector_has_archive),
            (Command::SortModified, state.inspector_has_archive),
        ]
        .into_iter()
        .filter_map(|(command, on)| on.then_some(command))
        .collect();
        let entries = workspace.desktop_menus_for_input(context);
        let menu = (entries != self.menu).then(|| {
            self.menu = entries;
            platform::windows_command_groups(&self.menu, context)
        });
        Update {
            inspector: workspace.native_inspector().map(|inspector| Inspector {
                title: inspector.title,
                properties: inspector.properties,
            }),
            preview: self.preview(workspace),
            rename: workspace.native_rename().map(|(name, select)| Rename {
                revision: workspace.native_list_revision(),
                name: name.to_owned(),
                select,
            }),
            title: workspace.portable_window_title(),
            status: workspace.native_list_status().into(),
            has_document: state.inspector_has_archive,
            enabled,
            menu,
            row_menu: workspace
                .take_context_menu()
                .map(|request| platform::windows_menu(&request.entries, None)),
            close,
            listing: self.listing(workspace),
            settings: self.settings.clone(),
            assistant: self.assistant.clone().or_else(|| self.extraction.form()),
            accept_files: self.assistant.is_some(),
            progress: self
                .extraction
                .progress
                .as_ref()
                .map(|view| desktop::Progress {
                    fraction: view.fraction,
                    can_cancel: view.can_cancel,
                }),
            activate_assistant: std::mem::take(&mut self.activate_assistant),
            appearance: match workspace.appearance() {
                Appearance::System => MenuAppearance::System,
                Appearance::Dark => MenuAppearance::Dark,
                Appearance::Light => MenuAppearance::Light,
            },
        }
    }
}

impl Controller for Document {
    fn update(&mut self, owner: &Owner, assistant: Option<&Owner>, actions: Vec<Action>) -> Update {
        self.registered = true;
        let mut router = self.router.borrow_mut();
        let id = self.id;
        let context = &self.context;
        if let Some(pending) = self.pending.take() {
            router.source = pending.take().expect("first WinUI frame").connect(context);
        }
        let mut pending = Some(actions);
        // The shared file clipboard waits for the archive to lose focus
        // before it prepares files for another application.
        let input = egui::RawInput {
            focused: owner.foreground(),
            ..Default::default()
        };
        let mut output = context.run_ui(input, |_| {
            let router = &mut *router;
            // Keep the open-request listener alive even after the first
            // archive window has closed.
            if id == ViewportId::ROOT
                || (router.root_hidden && router.children.keys().next() == Some(&id))
            {
                router.note_session_end();
                router.route(context);
            }
            if owner.foreground() {
                router.last_focused = id;
            }
            if router.windows_focus == Some(id) {
                router.windows_focus = None;
                arcforge_platform_windows::desktop_open::focus_document(owner);
            }
            let window = if id == ViewportId::ROOT {
                &mut router.root
            } else {
                let child = router
                    .children
                    .get_mut(&id)
                    .expect("registered WinUI document");
                child.serve_pending_opens(context);
                &mut child.window
            };
            window.workspace.set_native_context_menus(true);
            self.state.step(
                window,
                context,
                owner,
                assistant,
                pending.take().unwrap_or_default(),
            );
            if window.workspace.take_window_close_canceled() {
                self.state.closing = false;
                router.closing.remove(&id);
                router.stop_quitting();
            }
            router.observe_window_requests(id, context);
        });
        // There is no egui renderer to consume the font atlas on the first frame.
        output.textures_delta.clear();
        // Window commands are relative to the owning headless context. The
        // router tracks application-wide Quit separately, one window at a time.
        self.state.closing |= router.closing.contains_key(&id)
            || output
                .viewport_output
                .get(&ViewportId::ROOT)
                .is_some_and(|out| {
                    out.commands
                        .iter()
                        .any(|cmd| matches!(cmd, egui::ViewportCommand::Close))
                });
        // WinUI exits with the last window. Give new children a chance
        // to acquire their own native window before closing their parent.
        let can_close = self.state.closing
            && router
                .children
                .values()
                .all(|child| child.viewport_requested);
        let workspace = router.workspace_mut(id).expect("registered WinUI document");
        let close = can_close && !workspace.hold_window_close();
        self.state.snapshot(workspace, context, close)
    }

    fn closed(&mut self) {
        let mut router = self.router.borrow_mut();
        let id = self.id;
        let context = &self.context;
        if id == ViewportId::ROOT {
            router.root.workspace.save_layout(context);
            router.root.workspace.release_closed_document();
            router.closing.remove(&id);
            router.root_hidden = true;
            if !router.children.is_empty() {
                router.advance_quit(context);
            }
        } else {
            router.remove_child(id, context);
        }
    }

    fn take_windows(&mut self) -> Vec<Box<dyn Controller>> {
        let mut router = self.router.borrow_mut();
        let mut windows: Vec<Box<dyn Controller>> = Vec::new();
        for (&id, child) in &mut router.children {
            if !std::mem::replace(&mut child.viewport_requested, true) {
                let context = egui::Context::default();
                platform::install_clipboard(&context, true);
                windows.push(Box::new(Self {
                    pending: None,
                    router: Rc::clone(&self.router),
                    context,
                    id,
                    state: View::default(),
                    registered: false,
                }));
            }
        }
        windows
    }

    fn report_error(&mut self, message: &str) {
        // A failed control update can interrupt the frame before WinUI
        // takes the new list or menu. Deliver both again on the next tick.
        self.state.revision = None;
        self.state.menu.clear();
        if let Some(workspace) = self.router.borrow_mut().workspace_mut(self.id) {
            workspace.report_window_open_failure(message);
        }
        eprintln!("arcforge: WinUI: {message}");
    }
}

impl Drop for Document {
    fn drop(&mut self) {
        // If constructing or activating the new XAML window failed before
        // its first tick, do not reserve its archive for an invisible owner.
        if self.id != ViewportId::ROOT && !self.registered {
            let mut router = self.router.borrow_mut();
            router.children.remove(&self.id);
            router.closing.remove(&self.id);
        }
    }
}

// Do the channel swap once, away from the dispatcher. Dropping the
// receiver discards an old image even when a new entry has the same name.
struct Picture {
    source: Arc<egui::ColorImage>,
    pending: std::sync::mpsc::Receiver<Arc<Bitmap>>,
    ready: Option<Arc<Bitmap>>,
}

impl Picture {
    fn prepare(source: Arc<egui::ColorImage>) -> Self {
        let (sender, pending) = std::sync::mpsc::channel();
        let image = Arc::clone(&source);
        let _ = std::thread::Builder::new()
            .name("preview pixels".into())
            .spawn(move || {
                let pixels = image
                    .pixels()
                    .iter()
                    .flat_map(|pixel| {
                        let [r, g, b, a] = pixel.to_array();
                        [b, g, r, a]
                    })
                    .collect();
                let _ = sender.send(Arc::new(Bitmap {
                    size: image.resolution(),
                    pixels,
                }));
            });
        Self {
            source,
            pending,
            ready: None,
        }
    }
}

impl View {
    fn preview(&mut self, workspace: &ArchiveWorkspace) -> Option<Preview> {
        let preview = workspace.native_preview();
        let source = preview.as_ref().and_then(|state| state.image.as_ref());
        if let Some(image) = source {
            if self
                .picture
                .as_ref()
                .is_none_or(|old| !Arc::ptr_eq(&old.source, image))
            {
                self.picture = Some(Picture::prepare(Arc::clone(image)));
            }
        } else {
            self.picture = None;
        }
        let preview = preview?;
        let mut status = preview.status;
        let bitmap = self.picture.as_mut().and_then(|picture| {
            if picture.ready.is_none() {
                match picture.pending.try_recv() {
                    Ok(bitmap) => picture.ready = Some(bitmap),
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        status.push_str(" · Could not prepare the image")
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        status.push_str(" · Preparing image…")
                    }
                }
            }
            picture.ready.clone()
        });
        Some(Preview {
            title: preview.title,
            text: preview.text,
            status,
            bitmap,
        })
    }
}
