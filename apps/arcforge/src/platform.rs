//! Native window decoration belongs to the OS; the workspace paints its content.

use arcforge_ui_egui::ArchiveWorkspace;

pub(crate) fn discard_marked_text(frame: &eframe::Frame) {
    #[cfg(target_os = "macos")]
    arcforge_platform_macos::discard_marked_text(frame);
    #[cfg(target_os = "linux")]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};

        if let (Ok(handle), Some(window)) = (frame.window_handle(), frame.winit_window()) {
            let id = match handle.as_raw() {
                RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).ok(),
                RawWindowHandle::Xcb(handle) => Some(handle.window.get()),
                _ => None,
            };
            if let Some(id) = id {
                // Queue the disable before waking the X11 event processor.
                window.set_ime_allowed(false);
                arcforge_platform_linux::wake_x11_ime(id);
            }
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let _ = frame;
}

/// The room the window has on its display, in points at the window's scale.
/// Wayland does not tell it.
#[cfg(not(target_os = "macos"))]
pub(crate) fn window_space(frame: &eframe::Frame) -> Option<crate::window_size::Space> {
    #[cfg(any(windows, target_os = "linux"))]
    {
        use raw_window_handle::HasWindowHandle;

        let window = frame.winit_window()?;
        let handle = window.window_handle().ok()?.as_raw();
        let scale = window.scale_factor();
        let points = |pixels: i32| (f64::from(pixels) / scale) as f32;
        #[cfg(windows)]
        {
            let raw_window_handle::RawWindowHandle::Win32(handle) = handle else {
                return None;
            };
            let space = arcforge_platform_windows::window_space(handle.hwnd.get())?;
            Some(crate::window_size::Space {
                work: space.work.map(points),
                visible: Some((space.visible.map(points), space.client.map(points))),
                placed: true,
            })
        }
        #[cfg(target_os = "linux")]
        {
            let space = arcforge_platform_linux::x11_space(handle)?;
            Some(crate::window_size::Space {
                work: space.work.map(points),
                visible: None,
                placed: space.placed,
            })
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = frame;
        None
    }
}

/// XIM takes the input method area's origin as the spot where text is
/// written, so IBus opened its windows over the reading (#687). On X11 the
/// area starts at the bottom of the text cursor, which puts them below it.
pub(crate) fn place_x11_input_method_spot(context: &eframe::egui::Context, frame: &eframe::Frame) {
    #[cfg(target_os = "linux")]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};

        let x11 = frame.window_handle().is_ok_and(|handle| {
            matches!(
                handle.as_raw(),
                RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)
            )
        });
        if x11 {
            context.output_mut(|output| {
                if let Some(ime) = &mut output.ime {
                    ime.cursor_rect = below_cursor(ime.cursor_rect);
                }
            });
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (context, frame);
}

/// Windows already handled Alt+Space. egui-winit also emits a printable
/// space immediately after that press. Leave key-up and ordinary input alone.
#[cfg(any(windows, test))]
fn discard_system_menu_input(events: &mut Vec<eframe::egui::Event>) {
    use eframe::egui::{Event, Key, Modifiers};

    let mut system_menu = false;
    events.retain(|event| {
        if std::mem::take(&mut system_menu) && matches!(event, Event::Text(text) if text == " ") {
            return false;
        }
        system_menu = matches!(event, Event::Key {
            key: Key::Space, pressed: true, modifiers, ..
        } if modifiers.matches_exact(Modifiers::ALT));
        !system_menu
    });
}

#[test]
fn the_windows_system_menu_does_not_type_into_the_focused_editor() {
    use eframe::egui::{Event, Key, Modifiers};

    let space = |pressed, modifiers| Event::Key {
        key: Key::Space,
        physical_key: Some(Key::Space),
        repeat: false,
        pressed,
        modifiers,
    };
    let text = Event::Text(" ".into());
    let release = space(false, Modifiers::NONE);
    let plain = space(true, Modifiers::NONE);
    let alt_gr = space(true, Modifiers::ALT | Modifiers::CTRL);
    let mut events = vec![
        space(true, Modifiers::ALT),
        text.clone(),
        release.clone(),
        plain.clone(),
        text.clone(),
        alt_gr.clone(),
        text.clone(),
        space(true, Modifiers::ALT),
        Event::Text("North".into()),
    ];
    discard_system_menu_input(&mut events);
    assert_eq!(
        events,
        [
            release,
            plain,
            text.clone(),
            alt_gr,
            text,
            Event::Text("North".into())
        ]
    );
}

/// The cursor rectangle collapsed to its bottom edge.
#[cfg(any(target_os = "linux", test))]
fn below_cursor(cursor: eframe::egui::Rect) -> eframe::egui::Rect {
    eframe::egui::Rect::from_min_max(eframe::egui::pos2(cursor.min.x, cursor.max.y), cursor.max)
}

#[cfg(test)]
#[test]
fn the_x11_input_method_spot_is_below_the_cursor() {
    use eframe::egui::{Rect, pos2};

    let cursor = Rect::from_min_max(pos2(40.0, 10.0), pos2(41.0, 26.0));
    assert_eq!(
        below_cursor(cursor),
        Rect::from_min_max(pos2(40.0, 26.0), pos2(41.0, 26.0))
    );
}

#[cfg(target_os = "macos")]
pub(crate) fn install_embedded_quick_look(workspace: &mut ArchiveWorkspace) {
    use arcforge_platform_macos::{EmbeddedQuickLook, LoadStep, LoadWatch, permits_pdf_preview};
    use arcforge_ui_egui::{EmbeddedQuickLookRequest, QuickLookFile};
    use std::{
        sync::{Arc, Weak},
        time::Instant,
    };

    struct Surface {
        // Drop the view before the file it may still be reading.
        view: EmbeddedQuickLook,
        file: Arc<QuickLookFile>,
        watch: LoadWatch,
    }

    struct Closed {
        file: Weak<QuickLookFile>,
        at: Instant,
        /// Kept when ArcForge itself replaces a view that never loaded.
        watch: Option<LoadWatch>,
    }

    let mut surface: Option<Surface> = None;
    let mut closed: Option<Closed> = None;
    workspace.set_embedded_quick_look(permits_pdf_preview, move |request| {
        let (context, file, bounds) = match request {
            EmbeddedQuickLookRequest::Show {
                context,
                file,
                bounds,
            } => (context, file, bounds),
            EmbeddedQuickLookRequest::Hide => {
                if let Some(current) = &surface {
                    current.view.hide();
                }
                return false;
            }
            EmbeddedQuickLookRequest::Release => {
                if let Some(old) = surface.take() {
                    let file = Arc::downgrade(&old.file);
                    drop(old);
                    closed = Some(Closed {
                        file,
                        at: Instant::now(),
                        watch: None,
                    });
                }
                return false;
            }
        };
        let bounds = [bounds.left(), bounds.top(), bounds.width(), bounds.height()]
            .map(|point| f64::from(point * context.zoom_factor()));
        eframe::with_immediate_window_handle(context.viewport_id(), |window| {
            if let Some(current) = &mut surface
                && Arc::ptr_eq(&current.file, file)
            {
                let returned = current.view.is_hidden();
                if current.view.place(window, bounds) {
                    if returned {
                        current.watch.shown();
                    }
                    match current
                        .watch
                        .observe(current.view.is_loading(), Instant::now())
                    {
                        LoadStep::Rest => return true,
                        LoadStep::LookAgain(after) => {
                            context.request_repaint_after(after);
                            return true;
                        }
                        LoadStep::Replace => {
                            if std::env::var_os("ARCFORGE_TRACE_PREVIEW_FRAMES").is_some() {
                                eprintln!("ArcForge embedded Quick Look replaced");
                            }
                        }
                    }
                }
            }
            if let Some(Surface {
                view,
                file: old,
                watch,
            }) = surface.take()
            {
                drop(view);
                closed = Some(Closed {
                    file: Arc::downgrade(&old),
                    at: Instant::now(),
                    watch: Arc::ptr_eq(&old, file).then_some(watch),
                });
            }
            // A view attached right after another one of the same file closed
            // is the one that most often never loads.
            let same_file = |last: &Closed| std::ptr::eq(last.file.as_ptr(), Arc::as_ptr(file));
            if let Some(last) = closed.as_ref().filter(|last| same_file(last))
                && let Some(left) = LoadWatch::pause_after_close(last.at, Instant::now())
            {
                context.request_repaint_after(left);
                return true;
            }
            let watch = closed.take().filter(same_file).and_then(|last| last.watch);
            surface = EmbeddedQuickLook::attach(
                window,
                file.path(),
                file.title(),
                bounds,
                file.browse_images(),
                file.clone(),
            )
            .map(|view| {
                let mut watch = watch.unwrap_or_default();
                watch.shown();
                context.request_repaint_after(std::time::Duration::from_millis(500));
                Surface {
                    view,
                    file: Arc::clone(file),
                    watch,
                }
            });
            surface.is_some()
        })
        .unwrap_or(false)
    });
}

pub(crate) fn install_file_icons(
    workspace: &mut ArchiveWorkspace,
    context: &eframe::egui::Context,
) {
    #[cfg(target_os = "macos")]
    workspace.set_native_file_icon_resolver(context, |source, pixels| {
        use arcforge_platform_macos::{
            file_path_icon, file_type_icon, folder_with_subfolders_icon, generic_file_icon,
        };
        use arcforge_ui_egui::FileIconSource;

        match source {
            FileIconSource::Folder => file_type_icon(None, pixels),
            FileIconSource::FolderWithSubfolders => folder_with_subfolders_icon(pixels),
            FileIconSource::GenericFile => generic_file_icon(pixels),
            FileIconSource::Extension(extension) => file_type_icon(Some(extension), pixels),
            FileIconSource::DiskPath(path) => file_path_icon(path, pixels),
        }
    });
    #[cfg(windows)]
    workspace.set_file_type_icon_resolver(context, |extension, pixels| {
        arcforge_platform_windows::file_type_icon(extension, pixels)
            .map(arcforge_ui_egui::FileIconArtwork::Color)
    });
    #[cfg(target_os = "linux")]
    if let Some(helper) = arcforge_ui_egui::gtk_alert::helper() {
        workspace.set_file_type_icon_resolver(context, move |extension, pixels| {
            use arcforge_ui_egui::FileIconArtwork;
            arcforge_platform_linux::file_type_icon(&helper, extension, pixels).map(|icon| {
                if icon.symbolic {
                    FileIconArtwork::ForegroundMask(icon.rgba)
                } else {
                    FileIconArtwork::Color(icon.rgba)
                }
            })
        });
    }
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    let _ = (workspace, context);
}

/// The operating system runs on Arm. On Windows this holds for the x64
/// build too when Windows emulates it, so a startup failure there can name
/// the Arm graphics package.
pub(crate) fn runs_on_arm() -> bool {
    #[cfg(windows)]
    {
        arcforge_platform_windows::runs_on_arm()
    }
    #[cfg(not(windows))]
    {
        cfg!(target_arch = "aarch64")
    }
}

/// Show why the window did not start: the Windows desktop has no console
/// for stderr (#59). On macOS and Linux the message stays on stderr.
pub(crate) fn report_startup_failure(report: &crate::startup_failure::Report) {
    #[cfg(windows)]
    {
        let alert = arcforge_platform_windows::Alert {
            caption: "ArcForge".into(),
            instruction: report.instruction.into(),
            content: report.content.into(),
            buttons: Vec::new(),
            cancel: "Close".into(),
            default_button: None,
            icon: arcforge_platform_windows::AlertIcon::Error,
            details: Some(report.details.clone()),
        };
        if let arcforge_platform_windows::Answer::Unavailable(reason) =
            arcforge_platform_windows::show_report(&alert)
        {
            eprintln!("arcforge: the startup failure dialog failed: {reason}");
        }
    }
    #[cfg(not(windows))]
    let _ = report;
}

pub(crate) fn report_open_request_failure(
    error: &str,
    _request: &crate::open_requests::SystemRequest,
) {
    eprintln!("arcforge: could not deliver the desktop request: {error}");
    #[cfg(target_os = "linux")]
    if _request.intent != arcforge_platform_linux::desktop_open::Intent::OpenArchives
        && let arcforge_ui_egui::NativeAlertAnswer::Unavailable(reason) =
            arcforge_ui_egui::gtk_alert::report_launch_failure(
                "Could not start the file manager action in ArcForge.",
                error,
            )
    {
        eprintln!("arcforge: the file manager action dialog failed: {reason}");
    }
    #[cfg(windows)]
    {
        let alert = arcforge_platform_windows::Alert {
            caption: "ArcForge".into(),
            instruction: if _request.intent == crate::open_requests::Intent::OpenArchives {
                "Could not open the request in ArcForge.".into()
            } else {
                "Could not start the File Explorer action in ArcForge.".into()
            },
            content: error.into(),
            details: None,
            buttons: Vec::new(),
            cancel: "Close".into(),
            default_button: None,
            icon: arcforge_platform_windows::AlertIcon::Error,
        };
        let _ = arcforge_platform_windows::show_report(&alert);
    }
}

/// Ask document questions with ArcForge's own platform dialog: an AppKit
/// `NSAlert` sheet on macOS, the Windows task dialog, or on Linux the
/// libadwaita dialog of ArcForge's GTK helper (zenity when the helper is
/// missing). Each belongs to the ArcForge window or process, never to a
/// system notification service. Open With lists the platform's
/// applications.
/// Remember archive passwords in the system's credential store when the
/// user checks the prompt's choice to (#49): the login keychain, Credential
/// Manager or the Secret Service.
pub(crate) fn install_credentials(workspace: &mut ArchiveWorkspace) {
    if let Some(store) = arcforge_core::archive::credentials::system_store() {
        workspace.set_credential_store(store);
    }
}

/// Every window made from [`native_options`] needs this. On Windows another
/// process can keep the clipboard open for longer than the window layer
/// waits, and the copy or paste is then lost without a word (#709).
///
/// `files` says whether the workspace reads the clipboard's files itself.
pub(crate) fn install_clipboard(context: &eframe::egui::Context, files: bool) {
    #[cfg(windows)]
    arcforge_ui_egui::install_clipboard(context, crate::windows_clipboard::WindowsClipboard);
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    arcforge_ui_egui::install_paste_shortcuts(context, files);
    #[cfg(not(any(windows, target_os = "linux", target_os = "freebsd")))]
    let _ = context;
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    let _ = files;
}

pub(crate) fn install_alerts(workspace: &mut ArchiveWorkspace) {
    crate::applications::install(workspace);
    crate::applications::install_desktop(workspace);
    #[cfg(target_os = "linux")]
    {
        workspace.set_native_file_picker(linux_file_picker);
        workspace.set_open_path_presenter(linux_open_path);
    }
    #[cfg(target_os = "macos")]
    workspace.set_native_file_picker(macos_file_picker);
    #[cfg(windows)]
    workspace.set_native_file_picker(windows_file_picker);

    // An NSAlert of ArcForge: a sheet on the archive window, or modal to
    // the application when there is no window.
    #[cfg(target_os = "macos")]
    workspace.set_native_alerts(Box::new(|alert, parent| {
        use arcforge_platform_macos::show_alert;
        use arcforge_ui_egui::{NativeAlertAnswer, answer_from_callback};
        answer_from_callback(|answer| {
            let actions = alert_labels(&alert);
            show_alert(parent.window, mac_alert(&alert, &actions), move |index| {
                answer(index.map_or(NativeAlertAnswer::Cancel, NativeAlertAnswer::Action))
            })
        })
    }));
    #[cfg(target_os = "macos")]
    workspace.set_native_input_review(Box::new(|alert, parent| {
        use arcforge_platform_macos::review_inputs;
        use arcforge_ui_egui::{NativeAlertAnswer, answer_from_callback};
        answer_from_callback(|answer| {
            let window = parent.window.ok_or("the archive window is unavailable")?;
            let actions = alert_labels(&alert);
            review_inputs(window, mac_input_review(&alert, &actions), move |index| {
                answer(index.map_or(NativeAlertAnswer::Cancel, NativeAlertAnswer::Action))
            })
        })
    }));
    #[cfg(target_os = "macos")]
    workspace.set_native_conversion_review(Box::new(|alert, parent, approvals| {
        use arcforge_platform_macos::review_inputs;
        use arcforge_ui_egui::{NativeAlertAnswer, answer_from_callback};
        answer_from_callback(|answer| {
            let window = parent.window.ok_or("the archive window is unavailable")?;
            let actions = alert_labels(&alert);
            let mut review = mac_input_review(&alert, &actions);
            let mut entries = alert.detail.clone();
            if let Some(more) = &alert.details {
                entries.push_str("\n\n");
                entries.push_str(more);
            }
            review.summary = "Review the new archive. The original stays unchanged.";
            review.entries = &entries;
            review.approvals = approvals;
            review_inputs(window, review, move |index| {
                answer(index.map_or(NativeAlertAnswer::Cancel, NativeAlertAnswer::Action))
            })
        })
    }));
    // An AppKit sheet with secure text fields, attached to the window.
    #[cfg(target_os = "macos")]
    workspace.set_native_password_prompt(Box::new(|request, parent| {
        use arcforge_platform_macos::{
            NewPasswordControls, PasswordPrompt, PasswordReply, ask_password,
        };
        use arcforge_ui_egui::{PasswordAnswer, Zeroizing, password_from_callback};
        password_from_callback(|answer| {
            let window = parent.window.ok_or("the archive window is unavailable")?;
            let new_password = request.aids.as_ref().map(|aids| {
                let suggest = aids.suggest.clone();
                NewPasswordControls {
                    suggest: aids.suggest_label,
                    reveal: aids.reveal_label,
                    matching: aids.matching,
                    differing: aids.differing,
                    // The suggestion is zeroed once the fields have it.
                    make_suggestion: Box::new(move |fill: &dyn Fn(&str)| {
                        suggest.make().map(|text| fill(&text)).is_some()
                    }),
                }
            });
            ask_password(
                window,
                PasswordPrompt {
                    heading: &request.heading,
                    detail: &request.detail,
                    field: request.field,
                    confirm: request.confirm,
                    accept: request.accept,
                    cancel: request.cancel,
                    retry: request.retry,
                    close_requested: request.close_requested.clone(),
                    remember: request
                        .remember
                        .map(|choice| (choice.label, choice.checked)),
                    new_password,
                },
                move |reply| {
                    answer(match reply {
                        PasswordReply::Typed {
                            password,
                            confirmation,
                            remember,
                        } => PasswordAnswer::Typed {
                            password: Zeroizing::new(password),
                            confirmation: confirmation.map(Zeroizing::new),
                            remember,
                        },
                        PasswordReply::Cancel => PasswordAnswer::Cancel,
                    })
                },
            )
        })
    }));
    #[cfg(windows)]
    {
        workspace.set_native_alerts(Box::new(windows_alerts::present));
        workspace.set_native_password_prompt(Box::new(windows_alerts::ask_password));
        // Context menus are Win32 popup menus, shown in `after_frame`.
        workspace.set_native_context_menus(true);
    }
    // The GNOME alert of ArcForge's GTK helper, transient for this window;
    // zenity where the helper is not installed or cannot start.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    {
        fn linux_parent(
            parent: arcforge_ui_egui::AlertParent,
        ) -> Option<arcforge_ui_egui::gtk_alert::Parent> {
            let export =
                arcforge_platform_linux::export_window(&parent.window?, parent.display.as_ref())?;
            Some(arcforge_ui_egui::gtk_alert::Parent {
                identifier: export.identifier(),
                // The Wayland handle is valid while the export lives.
                keep: Some(Box::new(export)),
            })
        }
        workspace.set_native_alerts(arcforge_ui_egui::gtk_alert::presenter(linux_parent));
        // The KDE companion's password dialog on Plasma, the GTK helper's
        // alert with a password entry elsewhere, then kdialog or zenity.
        workspace.set_native_password_prompt(arcforge_ui_egui::gtk_alert::password_presenter(
            linux_parent,
        ));
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "freebsd")))]
    let _ = workspace;
}

/// New Archive's save sheet with its Format pop-up (#502), and the open
/// sheet that asks for access in the App Sandbox (#634). Other panels stay
/// rfd's NSOpenPanel and NSSavePanel.
#[cfg(target_os = "macos")]
fn macos_file_picker(
    request: &arcforge_ui_egui::FilePickerRequest,
    parent: arcforge_ui_egui::AlertParent,
) -> Option<arcforge_ui_egui::FilePickerFuture> {
    use arcforge_platform_macos::{AccessPanel, SavePanel, SaveType, ask_access, save_panel};
    use arcforge_ui_egui::{FilePickerMode, Picked, picked_from_callback};

    if let Some(question) = &request.access {
        let window = parent.window?;
        let panel = AccessPanel {
            path: &question.path,
            folder: question.folder,
            exact_file: question.exact_file,
            message: &question.message,
            button: &question.button,
            correction: &question.correction,
        };
        return Some(picked_from_callback(|answer| {
            ask_access(window, panel, move |chosen| {
                answer(Ok(chosen.map(|path| Picked::paths(vec![path]))));
            })
        }));
    }
    if let FilePickerMode::SaveCopy {
        name,
        prompt,
        message,
    } = &request.mode
    {
        let window = parent.window?;
        let (_, extension) = request.filter.as_ref()?;
        let panel = arcforge_platform_macos::CopyPanel {
            title: &request.title,
            directory: request.directory.as_deref(),
            name,
            extension,
            prompt,
            message,
        };
        return Some(picked_from_callback(|answer| {
            arcforge_platform_macos::copy_panel(window, panel, move |chosen| {
                answer(Ok(chosen.map(|path| Picked::paths(vec![path]))));
            })
        }));
    }
    let (FilePickerMode::Save { name }, Some(formats)) = (&request.mode, &request.formats) else {
        return None;
    };
    let window = parent.window?;
    let types: Vec<_> = formats
        .formats
        .iter()
        .map(|format| SaveType {
            name: &format.name,
            extension: &format.extension,
            separated: format.separated,
        })
        .collect();
    let panel = SavePanel {
        title: &request.title,
        directory: request.directory.as_deref(),
        name,
        label: &formats.label,
        formats: &types,
        selected: formats.selected,
        input: formats.input.as_deref(),
    };
    Some(picked_from_callback(|answer| {
        save_panel(window, panel, move |chosen| {
            answer(Ok(chosen.map(|(path, format)| Picked {
                paths: vec![path],
                format: Some(format),
            })))
        })
    }))
}

/// New Archive's Save dialog with its "Save as type" list (#502). Other
/// panels stay rfd's common item dialogs.
#[cfg(windows)]
fn windows_file_picker(
    request: &arcforge_ui_egui::FilePickerRequest,
    parent: arcforge_ui_egui::AlertParent,
) -> Option<arcforge_ui_egui::FilePickerFuture> {
    use arcforge_platform_windows::{SaveDialog, save_file};
    use arcforge_ui_egui::{FilePickerMode, Picked, picked_on_thread};
    use raw_window_handle::RawWindowHandle;

    let (FilePickerMode::Save { name }, Some(formats)) = (&request.mode, &request.formats) else {
        return None;
    };
    let owner = match parent.window {
        Some(RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get()),
        _ => None,
    };
    // Windows lists each type with its pattern, as Paint and WordPad do.
    let types: Vec<(String, String)> = formats
        .formats
        .iter()
        .map(|format| {
            (
                format!("{} (*.{})", format.name, format.extension),
                format.extension.clone(),
            )
        })
        .collect();
    let (title, directory, name, selected, input) = (
        request.title.clone(),
        request.directory.clone(),
        name.clone(),
        formats.selected,
        formats.input.clone(),
    );
    // The common item dialog runs its own modal loop until it ends.
    Some(picked_on_thread(move || {
        let types: Vec<_> = types
            .iter()
            .map(|(name, extension)| (name.as_str(), extension.as_str()))
            .collect();
        let dialog = SaveDialog {
            title: &title,
            directory: directory.as_deref(),
            name: &name,
            types: &types,
            selected,
            input: input.as_deref(),
        };
        save_file(owner, &dialog).map(|chosen| {
            chosen.map(|(path, format)| Picked {
                paths: vec![path],
                format: Some(format),
            })
        })
    }))
}

#[cfg(target_os = "linux")]
fn linux_file_picker(
    request: &arcforge_ui_egui::FilePickerRequest,
    parent: arcforge_ui_egui::AlertParent,
) -> Option<arcforge_ui_egui::FilePickerFuture> {
    use arcforge_platform_linux::{
        ChooserFormats, ChooserMode, ChooserRequest, choose_files, export_window_async,
    };
    use arcforge_ui_egui::{FilePickerMode, Picked};

    let helper = arcforge_ui_egui::gtk_alert::helper();
    // Keep rfd's Zenity fallback for development installs without the GTK helper.
    if helper.is_none() && zenity_on_path() {
        return None;
    }
    let mode = match &request.mode {
        FilePickerMode::Files { multiple } => ChooserMode::Files {
            multiple: *multiple,
        },
        FilePickerMode::Folders { multiple } => ChooserMode::Folders {
            multiple: *multiple,
        },
        FilePickerMode::Save { name } => ChooserMode::Save { name: name.clone() },
    };
    // The file chooser's type filters, each with its suffix in parentheses.
    let formats = request.formats.as_ref().map(|formats| ChooserFormats {
        formats: formats
            .formats
            .iter()
            .map(|format| {
                (
                    format!("{} (.{})", format.name, format.extension),
                    format.extension.clone(),
                )
            })
            .collect(),
        selected: formats.selected,
        input: formats.input.clone(),
    });
    let request = ChooserRequest {
        title: request.title.clone(),
        directory: request.directory.clone(),
        mode,
        filter: request.filter.clone(),
        formats,
    };
    Some(Box::pin(async move {
        let export = match parent.window {
            Some(window) => export_window_async(&window, parent.display.as_ref()).await,
            None => None,
        };
        choose_files(request, export, helper).await.map(|chosen| {
            chosen.map(|chosen| Picked {
                paths: chosen.paths,
                format: chosen.format,
            })
        })
    }))
}

#[cfg(target_os = "linux")]
fn linux_open_path(
    request: arcforge_ui_egui::OpenPathRequest,
    parent: arcforge_ui_egui::AlertParent,
) -> arcforge_ui_egui::OpenPathFuture {
    use arcforge_platform_linux::export_window_async;
    use arcforge_ui_egui::gtk_alert::{Parent, ask_open_path};

    Box::pin(async move {
        let Some(window) = parent.window else {
            return Ok(None);
        };
        let Some(export) = export_window_async(&window, parent.display.as_ref()).await else {
            return Ok(None);
        };
        let owner = Parent {
            identifier: export.identifier(),
            keep: Some(Box::new(export)),
        };
        ask_open_path(request, owner).await
    })
}

#[cfg(target_os = "linux")]
fn zenity_on_path() -> bool {
    use std::{fs, os::unix::fs::PermissionsExt};

    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|directory| {
            fs::metadata(directory.join("zenity"))
                .is_ok_and(|entry| entry.is_file() && entry.permissions().mode() & 0o111 != 0)
        })
    })
}

#[cfg(windows)]
mod windows_alerts {
    use arcforge_platform_windows::{Alert, AlertIcon, Answer, show_alert};
    use arcforge_ui_egui::{
        AlertKind, AlertParent, NativeAlert, NativeAlertAnswer, NativeAlertFuture, answer_on_thread,
    };
    use raw_window_handle::RawWindowHandle;

    /// Mark the access key with `&` and keep any literal `&`. A label in
    /// sentence case may hold the key in lower case only, as in "Choose
    /// destination…" for D. The first letter of a word is preferred, so
    /// "Use standard" marks the S of "standard", not of "Use".
    fn with_access_key(label: &str, key: char) -> String {
        let escaped = label.replace('&', "&&");
        let mut previous = None;
        let letters: Vec<_> = escaped
            .char_indices()
            .map(|(index, letter)| {
                let initial = previous.is_none_or(char::is_whitespace);
                previous = Some(letter);
                (index, letter, initial)
            })
            .collect();
        let find = |initial_only: bool, exact: bool| {
            letters
                .iter()
                .find(|(_, letter, initial)| {
                    (*initial || !initial_only)
                        && if exact {
                            *letter == key
                        } else {
                            letter.eq_ignore_ascii_case(&key)
                        }
                })
                .map(|(index, ..)| *index)
        };
        let index = find(true, true)
            .or_else(|| find(true, false))
            .or_else(|| find(false, true))
            .or_else(|| find(false, false));
        match index {
            Some(index) => format!("{}&{}", &escaped[..index], &escaped[index..]),
            None => escaped,
        }
    }

    pub(super) fn present(alert: NativeAlert, parent: AlertParent) -> NativeAlertFuture {
        let owner = match parent.window {
            Some(RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get()),
            _ => None,
        };
        let default_button = alert.default_action();
        let request = Alert {
            // Notepad captions its save prompt with the application name and
            // asks about the document in the dialog itself.
            caption: "ArcForge".into(),
            instruction: alert.question,
            content: alert.detail,
            details: alert.details,
            buttons: alert
                .actions
                .iter()
                .map(|action| with_access_key(&action.label, action.access_key))
                .collect(),
            cancel: alert.dismiss.label().into(),
            // Return must not lose data: Discard and Revert default to
            // Cancel, as zenity does on Linux. After a report OK is the
            // default.
            default_button,
            icon: match alert.kind {
                AlertKind::Question | AlertKind::Information => AlertIcon::None,
                AlertKind::Warning => AlertIcon::Warning,
                AlertKind::Error => AlertIcon::Error,
            },
        };
        let answer = |answer| match answer {
            Answer::Button(index) => NativeAlertAnswer::Action(index),
            Answer::Cancel => NativeAlertAnswer::Cancel,
            Answer::Unavailable(reason) => NativeAlertAnswer::Unavailable(reason),
        };
        // The dialog that Notepad shows, for the alerts that fit into it.
        #[cfg(feature = "winui")]
        if let Some(owner) = owner
            && arcforge_platform_windows::winui::can_ask(&request)
        {
            return arcforge_ui_egui::answer_from_callback(move |done| {
                arcforge_platform_windows::winui::show_dialog(
                    owner,
                    &request,
                    alert.close_requested,
                    move |chosen| done(answer(chosen)),
                )
            });
        }
        // TaskDialogIndirect runs its own modal loop until the user answers.
        answer_on_thread(move || {
            answer(show_alert(
                &request,
                owner,
                alert.close_requested.as_deref(),
            ))
        })
    }

    /// A Win32 dialog with password edit controls, modal to the window.
    pub(super) fn ask_password(
        request: arcforge_ui_egui::PasswordRequest,
        parent: AlertParent,
    ) -> arcforge_ui_egui::PasswordFuture {
        use arcforge_platform_windows::{NewPasswordControls, PasswordPrompt, PasswordReply};
        use arcforge_ui_egui::{PasswordAnswer, Zeroizing, password_on_thread};
        let owner = match parent.window {
            Some(RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get()),
            _ => None,
        };
        // The dialog adds each label's colon and access key itself.
        password_on_thread(move || {
            let new_password = request.aids.as_ref().map(|aids| {
                let suggest = aids.suggest.clone();
                NewPasswordControls {
                    suggest: aids.suggest_label,
                    reveal: aids.reveal_label,
                    matching: aids.matching,
                    differing: aids.differing,
                    // The suggestion is zeroed once the fields have it.
                    make_suggestion: Box::new(move |fill: &dyn Fn(&str)| {
                        suggest.make().map(|text| fill(&text)).is_some()
                    }),
                }
            });
            let prompt = PasswordPrompt {
                title: "ArcForge",
                heading: &request.heading,
                detail: &request.detail,
                field: request.field,
                confirm: request.confirm,
                accept: request.accept,
                cancel: request.cancel,
                close_requested: request.close_requested.clone(),
                remember: request
                    .remember
                    .map(|choice| (choice.label, choice.checked)),
                new_password,
            };
            match arcforge_platform_windows::ask_password(owner, &prompt) {
                PasswordReply::Typed {
                    password,
                    confirmation,
                    remember,
                } => PasswordAnswer::Typed {
                    password: Zeroizing::new(password),
                    confirmation: confirmation.map(Zeroizing::new),
                    remember,
                },
                PasswordReply::Cancel => PasswordAnswer::Cancel,
                PasswordReply::Unavailable(reason) => PasswordAnswer::Unavailable(reason),
            }
        })
    }

    #[cfg(test)]
    mod tests {
        use super::with_access_key;

        #[test]
        fn access_keys_mark_the_letter_and_escape_ampersands() {
            assert_eq!(with_access_key("Save", 'S'), "&Save");
            assert_eq!(with_access_key("Don't Save", 'n'), "Do&n't Save");
            assert_eq!(with_access_key("R&D", 'D'), "R&&&D");
            assert_eq!(with_access_key("Revert", 'x'), "Revert");
            // Sentence case leaves the key in lower case (#502).
            assert_eq!(
                with_access_key("Choose destination…", 'D'),
                "Choose &destination…"
            );
            // The first letter of a word comes first.
            assert_eq!(with_access_key("Use standard", 'S'), "Use &standard");
            assert_eq!(
                with_access_key("Use large archives", 'L'),
                "Use &large archives"
            );
            assert_eq!(with_access_key("Remove limits", 'R'), "&Remove limits");
            assert_eq!(
                with_access_key("One ZIP per input…", 'I'),
                "One ZIP per &input…"
            );
        }
    }
}

/// The host owns the native adapter for the same lifetime as the desktop app.
/// Native controls and the workspace share the same command model.
#[derive(Default)]
pub(crate) struct NativeShell {
    #[cfg(any(
        target_os = "macos",
        windows,
        target_os = "linux",
        target_os = "freebsd"
    ))]
    reduce_motion: bool,
    #[cfg(target_os = "macos")]
    attempted: bool,
    #[cfg(target_os = "macos")]
    inner: Option<arcforge_platform_macos::NativeShell>,
    /// Menu commands that came in one frame with a click on a row.
    #[cfg(target_os = "macos")]
    after_click: arcforge_ui_egui::CommandsAfterClick<arcforge_platform_macos::Command>,
    #[cfg(target_os = "macos")]
    share: Option<arcforge_ui_egui::ArchiveShare<arcforge_platform_macos::ShareFile>>,
    /// The edition that the menus and the toolbar are made for.
    #[cfg(target_os = "macos")]
    offered: Option<arcforge_core::Edition>,
    #[cfg(target_os = "macos")]
    archive_drag: Option<arcforge_platform_macos::ArchiveDrag>,
    #[cfg(windows)]
    archive_drag: Option<arcforge_platform_windows::ArchiveDrag>,
    #[cfg(target_os = "linux")]
    wayland_archive_drag: Option<arcforge_platform_linux::wayland_drag::ArchiveDrag>,
    #[cfg(target_os = "linux")]
    x11_archive_drag: Option<arcforge_platform_linux::x11_drag::ArchiveDrag>,
    // The native panel closes before its URL is released during teardown.
    #[cfg(target_os = "macos")]
    quick_look_file: Option<std::sync::Arc<arcforge_ui_egui::QuickLookFile>>,
    /// An AppKit menu opened on a button press; its tracking takes the
    /// button's release, so winit never reports it.
    #[cfg(target_os = "macos")]
    native_tracking_took_release: bool,
    /// The last title sent to the Windows or Linux window.
    #[cfg(not(target_os = "macos"))]
    title: String,
    #[cfg(windows)]
    archive_owner: Option<arcforge_platform_windows::OwnerWindow>,
    #[cfg(windows)]
    desktop_menu_attempted: bool,
    #[cfg(windows)]
    desktop_menu: Option<arcforge_platform_windows::DesktopMenuBar>,
    /// Closes the window for an installer's Restart Manager (#59).
    #[cfg(windows)]
    session_end: Option<arcforge_platform_windows::SessionEnd>,
    #[cfg(windows)]
    title_bar: Option<arcforge_platform_windows::TitleBar>,
    #[cfg(windows)]
    desktop_menu_entries: Vec<arcforge_ui_egui::MenuEntry>,
    /// The choice in the last Win32 context menu, once it closed.
    #[cfg(windows)]
    menu_answer: std::rc::Rc<std::cell::Cell<Option<Option<usize>>>>,
    #[cfg(windows)]
    open_heading: std::rc::Rc<std::cell::Cell<Option<usize>>>,
    /// The last appearance applied to Win32 popup menus.
    #[cfg(windows)]
    menu_appearance: Option<arcforge_platform_windows::MenuAppearance>,
    #[cfg(windows)]
    extraction_window: crate::windows_extraction::ExtractionWindow,
    #[cfg(target_os = "linux")]
    extraction_progress: crate::linux_extraction_progress::ProgressWindow,
    #[cfg(windows)]
    open_path_dialog: Option<
        std::sync::mpsc::Receiver<Result<arcforge_platform_windows::OpenPathAnswer, String>>,
    >,
    /// Makes the dismiss check for a native context menu as it opens; the
    /// menu closes as dismissed once that check returns true.
    #[cfg(feature = "native-capture")]
    menu_dismiss: Option<std::rc::Rc<MenuDismiss>>,
    #[cfg(all(windows, feature = "native-capture"))]
    open_with_inspector: Option<std::rc::Rc<dyn Fn(arcforge_platform_windows::MenuBitmapEvidence)>>,
    /// The desktop's color scheme from the Settings portal, which winit does
    /// not report: 0 until it is read, then 1 for light and 2 for dark.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    color_scheme: std::sync::Arc<std::sync::atomic::AtomicU8>,
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    desktop_reduce_motion: std::sync::Arc<std::sync::atomic::AtomicBool>,
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    watching_appearance: bool,
}

/// Builds the dismiss check for one menu.
#[cfg(feature = "native-capture")]
pub(crate) type MenuDismiss = dyn Fn() -> Box<dyn Fn() -> bool>;

#[cfg(target_os = "linux")]
fn linux_drop_files(
    files: arcforge_ui_egui::AppCopies,
) -> arcforge_platform_linux::wayland_drag::PreparedFiles {
    use arcforge_platform_linux::wayland_drag::{FileListDelivery, PreparedFiles};
    PreparedFiles {
        paths: files.paths().to_vec(),
        hand_off: Box::new(move |delivery| match delivery {
            FileListDelivery::Unsent => files.hand_off(),
            FileListDelivery::Sent => files.hand_off_published(),
        }),
    }
}

impl NativeShell {
    /// The user logs off, restarts or shuts down, and the system does not wait
    /// for a question. On Linux the session gives no such notice.
    pub(crate) fn session_ends(&self) -> bool {
        #[cfg(target_os = "macos")]
        return arcforge_platform_macos::session_ends();
        #[cfg(windows)]
        return self
            .session_end
            .as_ref()
            .is_some_and(arcforge_platform_windows::SessionEnd::is_ending);
        #[cfg(not(any(target_os = "macos", windows)))]
        false
    }

    /// Whether menu commands wait for the window's interface pass, and
    /// whether one of them needs the window on the screen.
    #[cfg(target_os = "macos")]
    pub(crate) fn waiting_commands(&self) -> Option<bool> {
        let new = self.inner.as_ref()?.waiting_commands();
        let held = self.after_click.waiting();
        if held.is_empty() {
            return new;
        }
        let needs_window = held
            .iter()
            .any(arcforge_platform_macos::Command::needs_window);
        Some(needs_window || new == Some(true))
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn forget_commands(&mut self) {
        self.after_click.forget();
        if let Some(shell) = &self.inner {
            shell.forget_commands();
        }
    }

    /// Whether the menu bar sends its commands to this window.
    #[cfg(target_os = "macos")]
    pub(crate) fn shows_menus(&self) -> bool {
        self.inner.as_ref().is_some_and(|shell| shell.shows_menus())
    }

    /// Let the menu bar send its commands to this window. False before the
    /// window has been on the screen.
    #[cfg(target_os = "macos")]
    pub(crate) fn show_menus(&self) -> bool {
        self.inner
            .as_ref()
            .map(|shell| shell.show_menus())
            .is_some()
    }

    #[cfg(windows)]
    pub(crate) fn bind_archive_window(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        frame: &eframe::Frame,
    ) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};

        if let Ok(handle) = frame.window_handle()
            && let RawWindowHandle::Win32(handle) = handle.as_raw()
            && self.archive_owner != Some(handle.hwnd.get())
        {
            self.archive_owner = Some(handle.hwnd.get());
            crate::applications::bind_desktop_window(workspace, handle.hwnd.get());
        }
    }

    #[cfg(windows)]
    pub(crate) fn windows_caption_is_integrated(&self) -> bool {
        self.title_bar.is_some()
    }

    /// Whether the user is moving or resizing the main window by its frame.
    #[cfg(not(target_os = "macos"))]
    pub(crate) fn window_moving(&self) -> bool {
        #[cfg(windows)]
        {
            if let Some(band) = &self.title_bar {
                return band.moving();
            }
            self.archive_owner
                .is_some_and(arcforge_platform_windows::system_frame_moving)
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    #[cfg(any(not(target_os = "macos"), feature = "native-capture"))]
    pub(crate) fn request_inner_size(
        &self,
        context: &eframe::egui::Context,
        size: eframe::egui::Vec2,
    ) {
        #[cfg(windows)]
        if let Some(band) = &self.title_bar {
            let pixels = size * context.pixels_per_point();
            if band.resize_client(pixels.x.round() as i32, pixels.y.round() as i32) {
                return;
            }
        }
        context.send_viewport_cmd(eframe::egui::ViewportCommand::InnerSize(size));
    }

    #[cfg(feature = "native-capture")]
    pub(crate) fn set_context_menu_dismiss(&mut self, dismiss: std::rc::Rc<MenuDismiss>) {
        self.menu_dismiss = Some(dismiss);
    }

    #[cfg(all(windows, feature = "native-capture"))]
    pub(crate) fn set_open_with_inspector(
        &mut self,
        inspector: impl Fn(arcforge_platform_windows::MenuBitmapEvidence) + 'static,
    ) {
        self.open_with_inspector = Some(std::rc::Rc::new(inspector));
    }

    /// The dismiss check for the next native context menu.
    #[cfg(any(target_os = "macos", windows))]
    fn menu_dismiss(&self) -> Option<Box<dyn Fn() -> bool>> {
        #[cfg(feature = "native-capture")]
        if let Some(make) = &self.menu_dismiss {
            return Some(make());
        }
        None
    }

    /// Release pointer buttons still held by egui after a native menu or
    /// drag session takes ownership of the gesture. Release outside the
    /// window to avoid a click and restore the last pointer position.
    pub(crate) fn feed_input(
        &mut self,
        context: &eframe::egui::Context,
        input: &mut eframe::egui::RawInput,
    ) {
        #[cfg(windows)]
        discard_system_menu_input(&mut input.events);
        #[cfg(any(target_os = "macos", windows))]
        {
            use eframe::egui::{Event, Modifiers, PointerButton, pos2};
            #[cfg(target_os = "macos")]
            let took_release = std::mem::take(&mut self.native_tracking_took_release);
            #[cfg(windows)]
            let took_release = self
                .archive_drag
                .as_ref()
                .is_some_and(|drag| drag.take_pointer_release());
            if !took_release {
                return;
            }
            let (held, back) = context.input(|state| {
                let held: Vec<PointerButton> = [
                    PointerButton::Primary,
                    PointerButton::Secondary,
                    PointerButton::Middle,
                ]
                .into_iter()
                .filter(|button| !cfg!(windows) || *button == PointerButton::Primary)
                .filter(|button| state.pointer.button_down(*button))
                .collect();
                (held, state.pointer.latest_pos())
            });
            if held.is_empty() {
                return;
            }
            let away = pos2(-10_000.0, -10_000.0);
            let mut events = vec![Event::PointerMoved(away)];
            events.extend(held.into_iter().map(|button| Event::PointerButton {
                pos: away,
                button,
                pressed: false,
                modifiers: Modifiers::NONE,
            }));
            events.push(back.map_or(Event::PointerGone, Event::PointerMoved));
            input.events.splice(0..0, events);
        }
        // egui follows the system appearance from this value; winit leaves
        // it empty on X11 and Wayland.
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        match self.color_scheme.load(std::sync::atomic::Ordering::Relaxed) {
            1 => input.system_theme = Some(eframe::egui::Theme::Light),
            2 => input.system_theme = Some(eframe::egui::Theme::Dark),
            _ => {}
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = (context, input);
    }

    /// Install once, then deliver native intents before rendering the workspace.
    pub(crate) fn before_frame(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &eframe::egui::Context,
        frame: &eframe::Frame,
    ) {
        #[cfg(target_os = "linux")]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            workspace.set_native_archive_drag_attached(frame.window_handle().is_ok_and(|handle| {
                matches!(
                    handle.as_raw(),
                    RawWindowHandle::Wayland(_)
                        | RawWindowHandle::Xlib(_)
                        | RawWindowHandle::Xcb(_)
                )
            }));
        }
        #[cfg(target_os = "macos")]
        {
            self.apply_motion_preference(context, arcforge_platform_macos::reduce_motion());
            workspace.set_increased_contrast(arcforge_platform_macos::increase_contrast());
            workspace.set_native_pane_scrollbars_always_visible(
                arcforge_platform_macos::persistent_scrollbars(),
            );
        }
        #[cfg(windows)]
        {
            use arcforge_platform_windows::MenuAppearance;
            use eframe::egui::{Color32, Theme};

            self.apply_motion_preference(context, arcforge_platform_windows::reduce_motion());
            workspace.set_native_open_path_attached(true);
            self.extraction_window.attach(workspace);
            // Let an already posted Cancel reach the worker before drawing
            // the workspace drains any ready destination review.
            self.extraction_window.poll_progress(workspace, context);
            self.finish_windows_open_path(workspace, context);
            let contrast = arcforge_platform_windows::system_contrast_colors();
            if let Some(band) = &self.title_bar {
                band.set_light_caption(contrast.is_none() && context.theme() == Theme::Light);
            }
            workspace.set_system_contrast(contrast.map(|colors| {
                let rgb = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
                arcforge_ui_egui::SystemContrast {
                    window: rgb(colors.window),
                    window_text: rgb(colors.window_text),
                    control: rgb(colors.control),
                    control_text: rgb(colors.control_text),
                    selection: rgb(colors.selection),
                    selected_text: rgb(colors.selected_text),
                    disabled_text: rgb(colors.disabled_text),
                    hyperlink: rgb(colors.hyperlink),
                    caption_text: rgb(colors.caption_text),
                    inactive_caption_text: rgb(colors.inactive_caption_text),
                }
            }));
            let menu = if contrast.is_some() {
                MenuAppearance::System
            } else if context.theme() == Theme::Dark {
                MenuAppearance::Dark
            } else {
                MenuAppearance::Light
            };
            if self.menu_appearance != Some(menu) {
                let first = self.menu_appearance.is_none();
                self.menu_appearance = Some(menu);
                if !arcforge_platform_windows::set_menu_appearance(menu) && first {
                    eprintln!(
                        "arcforge: this Windows build cannot choose the context menus' appearance"
                    );
                }
            }
            self.service_windows_menu(workspace, context, frame, contrast.is_none());
        }
        #[cfg(target_os = "macos")]
        {
            if !self.attempted {
                self.attempted = true;
                let repaint = context.clone();
                self.archive_drag =
                    arcforge_platform_macos::ArchiveDrag::attach(frame, move || {
                        repaint.request_repaint()
                    });
                workspace.set_native_archive_drag_attached(self.archive_drag.is_some());
                let repaint = context.clone();
                // A capture build can simulate a failed attach to record the
                // fallback (#664).
                #[cfg(feature = "native-capture")]
                let injected = std::env::var_os("ARCFORGE_CAPTURE_SHELL_FAILURE").is_some();
                #[cfg(not(feature = "native-capture"))]
                let injected = false;
                let attached = if injected {
                    Err(arcforge_platform_macos::AttachError::WindowNotFound)
                } else {
                    let edition = arcforge_platform_macos::Edition {
                        name: Some(workspace.about_edition()),
                        application: workspace.edition().variant.application_name(),
                        command_line_tool: workspace.edition().variant.installs_command_line_tool()
                            && arcforge_platform_macos::own_bundle().is_some(),
                        spotlight_importer: workspace
                            .edition()
                            .variant
                            .installs_command_line_tool()
                            && arcforge_platform_macos::own_bundle().is_some(),
                        offers: &|command| offers(workspace, command),
                    };
                    let viewport = context.viewport_id();
                    arcforge_platform_macos::NativeShell::attach_document(
                        frame,
                        edition,
                        viewport == eframe::egui::ViewportId::ROOT,
                        move || {
                            repaint.request_repaint_of(viewport);
                            // The first window acts for one that is not seen.
                            repaint.request_repaint_of(eframe::egui::ViewportId::ROOT);
                        },
                    )
                };
                match attached {
                    Ok(shell) => {
                        let register = shell.preview_window_registration();
                        workspace.set_native_preview_window(move |context| {
                            eframe::with_immediate_window_handle(context.viewport_id(), &register);
                        });
                        self.inner = Some(shell);
                        workspace.set_native_toolbar_attached(true);
                        workspace.set_native_filename_review_attached(true);
                        workspace.set_native_extraction_form_attached(true);
                        workspace.set_native_extraction_conflicts_attached(true);
                        workspace.set_native_extraction_progress_attached(true);
                        const DISCLOSURE_PIXELS: u16 = 32;
                        if let Some(icons) =
                            arcforge_platform_macos::disclosure_icons(DISCLOSURE_PIXELS)
                        {
                            workspace.set_native_disclosure_icons(
                                context,
                                usize::from(DISCLOSURE_PIXELS),
                                icons,
                            );
                        }
                        workspace.set_native_context_menus(true);
                    }
                    Err(error) => {
                        // Finder starts the app without a visible stderr, so
                        // the workspace also tells the user and records the
                        // reason for Copy Diagnostics.
                        eprintln!("arcforge: native macOS shell unavailable: {error}");
                        // 28 points is the title bar since macOS 11, for
                        // a thread AppKit does not count as main.
                        let title_bar = arcforge_platform_macos::title_bar_height().unwrap_or(28.0);
                        workspace.report_native_shell_failure(&error.to_string(), title_bar as f32);
                    }
                }
            }
            if let Some(shell) = &self.inner {
                let zoom = context.zoom_factor().max(0.01);
                workspace.set_native_text_editing(shell.is_editing_text());
                workspace.set_native_files_search_focused(shell.files_search_focused());
                workspace.set_native_keyboard_navigation(shell.keyboard_navigation());
                workspace.set_native_titlebar_inset(shell.content_top_inset() / zoom);
                workspace.set_native_workspace_colors(shell.workspace_colors().map(|colors| {
                    use eframe::egui::Color32;
                    let color = |[r, g, b, a]: [u8; 4]| Color32::from_rgba_unmultiplied(r, g, b, a);
                    arcforge_ui_egui::NativeWorkspaceColors {
                        list_text: color(colors.list_text),
                        selected_background: color(colors.selected_background),
                        selected_text: color(colors.selected_text),
                        disclosure: color(colors.disclosure),
                        separator: color(colors.separator),
                    }
                }));
                if workspace.take_filter_search_reset() {
                    shell.clear_archive_search();
                }
                let commands = self
                    .after_click
                    .take(shell.drain_commands(), acts_on_rows, context);
                for command in commands {
                    match command {
                        arcforge_platform_macos::Command::FocusSearch => shell.focus_search(),
                        arcforge_platform_macos::Command::ShareArchive => workspace
                            .request_macos_share(
                                context,
                                &mut self.share,
                                arcforge_platform_macos::ShareFile::bind,
                            ),
                        arcforge_platform_macos::Command::LeaveSearch => {
                            shell.focus_workspace_view();
                            workspace.set_native_text_editing(shell.is_editing_text());
                            workspace.set_native_files_search_focused(shell.files_search_focused());
                            workspace.leave_search(context);
                        }
                        arcforge_platform_macos::Command::LeaveControl { control, forward } => {
                            shell.focus_workspace_view();
                            workspace.set_native_text_editing(shell.is_editing_text());
                            workspace.set_native_files_search_focused(shell.files_search_focused());
                            workspace.leave_native_control(
                                workspace_control(control),
                                forward,
                                context,
                            );
                        }
                        arcforge_platform_macos::Command::SwipeHistory { back } => {
                            workspace.navigate_with_pointer_history(back, context);
                        }
                        arcforge_platform_macos::Command::OpenArchivePathLevel(level) => {
                            workspace.open_archive_path_level(level, context);
                        }
                        arcforge_platform_macos::Command::FilenameReview(action) => {
                            workspace.answer_native_filename_review(
                                filename_review_action(action),
                                context,
                            );
                        }

                        arcforge_platform_macos::Command::CancelExtractionProgress(serial) => {
                            workspace.cancel_native_extraction_progress(serial, context);
                        }
                        arcforge_platform_macos::Command::BackgroundExtractionProgress(serial) => {
                            workspace.background_native_extraction_progress(serial, context);
                        }
                        arcforge_platform_macos::Command::ExtractionConflict { serial, intent } => {
                            workspace.answer_native_extraction_conflict(
                                serial,
                                extraction_conflict_action(intent),
                                context,
                            );
                        }
                        arcforge_platform_macos::Command::ExtractionForm { serial, action } => {
                            if let Some(action) = extraction_form_action(action) {
                                workspace.answer_native_extraction_form(serial, action, context);
                            }
                        }
                        arcforge_platform_macos::Command::OpenPdfInQuickLook => {
                            workspace.open_pdf_in_quick_look(context);
                        }
                        arcforge_platform_macos::Command::ContextMenuChoice(choice) => {
                            workspace.answer_context_menu(choice, context);
                        }
                        arcforge_platform_macos::Command::ArchiveFolder(id, item) => {
                            use arcforge_platform_macos::FolderItem;
                            use arcforge_ui_egui::WorkspaceCommand;
                            // The menu may be older than the list.
                            let folders = workspace.open_archive_folders();
                            let folder = folders.iter().find(|folder| folder.key.id == id);
                            let command = folder.and_then(|folder| {
                                let key = folder.key.clone();
                                Some(match item {
                                    FolderItem::Show => WorkspaceCommand::OpenMountedFolder(key),
                                    FolderItem::Eject => WorkspaceCommand::UnmountArchive(key),
                                    FolderItem::StopRead => WorkspaceCommand::StopFolderRead(
                                        key,
                                        folder.read.as_ref()?.entry,
                                    ),
                                })
                            });
                            if let Some(command) = command {
                                workspace.dispatch_command(command, context);
                            }
                        }
                        arcforge_platform_macos::Command::OpenRecentArchive(path) => {
                            workspace.open_recent_archive(path, context);
                        }
                        arcforge_platform_macos::Command::RemoveRecentArchive(path) => {
                            workspace.change_recent_archives(
                                arcforge_core::settings::RecentArchiveChange::Removed(path),
                                context,
                            );
                        }
                        arcforge_platform_macos::Command::ClearRecentArchives => {
                            workspace.change_recent_archives(
                                arcforge_core::settings::RecentArchiveChange::Cleared,
                                context,
                            );
                        }
                        arcforge_platform_macos::Command::OpenPathAnswered { draft, accepted } => {
                            workspace.answer_native_open_path(draft.into(), accepted, context);
                        }
                        command => {
                            if let Some(command) = workspace_command(command) {
                                workspace.dispatch_command(command, context);
                            }
                        }
                    }
                }
                if workspace.take_render_view_request() {
                    shell.focus_workspace_view();
                    workspace.set_native_text_editing(shell.is_editing_text());
                    workspace.set_native_files_search_focused(shell.files_search_focused());
                }
            }
        }
        #[cfg(windows)]
        if let Some(choice) = self.menu_answer.take() {
            workspace.answer_context_menu(choice, context);
        }
        #[cfg(windows)]
        workspace.set_windows_open_heading(self.open_heading.get());
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        {
            use arcforge_platform_linux::AppearanceChange;
            use std::sync::atomic::Ordering::Relaxed;

            self.apply_motion_preference(context, self.desktop_reduce_motion.load(Relaxed));
            if !self.watching_appearance {
                self.watching_appearance = true;
                let scheme = self.color_scheme.clone();
                let reduce_motion = self.desktop_reduce_motion.clone();
                let repaint = context.clone();
                let started = arcforge_platform_linux::watch_appearance(move |change| {
                    match change {
                        AppearanceChange::ColorScheme(color_scheme) => {
                            let value = if color_scheme.is_dark() { 2 } else { 1 };
                            scheme.store(value, Relaxed);
                        }
                        AppearanceChange::ReduceMotion(reduce) => {
                            reduce_motion.store(reduce, Relaxed);
                        }
                    }
                    repaint.request_repaint();
                });
                if let Err(error) = started {
                    eprintln!("arcforge: cannot follow desktop appearance settings: {error}");
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (workspace, context, frame);
    }

    #[cfg(any(
        target_os = "macos",
        windows,
        target_os = "linux",
        target_os = "freebsd"
    ))]
    fn apply_motion_preference(&mut self, context: &eframe::egui::Context, reduce_motion: bool) {
        if self.reduce_motion != reduce_motion
            || (reduce_motion && context.global_style().animation_time != 0.0)
        {
            self.reduce_motion = reduce_motion;
            let duration = if reduce_motion {
                0.0
            } else {
                arcforge_ui_egui::pane_animation_time()
            };
            context.all_styles_mut(|style| style.animation_time = duration);
        }
    }

    #[cfg(windows)]
    fn service_windows_menu(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &eframe::egui::Context,
        frame: &eframe::Frame,
        standard_colors: bool,
    ) {
        use arcforge_platform_windows::{DesktopMenuBar, TitleBar};
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};

        let owner_window = || {
            let handle = frame.window_handle().ok()?;
            if let RawWindowHandle::Win32(handle) = handle.as_raw() {
                Some(handle.hwnd.get())
            } else {
                None
            }
        };
        let mut attach_standard_menu = false;
        if !std::mem::replace(&mut self.desktop_menu_attempted, true)
            && let Some(owner) = owner_window()
        {
            self.session_end = arcforge_platform_windows::SessionEnd::attach(owner);
            self.archive_drag = arcforge_platform_windows::ArchiveDrag::attach(owner);
            workspace.set_native_archive_drag_attached(self.archive_drag.is_some());
            let repaint = context.clone();
            // Non-client hover and capture events arrive between egui passes.
            // Remember which document owns this frame, including secondary ones.
            let viewport = context.viewport_id();
            self.title_bar = TitleBar::attach(owner, move || repaint.request_repaint_of(viewport));
            attach_standard_menu = self.title_bar.is_none();
        }
        // A logoff waits for the user while closing would ask about changes.
        if let Some(session) = &self.session_end {
            session.set_unsaved_changes(workspace.has_unsaved_changes());
        }
        if let Some(band) = &self.title_bar {
            if band.finish_startup_geometry(|| context.request_repaint()) {
                let mut size = band.metrics();
                if context.input(|input| input.viewport().fullscreen == Some(true)) {
                    // Keep the search and Alt/F10 native menu triggers. The
                    // borderless window has no system buttons to reserve.
                    size.caption_buttons_px = 0;
                    size.caption_height_px = 0;
                }
                let scale = context.pixels_per_point();
                if band.take_alt_tap() {
                    workspace.toggle_windows_menu_focus();
                }
                workspace.set_windows_title_bar(Some([
                    size.height_px as f32 / scale,
                    size.caption_buttons_px as f32 / scale,
                    size.caption_height_px as f32 / scale,
                ]));
                if let Some(buttons) =
                    band.caption_buttons(standard_colors && size.caption_buttons_px > 0)
                {
                    workspace.set_windows_caption_buttons(
                        buttons.maximized,
                        buttons.hovered,
                        buttons.pressed,
                    );
                }
                return;
            }
            self.title_bar = None;
            workspace.set_windows_title_bar(None);
            attach_standard_menu = true;
        }
        if attach_standard_menu && let Some(owner) = owner_window() {
            let repaint = context.clone();
            self.desktop_menu = DesktopMenuBar::attach(owner, move || repaint.request_repaint());
        }
        let Some(bar) = &self.desktop_menu else {
            return;
        };
        while let Some(index) = bar.take_command() {
            workspace.activate_desktop_menu(&self.desktop_menu_entries, index, context);
        }
        workspace.set_windows_menu_bar_attached(!self.desktop_menu_entries.is_empty());
    }

    #[cfg(windows)]
    pub(crate) fn service_windows_extraction_form(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &eframe::egui::Context,
        frame: &eframe::Frame,
    ) -> bool {
        self.extraction_window.service(workspace, context, frame)
    }

    #[cfg(all(windows, feature = "native-capture"))]
    pub(crate) fn windows_extraction_form_ids(&self) -> Option<(u64, u64)> {
        self.extraction_window.window_ids()
    }

    #[cfg(all(feature = "native-capture", any(target_os = "macos", windows)))]
    pub(crate) fn extraction_progress_window_ids(&self) -> Option<(u64, u64)> {
        #[cfg(target_os = "macos")]
        {
            let (window, owner) = self.inner.as_ref()?.extraction_progress_window_numbers()?;
            Some((u64::try_from(window).ok()?, u64::try_from(owner).ok()?))
        }
        #[cfg(windows)]
        self.extraction_window.progress_window_ids()
    }

    #[cfg(all(target_os = "macos", feature = "native-capture"))]
    pub(crate) fn capture_cancel_extraction_progress(&self, window: u64) -> bool {
        isize::try_from(window).ok().is_some_and(|window| {
            self.inner
                .as_ref()
                .is_some_and(|shell| shell.capture_cancel_extraction_progress(window))
        })
    }

    #[cfg(all(target_os = "macos", feature = "native-capture"))]
    pub(crate) fn capture_background_extraction_progress(&self, window: u64) -> bool {
        isize::try_from(window).ok().is_some_and(|window| {
            self.inner
                .as_ref()
                .is_some_and(|shell| shell.capture_background_extraction_progress(window))
        })
    }

    #[cfg(all(windows, feature = "native-capture"))]
    pub(crate) fn windows_extraction_conflict_ids(&self) -> Option<(u64, u64)> {
        self.extraction_window.conflict_window_ids()
    }

    /// Update the extraction sheets before presenting another owned window.
    #[cfg(target_os = "macos")]
    pub(crate) fn sync_extraction_sheets(&self, workspace: &ArchiveWorkspace) {
        use arcforge_platform_macos::{
            ExtractionForm, ExtractionPolicyControl, ExtractionProgressForm,
        };
        use arcforge_ui_egui::ExtractionPolicy;
        let Some(shell) = &self.inner else {
            return;
        };
        let progress = workspace.native_extraction_progress();
        if progress.is_none() {
            shell.update_extraction_progress(None);
        }
        let Some(view) = workspace.native_extraction_form() else {
            shell.update_extraction_form(None);
            if let Some(progress) = &progress {
                shell.update_extraction_conflicts(None);
                shell.update_extraction_progress(Some(ExtractionProgressForm {
                    serial: progress.serial,
                    heading: progress.heading,
                    destination: &progress.destination,
                    phase: &progress.phase,
                    fraction: progress.fraction,
                    counts: progress.counts.as_deref(),
                    item: progress.item.as_deref(),
                    notice: progress.notice,
                    can_cancel: progress.can_cancel,
                    can_background: progress.can_background,
                }));
            } else {
                sync_extraction_conflicts(shell, workspace);
            }
            return;
        };
        shell.update_extraction_conflicts(None);
        let policies: Vec<_> = view
            .policies
            .iter()
            .map(|policy| ExtractionPolicyControl {
                slot: match policy.policy {
                    ExtractionPolicy::ExistingFile => 0,
                    ExtractionPolicy::ExistingFolder => 1,
                    ExtractionPolicy::DuplicateName => 2,
                },
                title: policy.title,
                choices: &policy.choices,
                selected: policy.selected,
            })
            .collect();
        shell.update_extraction_form(Some(ExtractionForm {
            filter_active: view.filter_active,
            can_filter: view.can_filter,
            can_choose_after: view.can_choose_after,
            after: view
                .after
                .map(|choices| arcforge_platform_macos::ExtractionAfter {
                    reveal: choices.reveal,
                    notify: choices.notify,
                    programs: choices.programs,
                }),
            filter: view
                .filter
                .as_ref()
                .map(|filter| arcforge_platform_macos::ExtractionFilter {
                    names: &filter.names,
                    selected: filter.selected,
                    include: &filter.include,
                    exclude: &filter.exclude,
                }),
            expanded: view.expanded,
            serial: view.serial,
            title: &view.title,
            parent: &view.parent,
            parent_name: &view.parent_name,
            all: view.all,
            selected: view.selected,
            total: view.total,
            new_folder: view.new_folder,
            folder_name: &view.folder_name,
            flatten: view.flatten,
            skip_empty_folders: view.skip_empty_folders,
            keep_download_mark: view.keep_download_mark,
            show_limits: view.show_limits,
            policies: &policies,
            note: &view.note,
            folder_error: view.folder_error,
            limits: &view.limits,
            action: view.action,
            can_continue: view.can_continue,
        }));
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn poll_linux_extraction_progress(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &eframe::egui::Context,
    ) {
        self.extraction_progress.poll(workspace, context);
    }

    /// Keep the helper in sync while the root window skips painting.
    #[cfg(target_os = "linux")]
    pub(crate) fn sync_linux_extraction_progress(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &eframe::egui::Context,
        frame: &eframe::Frame,
    ) {
        self.extraction_progress.update(workspace, context, frame);
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn linux_extraction_progress_active(&self) -> bool {
        self.extraction_progress.active()
    }

    #[cfg(all(target_os = "linux", feature = "native-capture"))]
    pub(crate) fn linux_extraction_progress_pid(&self) -> Option<u32> {
        self.extraction_progress.capture_pid()
    }

    pub(crate) fn after_frame(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &eframe::egui::Context,
        frame: &eframe::Frame,
    ) {
        #[cfg(target_os = "macos")]
        {
            let _ = frame;
            let outside = self
                .archive_drag
                .as_ref()
                .is_some_and(|drag| drag.has_outside_drag());
            if !outside {
                workspace.prepare_drag_file_urls(context);
            }
            if let Some(drag) = &mut self.archive_drag
                && outside
                && let Some((items, ended, work)) = workspace.prepare_native_archive_drag(context)
            {
                let items = items
                    .into_iter()
                    .map(|item| {
                        use arcforge_platform_macos::PromiseDelivery;
                        use arcforge_ui_egui::MacPromiseDelivery;

                        arcforge_platform_macos::FilePromise {
                            name: item.name,
                            directory: item.directory,
                            write: std::sync::Arc::new(move |path, renamed| {
                                (item.write)(path, renamed).map(|result| match result {
                                    MacPromiseDelivery::Written => PromiseDelivery::Written,
                                    MacPromiseDelivery::Cancelled => PromiseDelivery::Cancelled,
                                })
                            }),
                            open: item.open,
                            immediate: item.immediate,
                            claimed: item.claimed,
                        }
                    })
                    .collect();
                let repaint = context.clone();
                if drag.start(items, move || repaint.request_repaint(), ended) {
                    workspace.native_archive_drag_started(work, context);
                    self.native_tracking_took_release = true;
                }
            }
            if let Some(shell) = &self.inner {
                let state = workspace.toolbar_state();
                sync_filename_review(shell, workspace);
                if let Some(draft) = workspace.native_open_path_draft() {
                    shell.show_open_path(draft.to_str().unwrap_or_default());
                }
                if let Some((rect, folders, file)) = workspace.native_archive_path() {
                    let zoom = context.zoom_factor();
                    let bounds = [rect.left(), rect.top(), rect.width(), rect.height()]
                        .map(|point| f64::from(point * zoom));
                    use arcforge_platform_macos::{ArchivePathItem, PathIcon};
                    use arcforge_ui_egui::ArchivePathLevel;
                    let parts = folders
                        .into_iter()
                        .map(|level| match level {
                            ArchivePathLevel::Archive(label) => (label, PathIcon::Archive),
                            ArchivePathLevel::Folder(label) => (label, PathIcon::Folder),
                        })
                        .chain(file.map(|label| (label, PathIcon::File)))
                        .map(|(label, icon)| {
                            let name =
                                (!matches!(icon, PathIcon::Folder)).then_some(label.as_str());
                            ArchivePathItem {
                                rgba: workspace.native_path_artwork(name),
                                label,
                                icon,
                            }
                        })
                        .collect();
                    shell.update_archive_path(
                        Some(bounds),
                        parts,
                        workspace.native_archive_selection(),
                        workspace.native_copy_notice(),
                    );
                } else {
                    shell.update_archive_path(None, Vec::new(), None, None);
                }
                let zoom = context.zoom_factor().max(0.01);
                let files_controls =
                    workspace
                        .native_files_controls()
                        .map(|(rect, query, refresh)| {
                            let bounds = [rect.left(), rect.top(), rect.width(), rect.height()]
                                .map(|point| f64::from(point * zoom));
                            (bounds, query, refresh)
                        });
                shell.update_files_controls(files_controls);
                workspace.try_focus_native_files_search(context, || shell.focus_files_search());
                let overlay_bounds = |rect: eframe::egui::Rect| {
                    [rect.left(), rect.top(), rect.width(), rect.height()]
                        .map(|point| f64::from(point * zoom))
                };
                if workspace.preview_window_title().is_none() {
                    shell.clear_preview_window();
                }
                shell.update_pdf_preview_control(
                    workspace.native_pdf_preview_control(),
                    workspace.showing_prepared_pdf(),
                );
                if let Some(preview) = workspace.native_quick_look() {
                    let file = preview.file;
                    let anchor = preview.anchor.map(overlay_bounds);
                    if self
                        .quick_look_file
                        .as_ref()
                        .is_some_and(|current| std::sync::Arc::ptr_eq(current, file))
                    {
                        if !shell.update_quick_look(anchor, preview.focus) {
                            shell.close_quick_look();
                            self.quick_look_file = None;
                            workspace.native_quick_look_closed(context);
                        }
                    } else if !preview.from_preview_window || shell.preview_window_is_key() {
                        shell.close_quick_look();
                        self.quick_look_file = None;
                        if shell.show_quick_look(
                            file.path(),
                            file.title(),
                            anchor,
                            file.clone(),
                            preview.from_preview_window,
                        ) {
                            self.quick_look_file = Some(std::sync::Arc::clone(file));
                        } else {
                            workspace.native_quick_look_unavailable(context);
                        }
                    }
                } else if self.quick_look_file.is_some() {
                    shell.close_quick_look();
                    self.quick_look_file = None;
                }
                shell.update_inspector_preview(
                    workspace.native_preview_control().map(overlay_bounds),
                );
                shell.update_inspector_hex_copy(
                    workspace.native_hex_copy_control().map(overlay_bounds),
                );
                shell.update_inspector_metadata(
                    workspace
                        .native_metadata_control()
                        .map(|(rect, expanded)| (overlay_bounds(rect), expanded)),
                    workspace.native_encoding_control().map(overlay_bounds),
                );
                let startup_controls = workspace
                    .native_startup_controls()
                    .map(|place| place.map(overlay_bounds));
                let enabled = if state.collecting {
                    [state.can_toggle_collect, state.can_create_from_collection]
                } else {
                    [state.can_open, state.can_open]
                };
                shell.update_startup_controls(startup_controls, enabled, state.collecting);
                let pane_widths = workspace
                    .native_side_pane_widths()
                    .map(|width| f64::from(width * zoom));
                let edition = workspace.edition();
                if self.offered.replace(edition) != Some(edition) {
                    shell.update_offers(&|command| offers(workspace, command));
                }
                shell.update(
                    &native_state(state, workspace, zoom, context.text_edit_focused()),
                    pane_widths,
                );
                if let Some(file) = workspace.take_macos_share(&mut self.share) {
                    shell.show_archive_sharing(&file);
                }
                workspace.enter_native_control(context, |control| {
                    shell.focus_control(shell_control(control))
                });
                if let Some(menu) = workspace.take_context_menu() {
                    shell.show_context_menu(
                        &mac_menu(&menu.entries),
                        (
                            f64::from(menu.anchor.x * zoom),
                            f64::from(menu.anchor.y * zoom),
                        ),
                        self.menu_dismiss(),
                    );
                    self.native_tracking_took_release = true;
                    context.request_repaint();
                }
            }
        }
        #[cfg(windows)]
        if let Some(drag) = &self.archive_drag {
            drag.poll_transfer();
        }
        #[cfg(windows)]
        if let Some(drag) = &self.archive_drag
            && workspace.has_native_archive_drag_payload(context)
        {
            use arcforge_platform_windows::{
                DropCompletion, PreparedDrop, VirtualContent, VirtualFile,
            };
            if drag.wants_outside_drag()
                && let Some((request, work)) = workspace.prepare_windows_archive_drag(context)
            {
                use arcforge_ui_egui::DropOutcome;
                let arcforge_ui_egui::WindowsArchiveDragRequest {
                    verify,
                    describe,
                    stage,
                    open,
                    explorer_copies,
                    cancel,
                    stopped,
                    writing,
                    complete,
                } = request;
                let repaint = context.clone();
                // One receiver takes the drop, so only one side runs `open`.
                let open = std::sync::Arc::new(std::sync::Mutex::new(Some(open)));
                let for_app = std::sync::Arc::clone(&open);
                fn take<T>(slot: &std::sync::Mutex<Option<T>>) -> Result<T, String> {
                    slot.lock()
                        .ok()
                        .and_then(|mut slot| slot.take())
                        .ok_or_else(|| "The dropped files were already written".to_owned())
                }
                if drag.queue(
                    (
                        move || {
                            if !explorer_copies {
                                return stage().map(|drop| {
                                    PreparedDrop::staged(drop.paths, move || {
                                        drop.staging
                                            .retain_published()
                                            .map_err(|error| error.to_string())
                                    })
                                });
                            }
                            // Explorer may start an app with these paths; the
                            // copies are recorded then and removed otherwise.
                            let mut copies = take(&open)?(true)?;
                            copies.prepare_explorer_handoff()?;
                            Ok(PreparedDrop::unless_copied(
                                copies.paths().to_vec(),
                                move || copies.hand_off_published(),
                            ))
                        },
                        move || {
                            describe().map(|files| {
                                files
                                    .into_iter()
                                    .map(|file| {
                                        let contents = file.contents.map(|load| {
                                            let adapted: std::sync::Arc<
                                                dyn Fn() -> Result<VirtualContent, String>
                                                    + Send
                                                    + Sync,
                                            > = std::sync::Arc::new(move || {
                                                load().map(|(reader, length)| {
                                                    VirtualContent::new(reader, length)
                                                })
                                            });
                                            adapted
                                        });
                                        VirtualFile {
                                            name: file.name,
                                            size: file.size,
                                            modified_utc: file.modified_utc,
                                            contents,
                                        }
                                    })
                                    .collect()
                            })
                        },
                        verify,
                    ),
                    // Recorded before the app gets the paths, so that the
                    // copies stay and are watched.
                    move || {
                        let copies = take(&for_app)?(false)?;
                        let prepared = PreparedDrop::kept(copies.paths().to_vec())?;
                        copies.hand_off()?;
                        Ok(prepared)
                    },
                    (cancel, stopped),
                    writing,
                    move || repaint.has_requested_repaint(),
                    move |result| {
                        complete(match result {
                            DropCompletion::Copied => Ok(DropOutcome::Copied),
                            DropCompletion::Published => Ok(DropOutcome::Published),
                            DropCompletion::Canceled => Ok(DropOutcome::Canceled),
                            DropCompletion::Failed(error) => Err(error),
                        })
                    },
                ) {
                    workspace.native_archive_drag_started(work, context);
                }
            } else {
                // A captured pointer can leave the window between winit events.
                context.request_repaint_after(std::time::Duration::from_millis(16));
            }
        }
        #[cfg(target_os = "linux")]
        self.start_linux_archive_drag(workspace, context, frame);
        #[cfg(windows)]
        self.present_windows_open_path(workspace, context, frame);
        #[cfg(windows)]
        if let Some(menu) = workspace.take_context_menu() {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let owner = frame
                .window_handle()
                .ok()
                .and_then(|handle| match handle.as_raw() {
                    RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
                    _ => None,
                });
            match owner {
                Some(owner) => {
                    // Client pixels: egui points times the window's scale.
                    let scale = context.pixels_per_point();
                    let answer = self.menu_answer.clone();
                    let repaint = context.clone();
                    #[cfg(feature = "native-capture")]
                    let requested = (context.cumulative_pass_nr(), std::time::Instant::now());
                    #[cfg(feature = "native-capture")]
                    eprintln!(
                        "arcforge native capture: menu requested pass={}",
                        requested.0
                    );
                    #[cfg(feature = "winui")]
                    use crate::winui_trial::open_menu;
                    use arcforge_platform_windows::MenuTrigger;
                    #[cfg(not(feature = "winui"))]
                    use arcforge_platform_windows::open_menu;
                    let client_bounds = |rect: &eframe::egui::Rect| {
                        [rect.left(), rect.top(), rect.right(), rect.bottom()]
                            .map(|point| (point * scale).round() as i32)
                    };
                    let trigger = workspace
                        .windows_menu_heading()
                        .map(|(initial, headings)| {
                            let active = self.open_heading.clone();
                            let paint = context.clone();
                            MenuTrigger::Headings(arcforge_platform_windows::CaptionMenu {
                                initial,
                                headings: headings.iter().map(client_bounds).collect(),
                                changed: Box::new(move |index| {
                                    active.set(index);
                                    paint.request_repaint();
                                }),
                            })
                        })
                        .or_else(|| {
                            workspace
                                .windows_menu_trigger()
                                .map(|rect| MenuTrigger::Button(client_bounds(&rect)))
                        });
                    let request = arcforge_platform_windows::MenuRequest {
                        owner,
                        trigger,
                        items: windows_menu(&menu.entries, menu.show_shortcuts.then_some(context)),
                        point: (
                            (menu.anchor.x * scale).round() as i32,
                            (menu.anchor.y * scale).round() as i32,
                        ),
                        dismiss: self.menu_dismiss(),
                        #[cfg(feature = "native-capture")]
                        inspect_open_with: self.open_with_inspector.clone(),
                        wants_frame: Some({
                            let context = context.clone();
                            Box::new(move || context.has_requested_repaint())
                        }),
                        done: Box::new(move |choice| {
                            // Passes run while the menu was open show that
                            // the window kept painting under it.
                            #[cfg(feature = "native-capture")]
                            eprintln!(
                                "arcforge native capture: menu answered {choice:?} pass={} after={:?}",
                                repaint.cumulative_pass_nr(),
                                requested.1.elapsed()
                            );
                            answer.set(Some(choice));
                            repaint.request_repaint();
                        }),
                    };
                    if matches!(request.trigger, Some(MenuTrigger::Headings(_))) {
                        arcforge_platform_windows::open_menu(request);
                    } else {
                        open_menu(request);
                    }
                }
                None => workspace.answer_context_menu(None, context),
            }
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = frame;
        #[cfg(windows)]
        if let Some(band) = &self.title_bar {
            let (menu, search) = workspace.windows_title_inputs();
            let scale = context.pixels_per_point();
            band.set_input_bounds(
                (menu * scale).ceil() as i32,
                search.map(|[left, right]| {
                    [(left * scale).floor() as i32, (right * scale).ceil() as i32]
                }),
            );
        }
        #[cfg(windows)]
        if let Some(bar) = &mut self.desktop_menu {
            let menu = workspace.desktop_menus_for_input(context);
            if self.desktop_menu_entries != menu
                && bar.set_items(&windows_menu(&menu, Some(context)))
            {
                self.desktop_menu_entries = menu;
                context.request_repaint();
            }
        }
        // The title bar names the document and marks staged edits.
        #[cfg(not(target_os = "macos"))]
        {
            let title = workspace.portable_window_title();
            if title != self.title {
                context.send_viewport_cmd(eframe::egui::ViewportCommand::Title(title.clone()));
                self.title = title;
            }
        }
    }

    /// Start a native drag once the pointer leaves the window with the
    /// button held: the gesture inside the window moves entries.
    #[cfg(target_os = "linux")]
    fn start_linux_archive_drag(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &eframe::egui::Context,
        frame: &eframe::Frame,
    ) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};

        let outside = context.input(|input| {
            input.pointer.primary_down()
                && input
                    .pointer
                    .latest_pos()
                    .is_some_and(|point| !input.viewport_rect().contains(point))
        });
        if !outside {
            return;
        }
        let window = match frame.window_handle().map(|handle| handle.as_raw()) {
            Ok(RawWindowHandle::Xlib(handle)) => u32::try_from(handle.window).ok(),
            Ok(RawWindowHandle::Xcb(handle)) => Some(handle.window.get()),
            _ => None,
        };
        match window {
            Some(window) => self.start_x11_archive_drag(workspace, context, window),
            None => self.start_wayland_archive_drag(workspace, context, frame),
        }
    }

    #[cfg(target_os = "linux")]
    fn start_x11_archive_drag(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &eframe::egui::Context,
        window: u32,
    ) {
        use arcforge_platform_linux::x11_drag::{ArchiveDrag, Feedback, PlannedFiles, Request};
        use arcforge_ui_egui::DropFeedback;

        let Some((request, work)) = workspace.prepare_linux_archive_drag(context) else {
            return;
        };
        if self.x11_archive_drag.is_none() {
            match ArchiveDrag::spawn() {
                Ok(worker) => self.x11_archive_drag = Some(worker),
                Err(error) => {
                    (request.complete)(Err(error.to_string()));
                    return;
                }
            }
        }
        // X11 names the paths during motion and writes them after the
        // release, so it never writes early.
        let arcforge_ui_egui::LinuxArchiveDragRequest {
            plan,
            canceled,
            feedback,
            complete,
            early: _,
        } = request;
        let worker = self.x11_archive_drag.as_ref().unwrap();
        if worker.start(Request {
            window,
            plan: Box::new(move || {
                plan().map(|planned| {
                    let write = planned.write;
                    PlannedFiles {
                        paths: planned.paths,
                        write: Box::new(move || write().map(|files| files.map(linux_drop_files))),
                    }
                })
            }),
            canceled,
            feedback: Box::new(move |shown| {
                feedback(match shown {
                    Feedback::Copy => DropFeedback::Copy,
                    Feedback::Refused => DropFeedback::Refused,
                    Feedback::Ended => DropFeedback::Ended,
                });
            }),
            complete,
        }) {
            workspace.native_archive_drag_started(work, context);
        } else {
            self.x11_archive_drag = None;
        }
    }

    #[cfg(target_os = "linux")]
    fn start_wayland_archive_drag(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &eframe::egui::Context,
        frame: &eframe::Frame,
    ) {
        use arcforge_platform_linux::wayland_drag::{ArchiveDrag, Origin, Request};
        use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
        use winit::platform::wayland::WindowExtWayland;

        let Ok(display) = frame.display_handle() else {
            return;
        };
        let RawDisplayHandle::Wayland(display) = display.as_raw() else {
            return;
        };
        let display = display.display.as_ptr() as usize;
        let Some((request, work)) = workspace.prepare_linux_archive_drag(context) else {
            return;
        };
        let Some(origin) = frame
            .winit_window()
            .and_then(|window| window.claim_drag_origin())
        else {
            return;
        };
        if self.wayland_archive_drag.is_none() {
            match ArchiveDrag::spawn(origin.connection, move |surface, serial| {
                smithay_clipboard::drag_device(display, surface.clone(), serial)
                    .map_err(|error| error.to_string())
            }) {
                Ok(worker) => self.wayland_archive_drag = Some(worker),
                Err(error) => {
                    (request.complete)(Err(error.to_string()));
                    return;
                }
            };
        }
        // The compositor draws the drag's feedback.
        let arcforge_ui_egui::LinuxArchiveDragRequest {
            plan,
            canceled,
            feedback: _,
            complete,
            early,
        } = request;
        // Receivers can ask for the file list during motion. The worker
        // answers that request before release when `early` allows.
        let prepare = move || plan().and_then(|planned| (planned.write)());
        let worker = self.wayland_archive_drag.as_ref().unwrap();
        let trace = cfg!(feature = "native-capture")
            && std::env::var_os("ARCFORGE_PROBE_WAYLAND_DRAG").is_some();
        if worker.start(Request {
            origin: Origin {
                surface: origin.surface,
                serial: origin.serial,
            },
            prepare: Box::new(move || prepare().map(|files| files.map(linux_drop_files))),
            canceled,
            complete,
            trace,
            early,
        }) {
            if trace {
                eprintln!(
                    "wayland archive drag: claimed native press {}",
                    origin.serial
                );
            }
            workspace.native_archive_drag_started(work, context);
        } else {
            self.wayland_archive_drag = None;
        }
    }

    #[cfg(windows)]
    fn present_windows_open_path(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &eframe::egui::Context,
        frame: &eframe::Frame,
    ) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};

        if self.open_path_dialog.is_some() {
            return;
        }
        let Some(draft) = workspace.native_open_path_draft() else {
            return;
        };
        let Ok(handle) = frame.window_handle() else {
            workspace.fail_native_open_path("the archive window is unavailable");
            context.request_repaint();
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            workspace.fail_native_open_path("the archive window has no Win32 handle");
            context.request_repaint();
            return;
        };
        let owner = handle.hwnd.get();
        let draft = draft.to_owned();
        let repaint = context.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        match std::thread::Builder::new()
            .name("arcforge-open-path".into())
            .spawn(move || {
                let answer = arcforge_platform_windows::open_path(owner, &draft);
                let _ = sender.send(answer);
                repaint.request_repaint();
            }) {
            Ok(_) => self.open_path_dialog = Some(receiver),
            Err(error) => {
                workspace.fail_native_open_path(&error.to_string());
                context.request_repaint();
            }
        }
    }

    #[cfg(windows)]
    fn finish_windows_open_path(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &eframe::egui::Context,
    ) {
        use std::sync::mpsc::TryRecvError;

        let Some(pending) = &self.open_path_dialog else {
            return;
        };
        match pending.try_recv() {
            Ok(Ok(answer)) => {
                workspace.answer_native_open_path(answer.draft, answer.accepted, context)
            }
            Ok(Err(reason)) => workspace.fail_native_open_path(&reason),
            Err(TryRecvError::Disconnected) => {
                workspace.fail_native_open_path("the dialog thread stopped")
            }
            Err(TryRecvError::Empty) => return,
        }
        self.open_path_dialog = None;
    }

    #[cfg(feature = "native-capture")]
    pub(crate) fn window_id(&self) -> Option<u32> {
        #[cfg(target_os = "macos")]
        {
            self.inner.as_ref()?.window_id()
        }
        #[cfg(not(target_os = "macos"))]
        None
    }

    #[cfg(feature = "native-capture")]
    pub(crate) fn capture_history_menu_action(&self, redo: bool) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        {
            self.inner
                .as_ref()
                .ok_or_else(|| "native shell is unavailable".to_owned())?
                .capture_history_menu_action(redo)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = redo;
            Err("native history menu is unavailable on this platform".into())
        }
    }

    #[cfg(all(feature = "native-capture", target_os = "macos"))]
    pub(crate) fn capture_pane_input(
        &self,
        input: arcforge_platform_macos::PaneCaptureInput,
    ) -> Result<(), String> {
        self.inner
            .as_ref()
            .ok_or("native shell is unavailable")?
            .capture_pane_input(input)
    }

    #[cfg(all(feature = "native-capture", target_os = "macos"))]
    pub(crate) fn extraction_form_window_ids(&self) -> Option<(u32, u32)> {
        let (sheet, parent) = self.inner.as_ref()?.extraction_form_window_numbers()?;
        let ids = (u32::try_from(sheet).ok()?, u32::try_from(parent).ok()?);
        (ids.0 != 0 && ids.1 != 0).then_some(ids)
    }

    /// The folder name the Extract sheet shows.
    #[cfg(all(feature = "native-capture", target_os = "macos"))]
    pub(crate) fn capture_extraction_folder_name(&self) -> Option<String> {
        self.inner.as_ref()?.capture_extraction_folder_name()
    }

    #[cfg(all(feature = "native-capture", target_os = "macos"))]
    pub(crate) fn capture_continue_extraction_form(&self, window_id: u32) -> bool {
        isize::try_from(window_id).is_ok_and(|number| {
            self.inner
                .as_ref()
                .is_some_and(|shell| shell.capture_continue_extraction_form(number))
        })
    }

    #[cfg(all(target_os = "macos", feature = "native-capture"))]
    pub(crate) fn extraction_conflict_window_ids(&self) -> Option<(u32, u32)> {
        let (sheet, parent) = self.inner.as_ref()?.extraction_conflict_window_numbers()?;
        let ids = (u32::try_from(sheet).ok()?, u32::try_from(parent).ok()?);
        (ids.0 != 0 && ids.1 != 0).then_some(ids)
    }

    #[cfg(all(target_os = "macos", feature = "native-capture"))]
    pub(crate) fn capture_choose_extraction_conflict(&self, row: usize) -> bool {
        self.inner.as_ref().is_some_and(|shell| {
            shell.capture_choose_extraction_conflict(
                row,
                arcforge_platform_macos::ExtractionConflictChoice::KeepBoth,
            )
        })
    }

    #[cfg(feature = "native-capture")]
    pub(crate) fn filename_review_window_id(&self) -> Option<u32> {
        #[cfg(target_os = "macos")]
        {
            u32::try_from(self.inner.as_ref()?.filename_review_window_number()?)
                .ok()
                .filter(|id| *id != 0)
        }
        #[cfg(not(target_os = "macos"))]
        None
    }

    #[cfg(all(feature = "native-capture", target_os = "macos"))]
    pub(crate) fn capture_filename_review(
        &self,
        action: arcforge_ui_egui::FilenameReviewAction,
    ) -> bool {
        self.inner.as_ref().is_some_and(|shell| {
            shell.capture_filename_review(native_filename_review_action(action))
        })
    }

    #[cfg(feature = "native-capture")]
    pub(crate) fn active_alert_sheet(&self) -> Option<AlertSheetInfo> {
        #[cfg(target_os = "macos")]
        {
            let alert = self.inner.as_ref()?.active_alert_sheet()?;
            Some(AlertSheetInfo {
                window_id: alert.window_id,
                parent_window_id: alert.parent_window_id,
                default_button: alert.default_button,
            })
        }
        #[cfg(not(target_os = "macos"))]
        None
    }

    /// Choose the alert sheet's button at `index` during a capture.
    #[cfg(feature = "native-capture")]
    pub(crate) fn answer_alert_sheet(&self, expected_window_id: u32, index: isize) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.inner
                .as_ref()
                .is_some_and(|shell| shell.answer_alert_sheet(expected_window_id, index))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (expected_window_id, index);
            false
        }
    }

    /// Press Return in the alert sheet during a capture.
    #[cfg(feature = "native-capture")]
    pub(crate) fn return_alert_sheet(&self, expected_window_id: u32) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.inner
                .as_ref()
                .is_some_and(|shell| shell.return_alert_sheet(expected_window_id))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = expected_window_id;
            false
        }
    }

    /// Press Escape in the alert sheet during a capture.
    #[cfg(feature = "native-capture")]
    pub(crate) fn escape_alert_sheet(&self, expected_window_id: u32) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.inner
                .as_ref()
                .is_some_and(|shell| shell.escape_alert_sheet(expected_window_id))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = expected_window_id;
            false
        }
    }

    #[cfg(feature = "native-capture")]
    pub(crate) fn active_file_panel(&self) -> Option<FilePanelInfo> {
        #[cfg(target_os = "macos")]
        {
            let panel = self.inner.as_ref()?.active_file_panel()?;
            Some(FilePanelInfo {
                window_id: panel.window_id,
                parent_window_id: panel.parent_window_id,
                is_open: panel.is_open,
                formats: panel.formats,
                selected_format: panel.selected_format,
            })
        }
        #[cfg(not(target_os = "macos"))]
        None
    }

    #[cfg(feature = "native-capture")]
    pub(crate) fn cancel_file_panel(&self, expected_window_id: u32) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.inner
                .as_ref()
                .is_some_and(|shell| shell.cancel_file_panel(expected_window_id))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = expected_window_id;
            false
        }
    }
}

#[cfg(feature = "native-capture")]
pub(crate) struct FilePanelInfo {
    pub window_id: u32,
    pub parent_window_id: u32,
    pub is_open: bool,
    /// The types of a save panel's Format pop-up and the selected one,
    /// read from the AppKit sheet.
    #[cfg(target_os = "macos")]
    pub formats: Vec<String>,
    #[cfg(target_os = "macos")]
    pub selected_format: Option<String>,
}

#[cfg(feature = "native-capture")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AlertSheetInfo {
    pub window_id: u32,
    pub parent_window_id: u32,
    /// The title of the button AppKit draws as the default.
    pub default_button: Option<String>,
}

/// The context menu as AppKit items.
#[cfg(target_os = "macos")]
fn mac_menu(entries: &[arcforge_ui_egui::MenuEntry]) -> Vec<arcforge_platform_macos::MenuItem> {
    use arcforge_platform_macos::MenuItem;
    use arcforge_ui_egui::{MenuCommand, MenuEntry};
    entries
        .iter()
        .map(|entry| match entry {
            MenuEntry::Separator => MenuItem::Separator,
            MenuEntry::Item {
                title,
                enabled,
                checked,
                command,
                ..
            } => MenuItem::Item {
                title: title.clone(),
                enabled: *enabled,
                checked: checked.unwrap_or(false),
                application_icon: match command {
                    MenuCommand::OpenWith { application, .. }
                    | MenuCommand::SetPreferredEditor {
                        application: Some(application),
                        ..
                    } => Some(application.id.clone().into()),
                    _ => None,
                },
            },
            MenuEntry::Submenu {
                title,
                enabled,
                entries,
            } => MenuItem::Submenu {
                title: title.clone(),
                enabled: *enabled,
                items: mac_menu(entries),
            },
        })
        .collect()
}

/// Menu-bar entries and context menus as Win32 items.
#[cfg(windows)]
fn windows_menu(
    entries: &[arcforge_ui_egui::MenuEntry],
    shortcuts: Option<&eframe::egui::Context>,
) -> Vec<arcforge_platform_windows::MenuItem> {
    use arcforge_platform_windows::MenuItem;
    use arcforge_ui_egui::{MenuCommand, MenuEntry, WorkspaceCommand as Workspace};
    // Open is what a double-click does: the first open command, since an
    // archive's Open Archive comes before Open in Default App (#54).
    let default = entries.iter().position(|entry| {
        matches!(
            entry,
            MenuEntry::Item {
                command: MenuCommand::OpenItem(_)
                    | MenuCommand::OpenFolder(_)
                    | MenuCommand::OpenArchive(_),
                ..
            }
        )
    });
    entries
        .iter()
        .enumerate()
        .map(|(index, entry)| match entry {
            MenuEntry::Separator => MenuItem::Separator,
            MenuEntry::Item {
                title,
                enabled,
                checked,
                radio,
                command,
                shortcut,
            } => MenuItem::Item {
                title: title.clone(),
                shortcut: shortcut.and_then(|key| {
                    shortcuts.map(|context| arcforge_ui_egui::shortcut_text(context, &key))
                }),
                enabled: *enabled,
                checked: checked.unwrap_or(false),
                radio: *radio,
                icon: match command {
                    MenuCommand::OpenWith { application, .. }
                    | MenuCommand::SetPreferredEditor {
                        application: Some(application),
                        ..
                    } => application.windows_icon.clone(),
                    _ => None,
                },
                default: default == Some(index),
                // The letters Explorer uses for the same commands.
                access_key: match command {
                    _ if default == Some(index) => Some('o'),
                    MenuCommand::Workspace(Workspace::OpenPreviewWindow) => Some('v'),
                    MenuCommand::Workspace(Workspace::RenameSelected) => Some('m'),
                    MenuCommand::Workspace(Workspace::NewFolder) => Some('w'),
                    MenuCommand::Workspace(Workspace::Cut) => Some('t'),
                    MenuCommand::Workspace(Workspace::Copy) => Some('c'),
                    MenuCommand::Workspace(Workspace::Paste) => Some('p'),
                    MenuCommand::Workspace(Workspace::DeleteSelected) => Some('d'),
                    MenuCommand::Workspace(Workspace::SelectAll) => Some('a'),
                    MenuCommand::ShowInfo => Some('r'),
                    _ => None,
                },
            },
            MenuEntry::Submenu {
                title,
                enabled,
                entries,
            } => MenuItem::Submenu {
                title: title.clone(),
                enabled: *enabled,
                // Explorer's letter for Open with.
                access_key: Some('h'),
                items: windows_menu(entries, shortcuts),
            },
        })
        .collect()
}

#[cfg(target_os = "macos")]
fn extraction_form_action(
    action: arcforge_platform_macos::ExtractionFormAction,
) -> Option<arcforge_ui_egui::ExtractionFormAction> {
    use arcforge_platform_macos::ExtractionFormAction as Native;
    use arcforge_ui_egui::{ExtractionFormAction as Workspace, ExtractionPolicy};
    Some(match action {
        Native::Options(value) => Workspace::Options(value),
        Native::ScopeAll(value) => Workspace::ScopeAll(value),
        Native::NewFolder(value) => Workspace::NewFolder(value),
        Native::FolderName(value) => Workspace::FolderName(value),
        Native::Flatten(value) => Workspace::Flatten(value),
        Native::SkipEmptyFolders(value) => Workspace::SkipEmptyFolders(value),
        Native::KeepDownloadMark(value) => Workspace::KeepDownloadMark(value),
        Native::ShowLimits(value) => Workspace::ShowLimits(value),
        Native::ConflictChoice { slot, choice } => Workspace::ConflictChoice {
            policy: [
                ExtractionPolicy::ExistingFile,
                ExtractionPolicy::ExistingFolder,
                ExtractionPolicy::DuplicateName,
            ]
            .get(slot)
            .copied()?,
            choice,
        },
        Native::ChooseParent => Workspace::ChooseParent,
        Native::ShowAll => Workspace::ShowAll,
        Native::EditFilter => Workspace::EditFilter,
        Native::RemoveFilter => Workspace::RemoveFilter,
        Native::FilterChoice(index) => Workspace::FilterChoice(index),
        Native::Include(value) => Workspace::Include(value),
        Native::Exclude(value) => Workspace::Exclude(value),
        Native::ApplyFilter => Workspace::ApplyFilter,
        Native::EditAfter => Workspace::EditAfter,
        Native::RevealAfter(value) => Workspace::RevealAfter(value),
        Native::NotifyAfter(value) => Workspace::NotifyAfter(value),
        Native::ProgramsAfter(value) => Workspace::ProgramsAfter(value),
        Native::ApplyAfter => Workspace::ApplyAfter,
        Native::Continue => Workspace::Continue,
        Native::Cancel => Workspace::Cancel,
    })
}

#[cfg(target_os = "macos")]
fn filename_review_action(
    action: arcforge_platform_macos::FilenameReviewAction,
) -> arcforge_ui_egui::FilenameReviewAction {
    use arcforge_platform_macos::FilenameReviewAction as Native;
    use arcforge_ui_egui::FilenameReviewAction as Workspace;
    match action {
        Native::Scope(index) => Workspace::Scope(index),
        Native::Encoding(index) => Workspace::Encoding(index),
        Native::Recovery(value) => Workspace::Recovery(value),
        Native::Remember(value) => Workspace::Remember(value),
        Native::Reset => Workspace::Reset,
        Native::Forget => Workspace::Forget,
        Native::Apply => Workspace::Apply,
        Native::Cancel => Workspace::Cancel,
    }
}

#[cfg(all(feature = "native-capture", target_os = "macos"))]
fn native_filename_review_action(
    action: arcforge_ui_egui::FilenameReviewAction,
) -> arcforge_platform_macos::FilenameReviewAction {
    use arcforge_platform_macos::FilenameReviewAction as Native;
    use arcforge_ui_egui::FilenameReviewAction as Workspace;
    match action {
        Workspace::Scope(index) => Native::Scope(index),
        Workspace::Encoding(index) => Native::Encoding(index),
        Workspace::Recovery(value) => Native::Recovery(value),
        Workspace::Remember(value) => Native::Remember(value),
        Workspace::Reset => Native::Reset,
        Workspace::Forget => Native::Forget,
        Workspace::Apply => Native::Apply,
        Workspace::Cancel => Native::Cancel,
    }
}

#[cfg(target_os = "macos")]
fn extraction_conflict_choice(
    choice: arcforge_platform_macos::ExtractionConflictChoice,
) -> arcforge_core::archive::ConflictChoice {
    use arcforge_core::archive::ConflictChoice as Shared;
    use arcforge_platform_macos::ExtractionConflictChoice as Native;
    match choice {
        Native::Replace => Shared::Replace,
        Native::KeepNewer => Shared::KeepNewer,
        Native::KeepBoth => Shared::KeepBoth,
        Native::Skip => Shared::Skip,
        Native::Merge => Shared::Merge,
    }
}

#[cfg(target_os = "macos")]
fn native_extraction_conflict_choice(
    choice: arcforge_core::archive::ConflictChoice,
) -> Option<arcforge_platform_macos::ExtractionConflictChoice> {
    use arcforge_core::archive::ConflictChoice as Shared;
    use arcforge_platform_macos::ExtractionConflictChoice as Native;
    Some(match choice {
        Shared::Replace => Native::Replace,
        Shared::KeepNewer => Native::KeepNewer,
        Shared::KeepBoth => Native::KeepBoth,
        Shared::Skip => Native::Skip,
        Shared::Merge => Native::Merge,
        Shared::Stop => return None,
    })
}

#[cfg(target_os = "macos")]
fn extraction_conflict_action(
    intent: arcforge_platform_macos::ExtractionConflictIntent,
) -> arcforge_ui_egui::ExtractionConflictAction {
    use arcforge_platform_macos::ExtractionConflictIntent as Native;
    use arcforge_ui_egui::ExtractionConflictAction as Shared;
    match intent {
        Native::Choose { row, choice } => Shared::Choose {
            row,
            choice: extraction_conflict_choice(choice),
        },
        Native::ApplyToAll(choice) => Shared::ApplyToAll(extraction_conflict_choice(choice)),
        Native::Back => Shared::Back,
        Native::Cancel => Shared::Cancel,
        Native::Continue => Shared::Continue,
    }
}

#[cfg(target_os = "macos")]
fn sync_extraction_conflicts(
    shell: &arcforge_platform_macos::NativeShell,
    workspace: &ArchiveWorkspace,
) {
    use arcforge_core::archive::ConflictChoice;
    use arcforge_platform_macos::{
        ExtractionConflictForm, ExtractionConflictRow, ExtractionConflictRows,
    };
    let Some(review) = workspace.native_extraction_conflicts() else {
        shell.update_extraction_conflicts(None);
        return;
    };
    let count = review.rows.count;
    let chosen = format!("{} of {count} chosen", review.chosen);
    let bulk = [
        ConflictChoice::Replace,
        ConflictChoice::KeepBoth,
        ConflictChoice::Skip,
    ]
    .map(|choice| review.apply_to_all.contains(&choice));
    let view = review.rows;
    let rows = ExtractionConflictRows {
        serial: view.serial,
        revision: view.revision,
        count,
        row: Box::new(move |index| {
            view.row(index).map(|row| ExtractionConflictRow {
                path: row.path,
                reason: row.reason,
                allowed: row
                    .allowed
                    .iter()
                    .filter_map(|&choice| native_extraction_conflict_choice(choice))
                    .collect(),
                choice: row.choice.and_then(native_extraction_conflict_choice),
            })
        }),
    };
    shell.update_extraction_conflicts(Some(ExtractionConflictForm {
        heading: &review.heading,
        destination: &review.destination,
        summary: &review.summary,
        notice: &review.notice,
        chosen: &chosen,
        action: review.action,
        can_continue: review.can_continue,
        bulk,
        rows,
    }));
}

#[cfg(target_os = "macos")]
fn sync_filename_review(
    shell: &arcforge_platform_macos::NativeShell,
    workspace: &ArchiveWorkspace,
) {
    use arcforge_platform_macos::{FilenameReviewForm, FilenameReviewRows};

    let Some(review) = workspace.native_filename_review() else {
        shell.update_filename_review(None);
        return;
    };
    let rows = review.preview.map(|preview| {
        let detail = preview.clone();
        FilenameReviewRows {
            identity: preview.identity(),
            count: preview.row_count(),
            path: Box::new(move |index, proposed| preview.path(index, proposed)),
            detail: Box::new(move |index| detail.detail(index)),
        }
    });
    shell.update_filename_review(Some(FilenameReviewForm {
        conversion: review.conversion,
        scopes: &review.scopes,
        scope: review.scope,
        encodings: &review.encodings,
        encoding: review.encoding,
        recovery: review.recovery,
        can_recover: review.can_recover,
        remember: review.remember,
        can_remember: review.can_remember,
        can_forget: review.can_forget,
        applying: review.applying,
        can_apply: review.can_apply,
        summary: &review.summary,
        rows,
    }));
}

#[cfg(target_os = "macos")]
fn workspace_control(
    control: arcforge_platform_macos::WorkspaceControl,
) -> arcforge_ui_egui::NativeControl {
    use arcforge_platform_macos::WorkspaceControl as Shell;
    use arcforge_ui_egui::NativeControl as Workspace;

    match control {
        Shell::FilesSearch => Workspace::FilesSearch,
        Shell::FilesRefresh => Workspace::FilesRefresh,
        Shell::ArchivePath => Workspace::ArchivePath,
        Shell::InspectorTabs => Workspace::InspectorTabs,
        Shell::InspectorPreview => Workspace::InspectorPreview,
        Shell::InspectorHexCopy => Workspace::InspectorHexCopy,
        Shell::InspectorMetadata => Workspace::InspectorMetadata,
        Shell::InspectorEncoding => Workspace::InspectorEncoding,
        Shell::OpenArchive => Workspace::OpenArchive,
        Shell::NewArchive => Workspace::NewArchive,
        Shell::ToolbarOverflow => Workspace::ToolbarOverflow,
    }
}

#[cfg(target_os = "macos")]
fn shell_control(
    control: arcforge_ui_egui::NativeControl,
) -> arcforge_platform_macos::WorkspaceControl {
    use arcforge_platform_macos::WorkspaceControl as Shell;
    use arcforge_ui_egui::NativeControl as Workspace;

    match control {
        Workspace::FilesSearch => Shell::FilesSearch,
        Workspace::FilesRefresh => Shell::FilesRefresh,
        Workspace::ArchivePath => Shell::ArchivePath,
        Workspace::InspectorTabs => Shell::InspectorTabs,
        Workspace::InspectorPreview => Shell::InspectorPreview,
        Workspace::InspectorHexCopy => Shell::InspectorHexCopy,
        Workspace::InspectorMetadata => Shell::InspectorMetadata,
        Workspace::InspectorEncoding => Shell::InspectorEncoding,
        Workspace::OpenArchive => Shell::OpenArchive,
        Workspace::NewArchive => Shell::NewArchive,
        Workspace::ToolbarOverflow => Shell::ToolbarOverflow,
    }
}

/// Whether `command` can depend on the selected rows, and so has to wait for
/// a click that came with it. An answer to a menu or a sheet belongs to what
/// was open, and the search field has no part in the rows.
#[cfg(target_os = "macos")]
fn acts_on_rows(command: &arcforge_platform_macos::Command) -> bool {
    use arcforge_platform_macos::Command as Native;
    !matches!(
        command,
        Native::ContextMenuChoice(_)
            | Native::ExtractionForm { .. }
            | Native::ExtractionConflict { .. }
            | Native::CancelExtractionProgress(_)
            | Native::BackgroundExtractionProgress(_)
            | Native::FilenameReview(_)
            | Native::OpenPathAnswered { .. }
            | Native::SearchQuery(_)
            | Native::FilesSearchQuery(_)
    )
}

/// The workspace command for a menu or toolbar intent; None for intents the
/// shell handles itself.
#[cfg(target_os = "macos")]
fn workspace_command(
    command: arcforge_platform_macos::Command,
) -> Option<arcforge_ui_egui::WorkspaceCommand> {
    use arcforge_core::archive::{ListingFormat, ListingScope, UpdateMode};
    use arcforge_platform_macos::Command as Native;
    use arcforge_ui_egui::{Column, FilterStart, HelpItem, WorkspaceCommand as Workspace};
    Some(match command {
        Native::ContextMenuChoice(_)
        | Native::ArchiveFolder(..)
        | Native::OpenRecentArchive(_)
        | Native::RemoveRecentArchive(_)
        | Native::ClearRecentArchives
        | Native::OpenPdfInQuickLook
        | Native::OpenPathAnswered { .. }
        | Native::FilenameReview(_)
        | Native::ExtractionForm { .. }
        | Native::ExtractionConflict { .. }
        | Native::CancelExtractionProgress(_)
        | Native::BackgroundExtractionProgress(_)
        | Native::LeaveSearch
        | Native::LeaveControl { .. } => return None,
        Native::NewArchive => Workspace::NewArchive,
        Native::PortableCleanup => Workspace::PortableCleanup,
        Native::ShowActivity => Workspace::ShowActivity,
        Native::OpenArchive => Workspace::OpenArchive,
        Native::OpenByPath => Workspace::OpenByPath,
        Native::OpenAs => Workspace::OpenAs,
        Native::OpenAsFolder => Workspace::OpenAsFolder,
        Native::ArchivePassword => Workspace::ArchivePassword,
        Native::ForgetRememberedPassword => Workspace::ForgetRememberedPassword,
        Native::ForgetAllRememberedPasswords => Workspace::ForgetAllRememberedPasswords,
        Native::OpenSettings => Workspace::OpenSettings,
        Native::ShowLevels => Workspace::ShowLevels,
        Native::ZipWriteLimits => Workspace::ZipWriteLimits,
        Native::MacMetadata => Workspace::MacMetadata,
        Native::CloseArchive => Workspace::CloseArchive,
        Native::CloseWindow => Workspace::CloseWindow,
        Native::QuitApplication => Workspace::QuitApplication,
        Native::NewWindow => Workspace::NewWindow,
        Native::DeleteSelected => Workspace::DeleteSelected,
        Native::RenameSelected => Workspace::RenameSelected,
        Native::NewFolder => Workspace::NewFolder,
        Native::AddFiles => Workspace::AddFiles(UpdateMode::AddReplace),
        Native::AddFolder => Workspace::AddFolder(UpdateMode::AddReplace),
        Native::UpdateFiles => Workspace::AddFiles(UpdateMode::UpdateNewer),
        Native::UpdateFolder => Workspace::AddFolder(UpdateMode::UpdateNewer),
        Native::FreshenFiles => Workspace::AddFiles(UpdateMode::Freshen),
        Native::FreshenFolder => Workspace::AddFolder(UpdateMode::Freshen),
        Native::SynchronizeFolder => Workspace::AddFolder(UpdateMode::Synchronize),
        Native::Undo => Workspace::Undo,
        Native::Redo => Workspace::Redo,
        Native::Save => Workspace::Save,
        Native::SaveAs => Workspace::SaveAs,
        Native::ConvertArchive => Workspace::ConvertArchive,
        Native::ReopenArchive => Workspace::ReopenArchive,
        Native::FilenameEncoding => Workspace::FilenameEncoding,
        Native::ConvertFilenamesToUtf8 => Workspace::ConvertFilenamesToUtf8,
        Native::ExportArchiveCsv => Workspace::ExportListing {
            scope: ListingScope::Archive,
            format: ListingFormat::Csv,
        },
        Native::ExportViewCsv => Workspace::ExportListing {
            scope: ListingScope::CurrentView,
            format: ListingFormat::Csv,
        },
        Native::ExportSelectionCsv => Workspace::ExportListing {
            scope: ListingScope::Selection,
            format: ListingFormat::Csv,
        },
        Native::ExportArchiveText => Workspace::ExportListing {
            scope: ListingScope::Archive,
            format: ListingFormat::Text,
        },
        Native::ExportViewText => Workspace::ExportListing {
            scope: ListingScope::CurrentView,
            format: ListingFormat::Text,
        },
        Native::ExportSelectionText => Workspace::ExportListing {
            scope: ListingScope::Selection,
            format: ListingFormat::Text,
        },
        Native::ExportMessages => Workspace::ExportMessages,
        Native::ExtractAll => Workspace::ExtractAll,
        Native::ExtractSelected => Workspace::ExtractSelected,
        Native::TestArchive => Workspace::TestArchive,
        Native::RepairArchive => Workspace::RepairArchive,
        Native::RebuildVolumes => Workspace::RebuildVolumes,
        Native::PreviewSelected => Workspace::PreviewSelected,
        Native::ViewOutline => Workspace::ViewOutline,
        Native::ViewFlat => Workspace::ViewFlat,
        Native::ViewColumns => Workspace::ViewColumns,
        Native::ViewIcons => Workspace::ViewIcons,
        Native::ViewFlatList => Workspace::ViewFlatList,
        Native::OpenPreviewWindow => Workspace::OpenPreviewWindow,
        Native::CopyInspectorHex => Workspace::CopyInspectorHex,
        Native::ToggleInspectorMetadata => Workspace::ToggleInspectorMetadata,
        Native::BrowseImagesFullScreen => Workspace::BrowseImagesFullScreen,
        Native::SelectAllPreview => Workspace::SelectAllPreview,
        Native::CopyPreview => Workspace::CopyPreview,
        Native::ToggleLargeListIcons => Workspace::ToggleLargeListIcons,
        Native::ToggleFoldersFirst => Workspace::ToggleFoldersFirst,
        Native::SortBy(column) => Workspace::SortBy(match column {
            Some(index) => Some(*Column::ALL.get(usize::from(index))?),
            None => None,
        }),
        Native::SortDescending(descending) => Workspace::SortDescending(descending),
        Native::ToggleColumn(index) => {
            Workspace::ToggleColumn(*Column::ALL.get(usize::from(index))?)
        }
        Native::ToggleAutoSizeColumns => Workspace::ToggleAutoSizeColumns,
        Native::OpenArchivePathLevel(_) => return None,
        Native::ToggleStagedChanges => Workspace::ToggleStagedChanges,
        Native::ToggleDirectMode => Workspace::ToggleDirectMode,
        Native::ToggleCollectMode => Workspace::ToggleCollectMode,
        Native::NewArchiveFromCollection => Workspace::NewArchiveFromCollection,
        Native::ClearCollection => Workspace::ClearCollection,
        Native::GoBack => Workspace::GoBack,
        Native::GoForward => Workspace::GoForward,
        Native::OpenSelectedFolder => Workspace::OpenSelectedFolder,
        Native::GoToEnclosingFolder => Workspace::GoToEnclosingFolder,
        Native::SwipeHistory { .. } => return None,
        Native::ToggleFavorites => Workspace::ToggleFavorites,
        Native::ToggleInspector => Workspace::ToggleInspector,
        Native::ShareArchive => return None,
        Native::SelectInspectorTab(tab) => Workspace::SelectInspectorTab(tab),
        Native::FocusSearch => Workspace::FocusSearch,
        Native::FocusFilesSearch => Workspace::FocusFilesSearch,
        Native::FocusPreviousPane => Workspace::FocusPreviousPane,
        Native::FocusNextPane => Workspace::FocusNextPane,
        Native::SearchQuery(query) => Workspace::SearchQuery(query),
        Native::FilesSearchQuery(query) => Workspace::FilesSearchQuery(query),
        Native::RefreshSelectedPlace => Workspace::RefreshSelectedPlace,
        Native::SelectAll => Workspace::SelectAll,
        Native::ClearSelection => Workspace::ClearSelection,
        Native::SelectByFilter => Workspace::SelectByFilter(FilterStart::Last),
        Native::Cut => Workspace::Cut,
        Native::Copy => Workspace::Copy,
        Native::Paste => Workspace::Paste,
        Native::CancelOperation => Workspace::CancelOperation,
        Native::Appearance(appearance) => Workspace::Appearance(match appearance {
            arcforge_platform_macos::Appearance::System => arcforge_ui_egui::Appearance::System,
            arcforge_platform_macos::Appearance::Light => arcforge_ui_egui::Appearance::Light,
            arcforge_platform_macos::Appearance::Dark => arcforge_ui_egui::Appearance::Dark,
        }),
        Native::ToggleHiddenFiles => Workspace::ToggleHiddenFiles,
        Native::Help(item) => Workspace::Help(match item {
            arcforge_platform_macos::HelpItem::Documentation => HelpItem::Documentation,
            arcforge_platform_macos::HelpItem::ReleaseNotes => HelpItem::ReleaseNotes,
            arcforge_platform_macos::HelpItem::Notices => HelpItem::Notices,
            arcforge_platform_macos::HelpItem::ReportIssue => HelpItem::ReportIssue,
            arcforge_platform_macos::HelpItem::CopyDiagnostics => HelpItem::CopyDiagnostics,
            arcforge_platform_macos::HelpItem::DesktopSetup => HelpItem::DesktopSetup,
            arcforge_platform_macos::HelpItem::RevealSettings => HelpItem::RevealSettings,
            arcforge_platform_macos::HelpItem::PrivacyPolicy => HelpItem::PrivacyPolicy,
            arcforge_platform_macos::HelpItem::CreatingArchives => HelpItem::CreatingArchives,
        }),
        Native::EditPlaces => Workspace::OpenPlacesSettings,
        Native::EditPresets => Workspace::OpenPresetSettings,
        Native::NewArchiveWith(preset) => Workspace::NewArchiveWith(preset_choice(preset)),
        Native::ExtractWith(preset) => Workspace::ExtractWith(preset_choice(preset)),
        Native::MoveArchive(item) => {
            use arcforge_platform_macos::MoveItem;
            use arcforge_ui_egui::{MoveTarget, Place};
            Workspace::MoveArchive(match item {
                MoveItem::Trash => MoveTarget::Trash,
                MoveItem::Documents => MoveTarget::Place(Place::Documents),
                MoveItem::Desktop => MoveTarget::Place(Place::Desktop),
                MoveItem::Downloads => MoveTarget::Place(Place::Downloads),
                MoveItem::Added(index) => MoveTarget::Favorite(index),
                MoveItem::OtherFolder => MoveTarget::ChooseFolder,
                MoveItem::Rename => MoveTarget::Rename,
            })
        }
    })
}

/// Whether the edition has the command of a menu item or toolbar button. The
/// ones that the shell handles itself are in every edition.
#[cfg(target_os = "macos")]
fn offers(
    workspace: &arcforge_ui_egui::ArchiveWorkspace,
    command: &arcforge_platform_macos::Command,
) -> bool {
    workspace_command(command.clone()).is_none_or(|command| workspace.offers(&command))
}

#[cfg(target_os = "macos")]
fn preset_choice(preset: Option<usize>) -> arcforge_ui_egui::PresetChoice {
    use arcforge_ui_egui::PresetChoice;
    preset.map_or(PresetChoice::Nothing, PresetChoice::Listed)
}

/// The labels of `alert`'s actions, in order.
#[cfg(target_os = "macos")]
fn alert_labels(alert: &arcforge_ui_egui::NativeAlert) -> Vec<&str> {
    alert
        .actions
        .iter()
        .map(|action| action.label.as_ref())
        .collect()
}

#[cfg(target_os = "macos")]
fn mac_input_review<'a>(
    alert: &'a arcforge_ui_egui::NativeAlert,
    actions: &'a [&'a str],
) -> arcforge_platform_macos::InputReview<'a> {
    // The presentation of the list changes. The default action must
    // still dismiss a report, even when it also offers Next Page.
    let shown = mac_alert(alert, actions);
    arcforge_platform_macos::InputReview {
        heading: shown.question,
        summary: shown.detail,
        entries: shown.details.unwrap_or_default(),
        approvals: &[],
        actions: shown.actions,
        dismiss: shown.dismiss,
        dismiss_is_default: shown.dismiss_is_default,
        warning: shown.warning,
        close_requested: shown.close_requested,
    }
}

/// `alert` as the macOS shell's NSAlert shows it, with `actions` from
/// `alert_labels`.
#[cfg(target_os = "macos")]
fn mac_alert<'a>(
    alert: &'a arcforge_ui_egui::NativeAlert,
    actions: &'a [&'a str],
) -> arcforge_platform_macos::Alert<'a> {
    use arcforge_ui_egui::AlertKind;

    arcforge_platform_macos::Alert {
        question: &alert.question,
        detail: &alert.detail,
        details: alert.details.as_deref(),
        actions,
        dismiss: alert.dismiss.label(),
        // Cancel when the choice loses data, OK after a report.
        dismiss_is_default: alert.default_action().is_none(),
        warning: matches!(alert.kind, AlertKind::Warning | AlertKind::Error),
        destructive: alert.macos_destructive(),
        appearance: mac_appearance(alert.appearance),
        close_requested: alert.close_requested.clone(),
    }
}

#[cfg(target_os = "macos")]
fn mac_appearance(appearance: arcforge_ui_egui::Appearance) -> arcforge_platform_macos::Appearance {
    match appearance {
        arcforge_ui_egui::Appearance::System => arcforge_platform_macos::Appearance::System,
        arcforge_ui_egui::Appearance::Light => arcforge_platform_macos::Appearance::Light,
        arcforge_ui_egui::Appearance::Dark => arcforge_platform_macos::Appearance::Dark,
    }
}

#[cfg(target_os = "macos")]
fn egui_to_native_points(points: u16, zoom: f32) -> u16 {
    (f32::from(points) * zoom.max(0.01))
        .round()
        .clamp(0.0, f32::from(u16::MAX)) as u16
}

#[cfg(target_os = "macos")]
fn native_state(
    state: arcforge_ui_egui::ToolbarState,
    workspace: &ArchiveWorkspace,
    zoom: f32,
    text_edit_focused: bool,
) -> arcforge_platform_macos::State {
    arcforge_platform_macos::State {
        title: state.title,
        about_edition: Some(workspace.about_edition()),
        subtitle: state.subtitle,
        dirty: state.dirty,
        can_share_archive: workspace.can_share_archive(),
        can_delete: state.can_delete,
        can_rename: state.can_rename,
        can_new_folder: state.can_new_folder,
        can_add: state.can_add,
        can_undo: state.can_undo || text_edit_focused,
        can_redo: state.can_redo || text_edit_focused,
        can_save: state.can_save,
        can_save_as: state.can_save_as,
        can_convert_archive: state.can_convert_archive,
        can_reopen: state.can_reopen,
        can_open_as: state.can_open_as,
        can_change_password: state.can_change_password,
        can_forget_password: state.can_forget_password,
        can_forget_all_passwords: state.can_forget_all_passwords,
        can_filename_encoding: state.can_filename_encoding,
        can_cleanup: state.can_cleanup,
        can_convert_filenames: state.can_convert_filenames,
        can_export_listing: state.can_export_listing,
        can_export_listing_selection: state.can_export_listing_selection,
        can_export_messages: state.can_export_messages,
        can_open: state.can_open,
        can_open_by_path: state.can_open_by_path,
        recent_archives: workspace.recent_archive_items().collect(),
        can_open_as_folder: state.can_open_as_folder,
        no_folders: workspace.archive_folder_restriction(),
        can_use_folders: state.can_use_folders,
        archive_folders: workspace
            .open_archive_folders()
            .iter()
            .zip(workspace.archive_folder_titles())
            .map(|(folder, title)| arcforge_platform_macos::OpenFolder {
                id: folder.key.id,
                title,
                waits_for: folder
                    .read
                    .as_ref()
                    .map(|read| arcforge_core::archive::escape_display(&read.name)),
            })
            .collect(),
        can_choose_write_limits: state.can_choose_write_limits,
        can_choose_mac_metadata: state.can_choose_mac_metadata,
        can_close: state.can_close,
        can_extract_all: state.can_extract_all,
        can_extract_selected: state.can_extract_selected,
        can_test: state.can_test,
        can_repair: state.can_repair,
        can_rebuild_volumes: state.can_rebuild_volumes,
        can_preview: state.can_preview,
        can_browse_images: state.can_browse_images,
        can_quick_look: state.can_open_preview_window,
        use_system_viewer_for_previews: workspace.use_system_viewer_for_previews(),
        can_select_all: state.can_select_all,
        can_clear_selection: state.can_clear_selection,
        can_select_by_filter: state.can_select_by_filter,
        can_cancel: state.can_cancel,
        can_search: state.can_search,
        can_search_files: state.can_search_files,
        can_refresh_files: state.can_refresh_files,
        can_cycle_panes: state.can_cycle_panes,
        can_change_view: state.can_change_view,
        can_go_back: state.can_go_back,
        can_go_forward: state.can_go_forward,
        can_open_selected_folder: state.can_open_selected_folder && !text_edit_focused,
        can_go_to_enclosing_folder: state.can_go_to_enclosing_folder && !text_edit_focused,
        favorites_visible: state.favorites_visible,
        inspector_visible: state.inspector_visible,
        window_width: egui_to_native_points(state.window_width, zoom),
        favorites_width: egui_to_native_points(state.favorites_width, zoom),
        favorites_fraction_per_mille: state.favorites_fraction_per_mille,
        inspector_width: egui_to_native_points(state.inspector_width, zoom),
        inspector_fraction_per_mille: state.inspector_fraction_per_mille,
        inspector_in_titlebar: state.inspector_in_titlebar,
        inspector_has_archive: state.inspector_has_archive,
        inspector_tab: state.inspector_tab,
        archive_view: {
            use arcforge_core::settings::ListView;
            use arcforge_platform_macos::ArchiveView;
            match state.archive_view {
                ListView::Outline => ArchiveView::Outline,
                ListView::List => ArchiveView::List,
                ListView::Columns => ArchiveView::Columns,
                ListView::Icons => ArchiveView::Icons,
                ListView::FlatList => ArchiveView::FlatList,
            }
        },
        large_list_icons: state.large_list_icons,
        can_change_folder_order: state.can_change_folder_order,
        folders_first: state.folders_first,
        sort: state.sort.and_then(|(column, descending)| {
            let index = arcforge_ui_egui::Column::ALL
                .iter()
                .position(|shown| *shown == column)?;
            Some((u8::try_from(index).ok()?, descending))
        }),
        column_mask: state.column_mask,
        auto_size_columns: state.auto_size_columns,
        can_show_changes: state.can_show_changes,
        showing_changes: state.showing_changes,
        can_toggle_direct_mode: state.can_toggle_direct_mode,
        direct_mode: state.direct_mode,
        can_toggle_collect: state.can_toggle_collect,
        collecting: state.collecting,
        can_create_from_collection: state.can_create_from_collection,
        can_clear_collection: state.can_clear_collection,
        search_query: state.search_query,
        appearance: mac_appearance(state.appearance),
        hidden_files_visible: state.hidden_files_visible,
        can_reveal_settings: state.can_reveal_settings,
        can_move_archive: state.can_move_archive,
        can_trash_archive: state.can_trash_archive,
        move_places: state
            .move_places
            .into_iter()
            .map(|place| (place.label, place.available))
            .collect(),
        create_presets: preset_titles(state.create_presets),
        extract_presets: preset_titles(state.extract_presets),
    }
}

#[cfg(target_os = "macos")]
fn preset_titles(menu: arcforge_ui_egui::PresetMenu) -> arcforge_platform_macos::PresetTitles {
    arcforge_platform_macos::PresetTitles {
        titles: menu.titles,
        has_default: menu.has_default,
    }
}

#[cfg(target_os = "linux")]
use arcforge_platform_linux::desktop_open;
#[cfg(windows)]
use arcforge_platform_windows::desktop_open;

/// Receives the files the system asks ArcForge to open. AppKit sends Apple
/// events before the first frame and on later opens. A second Windows or
/// Linux launch sends its command-line paths to the existing desktop.
#[derive(Default)]
pub(crate) struct OpenRequestListener {
    #[cfg(target_os = "macos")]
    requests: Option<arcforge_platform_macos::OpenRequests>,
    #[cfg(any(windows, target_os = "linux"))]
    requests: Option<desktop_open::OpenRequests>,
}

impl OpenRequestListener {
    pub(crate) fn start(
        _settings: Option<&std::path::Path>,
        _request: &crate::open_requests::SystemRequest,
    ) -> Result<Option<Self>, String> {
        #[cfg(target_os = "macos")]
        let listener = match arcforge_platform_macos::OpenRequests::listen() {
            Ok(requests) => Self {
                requests: Some(requests),
            },
            Err(error) => {
                eprintln!("arcforge: files opened from Finder will not reach ArcForge: {error}");
                Self::default()
            }
        };
        #[cfg(any(windows, target_os = "linux"))]
        let listener = {
            use desktop_open::{Launch, listen_or_forward};
            match _settings.and_then(std::path::Path::parent) {
                Some(profile) => {
                    #[cfg(windows)]
                    let launch = listen_or_forward(profile, &_request.paths, _request.intent)
                        .map_err(|error| error.to_string());
                    #[cfg(target_os = "linux")]
                    let launch = listen_or_forward(profile, &_request.paths, _request.intent);
                    match launch? {
                        Launch::Primary(requests) => Self {
                            requests: Some(requests),
                        },
                        Launch::Forwarded => return Ok(None),
                        #[cfg(target_os = "linux")]
                        Launch::BusUnavailable => Self::default(),
                    }
                }
                None => Self::default(),
            }
        };
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        let listener = Self::default();
        Ok(Some(listener))
    }

    /// Route requests to the window drawn by `context`, waking it when one
    /// arrives while the application is idle or in the background.
    pub(crate) fn connect(
        self,
        context: &eframe::egui::Context,
    ) -> crate::open_requests::OpenRequestRouter {
        #[cfg(target_os = "macos")]
        if let Some(requests) = self.requests {
            let repaint = context.clone();
            requests.set_waker(move || repaint.request_repaint_of(eframe::egui::ViewportId::ROOT));
            return crate::open_requests::OpenRequestRouter::new(Some(Box::new(MacOpenRequests(
                requests,
            ))));
        }
        #[cfg(any(windows, target_os = "linux"))]
        if let Some(requests) = self.requests {
            let repaint = context.clone();
            requests.set_waker(move || repaint.request_repaint_of(eframe::egui::ViewportId::ROOT));
            return crate::open_requests::OpenRequestRouter::new(Some(Box::new(
                DesktopOpenRequests(requests),
            )));
        }
        let _ = context;
        crate::open_requests::OpenRequestRouter::new(None)
    }
}

#[cfg(any(windows, target_os = "linux"))]
struct DesktopOpenRequests(desktop_open::OpenRequests);

#[cfg(any(windows, target_os = "linux"))]
impl crate::open_requests::OpenRequestSource for DesktopOpenRequests {
    fn take(&mut self) -> Vec<crate::open_requests::SystemRequest> {
        #[cfg(windows)]
        let requests = self
            .0
            .take()
            .map(|request| crate::open_requests::SystemRequest {
                paths: request.paths,
                unresolved: 0,
                activated: request.activated,
                intent: request.intent,
            });
        #[cfg(target_os = "linux")]
        let requests = self
            .0
            .take()
            .map(|request| crate::open_requests::SystemRequest {
                paths: request.paths,
                unresolved: 0,
                activated: true,
                intent: request.intent,
                startup_token: request.startup_token,
            });
        requests.collect()
    }
}

#[cfg(target_os = "macos")]
struct MacOpenRequests(arcforge_platform_macos::OpenRequests);

#[cfg(target_os = "macos")]
impl crate::open_requests::OpenRequestSource for MacOpenRequests {
    fn take(&mut self) -> Vec<crate::open_requests::SystemRequest> {
        self.0
            .take()
            .into_iter()
            .map(|request| crate::open_requests::SystemRequest {
                paths: request.paths,
                unresolved: request.unresolved,
                activated: request.activated,
                intent: request.intent,
            })
            .collect()
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn macos_renderer() -> eframe::Renderer {
    if arcforge_platform_macos::supports_native_shell() {
        eframe::Renderer::Wgpu
    } else {
        eframe::Renderer::Glow
    }
}

/// The window ArcForge opens, at `restored` size when one was saved
/// (Windows and Linux; AppKit restores the frame on macOS).
pub(crate) fn native_options(
    restored: Option<arcforge_ui_egui::WindowSize>,
) -> eframe::NativeOptions {
    let size = restored.map_or([1280.0, 800.0], |size| [size.width, size.height]);
    #[cfg(not(target_os = "macos"))]
    let icon =
        eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/brand/arcforge.png"))
            .expect("the embedded ArcForge icon is a PNG");
    // An explicit empty icon lets AppKit use the bundle's native icon assets.
    #[cfg(target_os = "macos")]
    let icon = eframe::egui::IconData::default();
    let viewport = eframe::egui::ViewportBuilder::default()
        .with_inner_size(size)
        .with_maximized(restored.is_some_and(|size| size.maximized))
        .with_min_inner_size(super::window_size::MIN_INNER_SIZE)
        .with_app_id("org.stokaro.arcforge")
        .with_icon(icon)
        .with_decorations(true);

    // AppKit owns the controls in the titlebar and toolbar. A full-size content
    // view lets the source-list material and its hairline continue behind that
    // native chrome, while the workspace keeps its rows below contentLayoutRect.
    #[cfg(target_os = "macos")]
    let viewport = viewport
        .with_fullsize_content_view(true)
        .with_transparent(true)
        .with_titlebar_shown(true)
        .with_title_shown(true)
        .with_titlebar_buttons_shown(true)
        .with_movable_by_background(false);

    eframe::NativeOptions {
        viewport,
        // ArcForge's own clipboard handles these on Windows, and on Linux it
        // takes Paste from the window layer, which drops a paste without
        // text (#55).
        clipboard_shortcuts: !cfg!(any(windows, target_os = "linux", target_os = "freebsd")),
        #[cfg(target_os = "macos")]
        renderer: macos_renderer(),
        ..Default::default()
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn return_in_a_scrolling_review_uses_the_same_default_as_the_alert() {
    use arcforge_ui_egui::{AlertAction, AlertKind, Appearance, Dismiss, NativeAlert};

    for (dismiss, loses_data, action, expected) in [
        (Dismiss::Ok, false, "Next Page", "OK"),
        (Dismiss::Ok, false, "First Page", "OK"),
        (Dismiss::Cancel, true, "Delete", "Cancel"),
        (
            Dismiss::Cancel,
            false,
            "Choose Destination…",
            "Choose Destination…",
        ),
    ] {
        let alert = NativeAlert {
            question: "Review".into(),
            detail: "Page 1 of 2".into(),
            details: Some("notes.txt".into()),
            actions: vec![AlertAction {
                label: action.into(),
                access_key: 'N',
            }],
            close_requested: None,
            loses_data,
            destructive: loses_data.then_some(0),
            document_close: false,
            kind: AlertKind::Information,
            dismiss,
            appearance: Appearance::Dark,
        };
        let labels = alert_labels(&alert);
        let review = mac_input_review(&alert, &labels);
        assert_eq!(review.entries, "notes.txt");
        let actual = if review.dismiss_is_default {
            review.dismiss
        } else {
            review.actions[0]
        };
        assert_eq!(actual, expected);
        assert_eq!(actual, alert.default_label());
    }
}

/// The technical text of an alert reaches the NSAlert's Details (#504),
/// and Discard is drawn in red while Don't Save is not (#503).
#[cfg(all(test, target_os = "macos"))]
#[test]
fn an_alert_reaches_the_macos_shell_with_its_details_and_destructive_action() {
    use arcforge_ui_egui::{AlertAction, AlertKind, Appearance, Dismiss, NativeAlert};
    let alert = NativeAlert {
        question: "“fixture.zip” is incomplete.".into(),
        detail: "Its list of entries is missing.".into(),
        details: Some("end of central directory not found".into()),
        actions: vec![
            AlertAction {
                label: "Scan for Entries".into(),
                access_key: 'S',
            },
            AlertAction {
                label: "Discard".into(),
                access_key: 'D',
            },
        ],
        close_requested: None,
        loses_data: false,
        destructive: Some(1),
        document_close: false,
        kind: AlertKind::Error,
        dismiss: Dismiss::Cancel,
        appearance: Appearance::Dark,
    };
    let actions = alert_labels(&alert);
    let shown = mac_alert(&alert, &actions);
    assert_eq!(shown.details, Some("end of central directory not found"));
    assert_eq!(shown.actions, ["Scan for Entries", "Discard"]);
    assert_eq!(shown.destructive, Some(1));
    assert!(shown.warning && !shown.dismiss_is_default);

    let close = NativeAlert {
        details: None,
        document_close: true,
        ..alert.clone()
    };
    let actions = alert_labels(&close);
    let shown = mac_alert(&close, &actions);
    assert_eq!(shown.details, None);
    assert_eq!(
        shown.destructive, None,
        "Don't Save stays as AppKit draws it"
    );
}

/// The window is the edition that was compiled. The menu bar of the free one has what
/// the free level has (#1161), and that of ArcForge Unpacker the commands that
/// read and extract (#643). `cargo xtask test --variant free` and
/// `--variant unpacker-free` run this in those editions.
#[cfg(all(test, target_os = "macos"))]
#[test]
fn the_menu_bar_has_the_commands_of_the_compiled_edition() {
    use arcforge_core::BuildVariant;
    // This binary test runs without main. Start at the compiled edition's
    // level before the menu asks the document what it can do.
    arcforge_core::level::start();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_managed_windows();
    assert_eq!(workspace.edition().variant, BuildVariant::CURRENT);
    let left_out: Vec<String> = arcforge_platform_macos::menu_commands()
        .iter()
        .filter(|command| !offers(&workspace, command))
        .map(|command| format!("{command:?}"))
        .collect();
    let expected: &[&str] = if cfg!(arcforge_variant = "free") {
        &[
            "DeleteSelected",
            "RenameSelected",
            "NewFolder",
            "AddFiles",
            "AddFolder",
            "ArchivePassword",
            "ConvertArchive",
            "ExportMessages",
            "Save",
            "SaveAs",
            "UpdateFiles",
            "UpdateFolder",
            "FreshenFiles",
            "FreshenFolder",
            "SynchronizeFolder",
            "ConvertFilenamesToUtf8",
            "PortableCleanup",
            "RepairArchive",
            "RebuildVolumes",
            "ToggleStagedChanges",
            "ToggleDirectMode",
            "SelectByFilter",
            "EditPresets",
            "ToggleCollectMode",
            "NewArchiveFromCollection",
            "ClearCollection",
        ]
    } else if cfg!(arcforge_variant = "unpacker-free") {
        &[
            "NewArchive",
            "AddFiles",
            "AddFolder",
            "NewFolder",
            "DeleteSelected",
            "RenameSelected",
            "ArchivePassword",
            "ConvertArchive",
            // This edition shows no archive as a folder (#906).
            "OpenAsFolder",
            "ExportMessages",
            "Save",
            "SaveAs",
            "MoveArchive(Rename)",
            "MoveArchive(Trash)",
            "MoveArchive(Documents)",
            "MoveArchive(Desktop)",
            "MoveArchive(Downloads)",
            "MoveArchive(OtherFolder)",
            "UpdateFiles",
            "UpdateFolder",
            "FreshenFiles",
            "FreshenFolder",
            "SynchronizeFolder",
            "ConvertFilenamesToUtf8",
            "PortableCleanup",
            "RepairArchive",
            "RebuildVolumes",
            "ZipWriteLimits",
            "MacMetadata",
            "ToggleStagedChanges",
            "ToggleDirectMode",
            "ForgetRememberedPassword",
            "ForgetAllRememberedPasswords",
            "SelectByFilter",
            "EditPresets",
            "ToggleCollectMode",
            "NewArchiveFromCollection",
            "ClearCollection",
        ]
    } else {
        &[]
    };
    // Only ArcForge Unpacker points to ArcForge.
    let expected: Vec<&str> = expected
        .iter()
        .copied()
        // A workspace of a test has no store.
        .chain(["ShowLevels"])
        .chain((!cfg!(arcforge_variant = "unpacker-free")).then_some("Help(CreatingArchives)"))
        // The privacy policy is that of the store's apps.
        .chain((!BuildVariant::CURRENT.is_sandboxed()).then_some("Help(PrivacyPolicy)"))
        .collect();
    let sorted = |names: Vec<String>| {
        let mut names = names;
        names.sort();
        names
    };
    assert_eq!(
        sorted(left_out),
        sorted(expected.iter().map(ToString::to_string).collect())
    );
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn the_macos_workspace_uses_the_metal_renderer() {
    let expected = if arcforge_platform_macos::supports_native_shell() {
        eframe::Renderer::Wgpu
    } else {
        eframe::Renderer::Glow
    };
    assert_eq!(native_options(None).renderer, expected);
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn the_workspace_can_continue_sidebar_material_behind_the_native_toolbar() {
    let viewport = native_options(None).viewport;
    assert_eq!(viewport.fullsize_content_view, Some(true));
    assert_eq!(viewport.titlebar_shown, Some(true));
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn reduce_motion_is_restored_if_style_initialization_resets_it() {
    let context = eframe::egui::Context::default();
    let mut shell = NativeShell::default();
    shell.apply_motion_preference(&context, true);
    assert_eq!(context.global_style().animation_time, 0.0);
    context.all_styles_mut(|style| style.animation_time = arcforge_ui_egui::pane_animation_time());
    shell.apply_motion_preference(&context, true);
    assert_eq!(context.global_style().animation_time, 0.0);
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn native_pane_geometry_tracks_ui_zoom_in_both_directions() {
    assert_eq!(egui_to_native_points(230, 2.0), 460);
    assert_eq!(egui_to_native_points(230, 0.75), 173);
    assert_eq!(egui_to_native_points(230, 0.0), 2);
}

/// The windows that ArcForge draws, for the questions that belong to them.
#[cfg(target_os = "linux")]
pub(crate) struct SystemWindows;

#[cfg(target_os = "linux")]
impl arcforge_ui_egui::ViewportWindows for SystemWindows {
    fn lend(
        &self,
        id: eframe::egui::ViewportId,
        use_window: &mut dyn FnMut(&dyn arcforge_ui_egui::ParentWindow),
    ) {
        eframe::with_immediate_window(id, |window| use_window(window));
    }

    fn tie(&self, window: arcforge_ui_egui::AlertParent, owner: arcforge_ui_egui::AlertParent) {
        // A Wayland window can only be given an owner by its own toolkit.
        if let (Some(window), Some(owner)) = (window.window, owner.window) {
            arcforge_platform_linux::keep_x11_window_over(window, owner);
        }
    }
}
