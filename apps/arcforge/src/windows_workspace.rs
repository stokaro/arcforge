//! Translate WinUI events to the shared document commands. The native list
//! sees an immutable snapshot. The application owns the worker and settings.

use std::{path::Path, process::ExitCode, sync::Arc};

use arcforge_core::archive::UpdateMode;
use arcforge_core::settings::Appearance;
use arcforge_form::{Form, FormEvent};
use arcforge_platform_windows::MenuAppearance;
use arcforge_platform_windows::winui::desktop::{
    self, Action, Command, Controller, Listing, Owner, Row, Update,
};
use arcforge_ui_egui::{
    ArchiveFileAction, ArchiveWorkspace, Column, FormUpdate, FormWindow, MenuEntry,
    WorkspaceCommand as Work,
};
use eframe::egui;

use crate::open_requests::{Intent, OpenRequestRouter, SystemRequest};
use crate::{form_windows::FormWindows, platform, startup_failure};

pub(crate) fn run(
    settings: Option<&Path>,
    listener: platform::OpenRequestListener,
    request: SystemRequest,
) -> ExitCode {
    let context = egui::Context::default();
    let mut workspace = crate::configured_workspace(None, settings, &context, true);
    workspace.set_native_context_menus(true);
    let requests = listener.connect(&context);
    let controller = Document {
        context,
        workspace,
        requests,
        first: Some(request),
        shell: platform::NativeShell::default(),
        forms: FormWindows::default(),
        settings: None,
        revision: None,
        menu: Vec::new(),
        closing: false,
    };
    let result = desktop::run(Box::new(controller));
    if arcforge_core::BuildVariant::CURRENT.attaches_disk_images() {
        crate::archive_folders::shutdown();
    }
    arcforge_platform_windows::remove_notifications();
    match result {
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
    }
}

struct Document {
    context: egui::Context,
    workspace: ArchiveWorkspace,
    shell: platform::NativeShell,
    forms: FormWindows,
    settings: Option<Arc<Form>>,
    requests: OpenRequestRouter,
    first: Option<SystemRequest>,
    revision: Option<u64>,
    menu: Vec<MenuEntry>,
    closing: bool,
}

impl Document {
    fn route(&mut self, request: SystemRequest) {
        let context = &self.context;
        let mut paths = request.paths;
        if request.unresolved != 0 && request.intent != Intent::OpenArchives {
            self.workspace
                .open_files_from_system(Vec::new(), request.unresolved, context);
            return;
        }
        let action = match request.intent {
            Intent::OpenArchives => {
                if !paths.is_empty() || request.unresolved != 0 {
                    self.workspace
                        .open_files_from_system(paths, request.unresolved, context);
                }
                return;
            }
            Intent::Compress => {
                self.workspace.new_archive_from_files(paths, context);
                return;
            }
            Intent::Test => ArchiveFileAction::Test,
            Intent::Extract => ArchiveFileAction::Extract,
            Intent::OpenAsFolder => ArchiveFileAction::OpenAsFolder,
        };
        if let Some(path) = paths.pop() {
            self.workspace.open_for_file_manager(path, action, context);
        }
    }

    fn perform(&mut self, action: Action) {
        let workspace = &mut self.workspace;
        let context = &self.context;
        match action {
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
                    Command::Test => Work::TestArchive,
                    Command::Add => Work::AddFiles(UpdateMode::AddReplace),
                    Command::Save => Work::Save,
                    Command::Delete => Work::DeleteSelected,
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

    fn listing(&mut self) -> Option<Listing> {
        let revision = self.workspace.native_list_revision();
        if self.revision.replace(revision) == Some(revision) {
            return None;
        }
        let snapshot = self.workspace.native_list();
        Some(Listing {
            revision,
            count: snapshot.len(),
            selected: self.workspace.native_selected_rows(),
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

    fn step(&mut self, owner: &Owner, actions: Vec<Action>) {
        self.shell
            .prepare_winui(&mut self.workspace, &self.context, owner);
        for request in self.first.take().into_iter().chain(self.requests.take()) {
            self.route(request);
        }
        for action in actions {
            self.perform(action);
        }
        let context = &self.context;
        let workspace = &mut self.workspace;
        workspace.service_document(context, true);
        if let Some(path) = workspace.take_window_open_request()
            && workspace.finish_window_open_request(&path)
        {
            workspace.open_routed_archive(path, context);
        }
        self.forms
            .service_with(workspace, owner, context, |window, update| {
                if window != FormWindow::Settings {
                    return Some(update);
                }
                match update {
                    FormUpdate::Show { form, .. } | FormUpdate::Update(form) => {
                        self.settings = Some(Arc::new(form));
                    }
                    FormUpdate::Activate => {}
                    FormUpdate::Close => self.settings = None,
                }
                None
            });
        self.shell
            .present_windows_open_path(workspace, context, owner);
        if !self.forms.present_question(workspace, context)
            && self
                .shell
                .service_windows_extraction_form(workspace, context, owner)
        {
            workspace.service_native_picker(owner, context);
        }
        self.closing |= workspace.take_quit_request();
        if workspace.take_window_close_canceled() {
            self.closing = false;
        }
    }
}

impl Controller for Document {
    fn update(&mut self, owner: &Owner, actions: Vec<Action>) -> Update {
        // The shared command layer uses the context for focus, picker
        // callbacks and close requests. WinUI owns every visible pixel.
        let mut pending = Some(actions);
        let mut output = self.context.clone().run_ui(egui::RawInput::default(), |_| {
            self.step(owner, pending.take().unwrap_or_default());
        });
        // There is no egui renderer to consume the font atlas on the first frame.
        output.textures_delta.clear();
        self.closing |= output.viewport_output.values().any(|out| {
            out.commands
                .iter()
                .any(|cmd| matches!(cmd, egui::ViewportCommand::Close))
        });
        let close = self.closing && !self.workspace.hold_window_close();
        if close {
            self.workspace.save_layout(&self.context);
            self.workspace.release_closed_document();
        }
        let state = self.workspace.toolbar_state();
        let enabled = [
            (Command::Open, state.can_open),
            (Command::New, state.can_open),
            (
                Command::Extract,
                state.can_extract_all || state.can_extract_selected,
            ),
            (Command::Add, state.can_add),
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
        let entries = self.workspace.desktop_menus_for_input(&self.context);
        let menu = (entries != self.menu).then(|| {
            self.menu = entries;
            platform::windows_menu(&self.menu, Some(&self.context))
        });
        Update {
            title: self.workspace.portable_window_title(),
            status: self.workspace.native_list_status().into(),
            has_document: state.inspector_has_archive,
            enabled,
            menu,
            row_menu: self
                .workspace
                .take_context_menu()
                .map(|request| platform::windows_menu(&request.entries, None)),
            close,
            listing: self.listing(),
            settings: self.settings.clone(),
            appearance: match self.workspace.appearance() {
                Appearance::System => MenuAppearance::System,
                Appearance::Dark => MenuAppearance::Dark,
                Appearance::Light => MenuAppearance::Light,
            },
        }
    }
}
