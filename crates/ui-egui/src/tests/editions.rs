//! What a level of the app leaves out (#1161), and that nothing reaches it another
//! way. `tests/commands.rs` has the levels of each command and `tests/unpacker.rs`
//! ArcForge Unpacker.

use arcforge_core::archive::preset::PresetKind;
use arcforge_core::archive::rar::{RarVersion, RarWriteOptions};
use arcforge_core::archive::sevenz::SevenZipWriteOptions;
use arcforge_core::archive::stream::{StreamFormat, StreamWriteOptions};
use arcforge_core::archive::tar::{TarVariant, TarWriteOptions};
use arcforge_core::archive::wim::WimWriteOptions;
use arcforge_core::archive::{
    BatchOutput, CreateFormat, CreateOptions, InputLimits, StreamLimits, VolumeKind, VolumeOptions,
    create_archive_files, plan_create_batch_with_names, plan_new_archive_inputs,
};
use arcforge_core::{BuildVariant, Edition, Level};

use super::drag_targets::Frames;
use super::*;
use crate::WorkspaceCommand as C;
use crate::edits::EditAction;
use crate::jobs::Task;
use crate::new_archive::CreationPlan;
use crate::row_menu::{MenuCommand, MenuEntry};

const SIZE: egui::Vec2 = egui::vec2(1300.0, 780.0);

fn free() -> ArchiveWorkspace {
    ArchiveWorkspace {
        edition: BuildVariant::Free.into(),
        ..ArchiveWorkspace::default()
    }
}

fn opened(path: &std::path::Path, context: &egui::Context) -> ArchiveWorkspace {
    let mut workspace = free();
    workspace.open(path.to_owned(), context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    workspace
}

/// The ZIP of `moving_workspace`, opened without a purchase.
fn opened_zip(fixture: &Fixture, context: &egui::Context) -> ArchiveWorkspace {
    drop(moving_workspace(fixture, context));
    opened(&fixture.path, context)
}

fn run(workspace: &mut ArchiveWorkspace, command: C, context: &egui::Context) {
    workspace.dispatch_command(command, context);
    finish_job(workspace);
}

fn sold(level: Level) -> Edition {
    Edition {
        variant: BuildVariant::AppStore,
        level,
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_settings_reset_cannot_expand_to_automation_after_a_restore() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace {
        edition: sold(Level::Free),
        ..Default::default()
    };
    workspace.set_native_alerts(Box::new(|alert, _| {
        assert!(!alert.detail.contains("Saved filters"));
        let mut pending = true;
        Box::pin(std::future::poll_fn(move |_| {
            if std::mem::take(&mut pending) {
                std::task::Poll::Pending
            } else {
                std::task::Poll::Ready(NativeAlertAnswer::Action(0))
            }
        }))
    }));
    workspace.reset_settings_dialog = Some(preferences::ResetSettingsDialog::default());
    workspace.service_reset_settings(&NoNativeParent, &context);
    workspace.edition = sold(Level::Ultimate);
    workspace.service_reset_settings(&NoNativeParent, &context);
    assert!(workspace.reset_settings_dialog.is_none());
    assert!(
        workspace
            .error
            .as_deref()
            .is_some_and(|s| s.contains("reset"))
    );
    assert!(!workspace.status.contains("were reset"));
}

/// RAR and 7z archives, which need Pro.
fn archives_of_pro(fixture: &Fixture) -> [PathBuf; 2] {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let rar = fixture.directory.join("fixture.rar");
    fs::copy(fixtures.join("rars/rar50/multifile.rar"), &rar).unwrap();
    let hex = fs::read_to_string(fixtures.join("7zip-26.06-stored.hex")).unwrap();
    let digits: Vec<u8> = hex.bytes().filter(u8::is_ascii_hexdigit).collect();
    let bytes: Vec<u8> = digits
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    let sevenz = fixture.directory.join("fixture.7z");
    fs::write(&sevenz, bytes).unwrap();
    [rar, sevenz]
}

/// An archive that the free level reads, with every way to change it.
#[test]
fn a_zip_opens_for_free_and_nothing_changes_it() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_zip(&fixture, &context);
    let before = fs::read(&fixture.path).unwrap();
    select_entry(&mut workspace, "notes.txt");
    let reasons =
        crate::unavailable_reasons(workspace.document.as_ref().unwrap().snapshot.capabilities());
    assert!(reasons.is_empty(), "nothing advertises: {reasons:?}");
    let state = workspace.toolbar_state();
    assert!(state.can_extract_all && state.can_extract_selected && state.can_test);
    assert!(workspace.can_hand_out(), "Copy and a drag extract");
    assert!(workspace.can_move_archive(), "the file, not what is in it");
    for command in [
        C::DeleteSelected,
        C::RenameSelected,
        C::NewFolder,
        C::Copy,
        C::Paste,
        C::AddFiles(UpdateMode::AddReplace),
        C::AddFolder(UpdateMode::Synchronize),
        C::Undo,
        C::Redo,
        C::Save,
        C::SaveAs,
        C::ToggleDirectMode,
        C::ToggleCollectMode,
        C::ArchivePassword,
        C::ConvertArchive,
        C::RepairArchive,
    ] {
        run(&mut workspace, command.clone(), &context);
        assert!(!workspace.has_staged_edits(), "{command:?}");
        assert!(workspace.native_picker_request.is_none(), "{command:?}");
    }
    // Nor does what no command of the window asks for.
    for action in [
        EditAction::Delete {
            ids: BTreeSet::from([0]),
            folders: BTreeSet::new(),
            staged: BTreeSet::new(),
        },
        EditAction::Rename {
            key: RowKey::Entry(0),
            name: "other.txt".into(),
        },
    ] {
        workspace.edit(action, &context);
        if workspace.current.is_some() {
            finish_job(&mut workspace);
        }
        assert!(!workspace.has_staged_edits());
    }
    workspace.move_items(vec![RowKey::Entry(0)], "Archive".into(), &context);
    if workspace.current.is_some() {
        finish_job(&mut workspace);
    }
    assert!(!workspace.has_staged_edits());
    let copy = fixture.directory.join("copy.zip");
    workspace.start_save_as(copy.clone(), &context);
    if workspace.current.is_some() {
        finish_job(&mut workspace);
    }
    assert!(!copy.exists());
    assert_eq!(fs::read(&fixture.path).unwrap(), before);
}

/// Where the file of the archive is, is no change of the archive.
#[test]
fn the_file_of_an_archive_moves_for_free() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_zip(&fixture, &context);
    let folder = fixture.directory.join("Moved");
    fs::create_dir(&folder).unwrap();
    assert!(workspace.offers(&C::MoveArchive(crate::MoveTarget::Rename)));
    let move_into = |workspace: &mut ArchiveWorkspace, folder: &std::path::Path| {
        workspace.start_move(crate::relocation::Move::Into(folder.to_owned()), &context);
        super::relocation::finish_relocation(workspace, &context);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
    };
    move_into(&mut workspace, &folder);
    let name = fixture.path.file_name().unwrap();
    assert!(folder.join(name).exists() && !fixture.path.exists());
    assert_eq!(workspace.edition().level, Level::Free);

    // The archive is opened again where it is now, and is still the one that was open.
    workspace.edition = sold(Level::Pro);
    workspace.poll_background(&context);
    workspace.edition = sold(Level::Free);
    move_into(&mut workspace, &fixture.directory);
    assert!(fixture.path.exists());
    assert!(workspace.offers(&C::DeleteSelected));
    run(&mut workspace, C::ReopenArchive, &context);
    workspace.poll_background(&context);
    assert!(workspace.offers(&C::DeleteSelected));
}

/// The store, with what it was asked to show.
struct Shop(crate::Trial, std::sync::Mutex<Vec<Option<crate::Wanted>>>);

impl crate::Store for Shop {
    fn show(&self, wanted: Option<crate::Wanted>) {
        self.1.lock().unwrap().push(wanted);
    }

    fn trial(&self) -> crate::Trial {
        self.0
    }
}

/// The one alert for a file above the level: its kind, the level, and one button.
#[test]
fn a_file_above_the_level_is_named_with_the_level_that_opens_it() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let tests = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let mail = fixture.directory.join("mail.pst");
    fs::copy(tests.join("outlook/items.pst"), &mail).unwrap();
    let [rar, sevenz] = archives_of_pro(&fixture);
    let days = crate::Trial::Available { days: 14 };
    let running = crate::Trial::Running {
        until: std::time::SystemTime::now(),
    };
    let cased = crate::new_archive::platform_case;
    for (path, label, needed) in [
        (&rar, "RAR", Level::Pro),
        (&sevenz, "7z", Level::Pro),
        (&mail, "Outlook", Level::Ultimate),
    ] {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let product = needed.product();
        for (trial, button) in [
            (Some(days), cased("Try Free for 14 Days…")),
            (Some(running), format!("See {product}…")),
            (Some(crate::Trial::Over), format!("See {product}…")),
            (None, format!("About {product}")),
        ] {
            let mut workspace = free();
            let shop = trial.map(|trial| Arc::new(Shop(trial, Default::default())));
            if let Some(shop) = &shop {
                workspace.set_store(shop.clone());
            }
            workspace.open(path.clone(), &context);
            finish_job(&mut workspace);
            assert!(workspace.document.is_none());
            assert_eq!(workspace.error, None, "the alert says it");
            let alert = workspace.open_failure_alert().expect("the alert");
            assert_eq!(alert.question, format!("“{name}” opens with {product}."));
            assert!(alert.detail.contains(label), "{}", alert.detail);
            assert_eq!(
                alert.detail.contains("ArcForge Ultimate for 14 days"),
                trial == Some(days),
                "{}",
                alert.detail
            );
            assert_eq!(alert.kind, crate::AlertKind::Information);
            assert_eq!(alert.details, None);
            let buttons: Vec<_> = alert.actions.iter().map(|one| &*one.label).collect();
            assert_eq!(buttons, [button.as_str()]);
            let text = format!("{} {} {}", alert.question, alert.detail, workspace.status);
            for word in ["damage", "unknown", "recogni", "support", "error", "fail"] {
                assert!(!text.to_lowercase().contains(word), "{word}: {text}");
            }

            let Some(crate::open_failure::Pending::Ask(failed)) = workspace.open_failure.take()
            else {
                panic!("the alert waits");
            };
            let Some(shop) = shop else { continue };
            let action = workspace.failure_actions(&failed).remove(0);
            workspace.answer_open_failure(&failed, None, &context);
            assert!(shop.1.lock().unwrap().is_empty());
            workspace.answer_open_failure(&failed, Some(action), &context);
            let shown = shop.1.lock().unwrap();
            let [Some(wanted)] = &shown[..] else {
                panic!("{shown:?}");
            };
            assert_eq!(wanted.level, needed);
            // The window names the format as the alert does.
            assert!(alert.detail.contains(&wanted.format), "{}", alert.detail);
        }
        // With the level it opens.
        let mut workspace = ArchiveWorkspace {
            edition: sold(needed),
            ..ArchiveWorkspace::default()
        };
        workspace.open(path.clone(), &context);
        finish_job(&mut workspace);
        assert!(workspace.document.is_some(), "{name}: {}", workspace.status);
    }
}

/// Somebody who bought Pro and never used the trial can still try Ultimate.
#[test]
fn the_trial_is_offered_to_somebody_who_has_pro() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let tests = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let mail = fixture.directory.join("mail.pst");
    fs::copy(tests.join("outlook/items.pst"), &mail).unwrap();
    let mut workspace = ArchiveWorkspace {
        edition: sold(Level::Pro),
        ..ArchiveWorkspace::default()
    };
    let days = crate::Trial::Available { days: 14 };
    workspace.set_store(Arc::new(Shop(days, Default::default())));
    workspace.open(mail, &context);
    finish_job(&mut workspace);
    let alert = workspace.open_failure_alert().expect("the alert");
    assert_eq!(alert.question, "“mail.pst” opens with ArcForge Ultimate.");
    assert!(alert.actions[0].label.starts_with("Try"), "{alert:?}");
    assert!(alert.detail.contains("ArcForge Ultimate for 14 days"));
}

/// A damaged file, and one that is no archive, are not for sale.
#[test]
fn a_file_that_no_level_opens_is_not_offered_one() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let [_, sevenz] = archives_of_pro(&fixture);
    let cut = fixture.directory.join("cut.zip");
    drop(moving_workspace(&fixture, &context));
    let zip = fs::read(&fixture.path).unwrap();
    fs::write(&cut, &zip[..zip.len() / 2]).unwrap();
    let text = fixture.directory.join("text.7z");
    fs::write(&text, b"This is only text.").unwrap();
    assert!(sevenz.exists());
    for path in [cut, text] {
        let mut workspace = free();
        workspace.open(path.clone(), &context);
        finish_job(&mut workspace);
        let said = workspace
            .open_failure_alert()
            .map(|alert| format!("{} {}", alert.question, alert.detail))
            .unwrap_or_default()
            + workspace.error.as_deref().unwrap_or_default();
        assert!(!said.is_empty(), "{}", path.display());
        for level in [Level::Pro, Level::Ultimate] {
            assert!(!said.contains(level.product()), "{said}");
        }
    }
}

#[test]
fn files_dropped_on_a_free_archive_are_not_added() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let note = fixture.directory.join("note.txt");
    fs::write(&note, b"note").unwrap();
    let mut workspace = opened_zip(&fixture, &context);
    super::disk_drop::drop_from_disk(&mut workspace, &context, [note]);
    assert!(workspace.add_review.is_none());
    assert!(!workspace.has_staged_edits());
}

#[test]
fn dragging_inside_the_archive_moves_nothing() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_zip(&fixture, &context);
    // The drag starts all the same, as the files can go to Finder.
    workspace.set_native_archive_drag_attached(true);
    let mut frames = Frames::new(&context, SIZE);
    let source = frames.row(&mut workspace, "notes.txt");
    let archive = frames.row(&mut workspace, "Archive");
    frames.drag(&mut workspace, source, archive);
    let output = frames.send(&mut workspace, vec![egui::Event::PointerMoved(archive)]);
    assert!(painted_text_rect(&output, "Move 1 item").is_none());
    frames.release(&mut workspace, archive);
    assert!(!workspace.has_staged_edits(), "{}", workspace.status);
    // The copy modifier adds none either.
    frames.modifiers = if cfg!(target_os = "macos") {
        egui::Modifiers::ALT
    } else {
        egui::Modifiers::CTRL
    };
    frames.drag(&mut workspace, source, archive);
    frames.release(&mut workspace, archive);
    assert!(!workspace.has_staged_edits(), "{}", workspace.status);
}

#[test]
fn cut_and_the_rename_key_do_nothing_to_entries() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_zip(&fixture, &context);
    let mut frames = Frames::new(&context, SIZE);
    frames.send(&mut workspace, vec![]);
    select_entry(&mut workspace, "notes.txt");
    frames.send(&mut workspace, vec![]);
    for key in [egui::Key::F2, egui::Key::Enter] {
        frames.send(
            &mut workspace,
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(workspace.inline_rename.is_none(), "{key:?}");
    }
    run(&mut workspace, C::Cut, &context);
    assert!(!workspace.has_clipboard_items());
}

/// No line of a row's, the background's or a heading's menu is left out of
/// the edition, and none is there disabled.
#[test]
fn the_context_menus_have_no_left_out_command() {
    fn titles(entries: &[MenuEntry], found: &mut Vec<String>) {
        for entry in entries {
            match entry {
                MenuEntry::Item { title, .. } => found.push(title.to_lowercase()),
                MenuEntry::Submenu { title, entries, .. } => {
                    found.push(title.to_lowercase());
                    titles(entries, found);
                }
                MenuEntry::Separator => {}
            }
        }
    }
    let fixture = Fixture::new(b"unused.txt");
    let mut lines = [Vec::new(), Vec::new(), Vec::new()];
    for (edition, found) in [
        BuildVariant::Full,
        BuildVariant::Free,
        BuildVariant::UnpackerFree,
    ]
    .into_iter()
    .zip(&mut lines)
    {
        let context = egui::Context::default();
        let mut workspace = opened_zip(&fixture, &context);
        workspace.edition = edition.into();
        workspace.open(fixture.path.clone(), &context);
        finish_job(&mut workspace);
        workspace.set_native_context_menus(true);
        native_workspace_frame(&context, &mut workspace, SIZE, 0, vec![]);
        for (frame, name) in [(1, "notes.txt"), (10, "Docs")] {
            let output = native_workspace_frame(&context, &mut workspace, SIZE, frame, vec![]);
            let (label, _) = painted_text_rect(&output, name).expect("the row");
            click_workspace(
                &context,
                &mut workspace,
                SIZE,
                label.center(),
                egui::PointerButton::Secondary,
                frame + 1,
            );
            let menu = workspace.take_context_menu().expect("a menu request");
            titles(&menu.entries, found);
            workspace.answer_context_menu(None, &context);
        }
    }
    let [full, free, unpacker] = lines;
    for (title, in_free, in_unpacker) in [
        ("rename…", false, false),
        ("cut", false, false),
        ("copy", true, false),
        ("delete selected", false, false),
        ("preview", true, true),
    ] {
        assert!(full.iter().any(|line| line == title), "{title}: {full:?}");
        assert_eq!(free.iter().any(|line| line == title), in_free, "{title}");
        assert_eq!(
            unpacker.iter().any(|line| line == title),
            in_unpacker,
            "{title}: {unpacker:?}"
        );
    }
    for text in ["preset", "editor", "update", "freshen", "synchronize"] {
        for (edition, lines) in [("free", &free), ("unpacker", &unpacker)] {
            assert!(
                !lines.iter().any(|line| line.contains(text)),
                "{edition} {text}: {lines:?}"
            );
        }
    }
    for text in ["paste", "new folder", "add", "delete"] {
        for (edition, lines) in [("free", &free), ("unpacker", &unpacker)] {
            assert!(
                !lines.iter().any(|line| line.contains(text)),
                "{edition} {text}: {lines:?}"
            );
        }
    }
}

#[test]
fn settings_has_no_page_for_what_is_left_out() {
    let context = egui::Context::default();
    let pages = |edition: BuildVariant| -> Vec<String> {
        let mut workspace = ArchiveWorkspace {
            edition: edition.into(),
            ..ArchiveWorkspace::default()
        };
        workspace.set_form_host(crate::FormHost::Modeless);
        workspace.dispatch_command(C::OpenSettings, &context);
        workspace
            .form(crate::FormWindow::Settings, &context)
            .expect("the window is open")
            .pages
            .into_iter()
            .map(|page| page.title)
            .collect()
    };
    let full = pages(BuildVariant::Full);
    for (edition, left_out) in [
        (BuildVariant::Free, &["Filters", "Presets"][..]),
        (
            BuildVariant::UnpackerFree,
            &["Creating and Saving", "Filters", "Presets"],
        ),
    ] {
        let kept = pages(edition);
        let gone: Vec<_> = full
            .iter()
            .filter(|page| !kept.contains(page))
            .map(String::as_str)
            .collect();
        let expected: Vec<_> = left_out
            .iter()
            .map(|title| crate::new_archive::platform_case(title))
            .collect();
        assert_eq!(gone, expected, "{edition:?} {full:?}");
    }
}

/// The commands a search finds are the menus', so it has no left-out one.
#[test]
fn the_menus_lose_whole_submenus_and_no_separator_stays_alone() {
    fn check(entries: &[MenuEntry], path: &str) {
        let separator = |entry: &MenuEntry| matches!(entry, MenuEntry::Separator);
        assert!(!entries.first().is_some_and(separator), "{path}");
        assert!(!entries.last().is_some_and(separator), "{path}");
        assert!(
            !entries
                .windows(2)
                .any(|pair| separator(&pair[0]) && separator(&pair[1])),
            "{path}"
        );
        for entry in entries {
            if let MenuEntry::Submenu { title, entries, .. } = entry {
                assert!(
                    !title.contains("Update") && !title.contains("Preset"),
                    "{title}"
                );
                check(entries, title);
            }
        }
    }
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let workspace = opened_zip(&fixture, &context);
    check(&workspace.desktop_menus(), "the menu bar");
    assert_eq!(
        workspace.preset_menu(PresetKind::Extract),
        PresetMenu::default()
    );
}

/// The level of an archive inside another is asked in the same way. The outer one
/// stays open.
#[test]
fn an_archive_inside_another_needs_its_level_too() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let [rar, _] = archives_of_pro(&fixture);
    let inner = fs::read(rar).unwrap();
    fs::write(&fixture.path, stored_zip_entries(&[(b"inner.rar", &inner)])).unwrap();
    let mut workspace = opened(&fixture.path, &context);
    let days = crate::Trial::Available { days: 14 };
    workspace.set_store(Arc::new(Shop(days, Default::default())));
    workspace.open_file(0, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 0);
    let alert = workspace.open_failure_alert().expect("the alert");
    assert_eq!(
        alert.question,
        "“inner.rar” in “fixture.zip” opens with ArcForge Pro."
    );
    assert!(alert.actions[0].label.starts_with("Try"), "{alert:?}");
    assert!(workspace.document.is_some());

    // After the purchase it opens from the window that is there.
    workspace.open_failure = None;
    workspace.edition = sold(Level::Pro);
    workspace.open_file(0, &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(workspace.levels.depth(), 1);
}

/// What was begun with a level can be finished: the staged changes are saved, more are
/// made, and the archive has them. The next archive has only the level of now.
#[test]
fn an_open_archive_keeps_its_commands_when_the_level_goes_down() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    drop(moving_workspace(&fixture, &context));
    let mut workspace = ArchiveWorkspace {
        edition: sold(Level::Ultimate),
        ..ArchiveWorkspace::default()
    };
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    select_entry(&mut workspace, "notes.txt");
    run(&mut workspace, C::DeleteSelected, &context);
    assert!(workspace.has_staged_edits());

    workspace.edition = sold(Level::Free);
    workspace.poll_background(&context);
    assert_eq!(workspace.edition().level, Level::Ultimate);
    #[cfg(target_os = "macos")]
    assert!(
        workspace
            .diagnostics(&context)
            .contains("Edition: Mac App Store · Free"),
        "support must describe the current purchase even while this archive retains Ultimate"
    );
    run(&mut workspace, C::Undo, &context);
    run(&mut workspace, C::Redo, &context);
    run(&mut workspace, C::NewFolder, &context);
    run(&mut workspace, C::Save, &context);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    let left = entry_names(&workspace);
    assert!(!left.contains(&"notes.txt".to_owned()), "{left:?}");
    assert_eq!(left.len(), 4, "with the new folder: {left:?}");
    assert!(workspace.offers(&C::DeleteSelected), "it is still open");

    let other = fixture.directory.join("other.zip");
    fs::copy(&fixture.path, &other).unwrap();
    workspace.open(other, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.edition().level, Level::Free);
    assert!(!workspace.offers(&C::DeleteSelected));
}

/// More is there at once, for the archive that is open and without opening it again.
#[test]
fn an_open_archive_gets_the_commands_of_a_higher_level() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_zip(&fixture, &context);
    assert!(!workspace.offers(&C::DeleteSelected));
    workspace.edition = sold(Level::Pro);
    workspace.poll_background(&context);
    select_entry(&mut workspace, "notes.txt");
    assert!(workspace.offers(&C::DeleteSelected));
    assert!(workspace.toolbar_state().can_delete);
    run(&mut workspace, C::DeleteSelected, &context);
    run(&mut workspace, C::Save, &context);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(!entry_names(&workspace).contains(&"notes.txt".to_owned()));
}

/// The job that runs keeps the level that it began with, up and down.
#[test]
fn a_running_job_ends_as_it_began() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    drop(moving_workspace(&fixture, &context));
    let [rar, _] = archives_of_pro(&fixture);
    for (begin, then, opens) in [
        (Level::Pro, Level::Free, true),
        (Level::Free, Level::Pro, false),
    ] {
        let mut workspace = ArchiveWorkspace {
            edition: sold(begin),
            ..ArchiveWorkspace::default()
        };
        workspace.open(rar.clone(), &context);
        workspace.edition = sold(then);
        finish_job(&mut workspace);
        assert_eq!(workspace.document.is_some(), opens, "{begin:?} {then:?}");
        assert_eq!(workspace.open_failure_alert().is_none(), opens);
    }

    let mut workspace = ArchiveWorkspace {
        edition: sold(Level::Pro),
        ..ArchiveWorkspace::default()
    };
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    select_entry(&mut workspace, "notes.txt");
    run(&mut workspace, C::DeleteSelected, &context);
    workspace.dispatch_command(C::Save, &context);
    workspace.edition = sold(Level::Free);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(!workspace.has_staged_edits());
}

/// Each window keeps the level of its own archive, and an empty one has none to keep.
#[test]
fn a_level_that_goes_down_leaves_each_window_its_archive() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    drop(moving_workspace(&fixture, &context));
    let window = |path: Option<&std::path::Path>| {
        let mut workspace = ArchiveWorkspace {
            edition: sold(Level::Pro),
            ..ArchiveWorkspace::default()
        };
        if let Some(path) = path {
            workspace.open(path.to_owned(), &context);
            finish_job(&mut workspace);
        }
        workspace
    };
    let (mut open, mut empty) = (window(Some(&fixture.path)), window(None));
    for workspace in [&mut open, &mut empty] {
        workspace.poll_background(&context);
        workspace.edition = sold(Level::Free);
        workspace.poll_background(&context);
    }
    assert!(open.offers(&C::DeleteSelected) && open.offers(&C::ConvertArchive));
    assert!(!empty.offers(&C::DeleteSelected) && !empty.offers(&C::ConvertArchive));
    open.dispatch_command(C::CloseArchive, &context);
    open.poll_background(&context);
    assert!(open.document.is_none());
    assert!(!open.offers(&C::DeleteSelected));
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn the_native_archive_drag_obeys_the_editions_transfer_capability() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_archive_drag_attached(true);
    for (edition, available) in [
        (BuildVariant::Full, true),
        (BuildVariant::Free, true),
        (BuildVariant::UnpackerFree, false),
    ] {
        workspace.edition = edition.into();
        assert_eq!(workspace.can_begin_archive_drag(), available, "{edition:?}");
    }
}

/// Each format in several files, as the full edition writes it.
fn sets() -> Vec<(&'static str, CreateOptions)> {
    use arcforge_core::archive::MIN_VOLUME_SIZE as SIZE;
    let rar = |version| {
        CreateFormat::Rar(RarWriteOptions {
            version,
            level: 1,
            solid: false,
            volume_size: Some(SIZE),
            recovery_record: None,
            recovery_volumes: None,
        })
    };
    let stream = StreamWriteOptions {
        format: StreamFormat::Gzip,
        level: 1,
    };
    let tar = |compression| {
        CreateFormat::Tar(TarWriteOptions {
            variant: TarVariant::Pax,
            compression,
        })
    };
    let numbered = VolumeKind::Numbered;
    [
        ("a.zip", CreateFormat::Zip, Some(VolumeKind::Native)),
        ("b.zip", CreateFormat::Zip, Some(numbered)),
        (
            "a.7z",
            CreateFormat::SevenZip(SevenZipWriteOptions::level(1)),
            Some(numbered),
        ),
        ("a.tar", tar(None), Some(numbered)),
        ("a.tar.gz", tar(Some(stream)), Some(numbered)),
        ("a.cab", CreateFormat::Cab, Some(numbered)),
        (
            "a.wim",
            CreateFormat::Wim(WimWriteOptions::default()),
            Some(numbered),
        ),
        ("noise.bin.gz", CreateFormat::Stream(stream), Some(numbered)),
        ("a.rar", rar(RarVersion::Rar5), None),
        ("old.rar", rar(RarVersion::Rar4), None),
    ]
    .into_iter()
    .map(|(name, format, kind)| {
        let options = CreateOptions {
            format,
            volumes: kind.map(|kind| VolumeOptions { size: SIZE, kind }),
            ..CreateOptions::default()
        };
        (name, options)
    })
    .collect()
}

/// A file that needs several volumes, and the plans of an archive of it.
fn planned(fixture: &Fixture) -> (Vec<u8>, [CreationPlan; 2]) {
    let mut state = 0x2545_f491_u32;
    let noise: Vec<u8> = (0..200_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect();
    let file = fixture.directory.join("noise.bin");
    fs::write(&file, &noise).unwrap();
    let limits = InputLimits::default();
    let cancel = CancellationToken::new();
    let files = [file];
    let one = plan_new_archive_inputs(&files, &limits, &cancel).unwrap();
    let each = plan_create_batch_with_names(&files, BatchOutput::Zip, None, None, &limits, &cancel);
    (
        noise,
        [
            CreationPlan::Combined(Arc::new(one)),
            CreationPlan::Separate(Arc::new(each.unwrap())),
        ],
    )
}

/// An archive in several files is a part of Pro, in every format: the check
/// before the worker refuses each task that writes one.
#[test]
fn no_task_writes_an_archive_in_several_files() {
    let fixture = Fixture::new(b"unused.txt");
    let (_, plans) = planned(&fixture);
    for (name, options) in sets() {
        for inputs in &plans {
            let tasks = |options: &CreateOptions| {
                [
                    Task::CheckCreation {
                        inputs: inputs.clone(),
                        options: options.clone(),
                        encrypted: false,
                        place: None,
                    },
                    Task::Create {
                        inputs: inputs.clone(),
                        destination: fixture.directory.join(name),
                        options: options.clone(),
                        protection: crate::new_archive::Protection::none(),
                        mode: ViewMode::Outline,
                        after: None,
                    },
                ]
            };
            for task in tasks(&options) {
                let error = crate::edition::check(BuildVariant::Free.into(), &task).unwrap_err();
                assert!(
                    error.to_string().contains("this edition"),
                    "{name}: {error}"
                );
                crate::edition::check(BuildVariant::Full.into(), &task).unwrap();
            }
            // As one file, the free level writes the formats it has.
            let mut one = options.clone();
            one.volumes = None;
            if Level::Free.creates(one.format) {
                for task in tasks(&one) {
                    crate::edition::check(BuildVariant::Free.into(), &task).unwrap();
                }
            }
        }
    }
}

/// The commands that a menu offers now, with those of its submenus.
fn offered(entries: &[MenuEntry]) -> Vec<MenuCommand> {
    let mut commands = Vec::new();
    for entry in entries {
        match entry {
            MenuEntry::Item {
                enabled: true,
                command,
                ..
            } => commands.push(command.clone()),
            MenuEntry::Submenu {
                enabled: true,
                entries,
                ..
            } => commands.extend(offered(entries)),
            _ => {}
        }
    }
    commands
}

/// It reads such an archive like any other, and does not change it.
#[test]
fn an_archive_in_several_files_opens_and_extracts_and_nothing_changes_it() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (noise, [plan, _]) = planned(&fixture);
    let CreationPlan::Combined(inputs) = plan else {
        unreachable!("the first plan is one archive")
    };
    let free = ["a.zip", "b.zip", "a.tar", "a.tar.gz"];
    for (name, options) in sets().into_iter().filter(|(name, _)| free.contains(name)) {
        let created = create_archive_files(
            &inputs,
            &fixture.directory.join(name),
            &options,
            None,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        let volumes = created.report.volumes;
        assert!(volumes.len() > 2, "{name}");
        for volume in [&volumes[0], &volumes[volumes.len() - 1]] {
            let mut workspace = opened(volume, &context);
            workspace.select_row(0, egui::Modifiers::NONE);
            let state = workspace.toolbar_state();
            assert!(state.can_extract_all && state.can_test, "{name}");
            let document = workspace.document.clone().unwrap();
            for entries in [
                workspace.desktop_menus(),
                workspace.background_menu(),
                workspace.row_menu(&document, &RowKey::Entry(0)),
            ] {
                for command in offered(&entries) {
                    let changes = matches!(
                        &command,
                        MenuCommand::Workspace(
                            C::DeleteSelected
                                | C::RenameSelected
                                | C::NewFolder
                                | C::AddFiles(_)
                                | C::AddFolder(_)
                                | C::Cut
                                | C::Paste
                                | C::Save
                                | C::SaveAs
                                | C::ArchivePassword
                                | C::ConvertFilenamesToUtf8
                                | C::PortableCleanup
                                | C::ConvertArchive
                                | C::ToggleDirectMode
                        )
                    );
                    assert!(!changes, "{name}: {command:?}");
                }
            }
            workspace.edit(
                EditAction::Delete {
                    ids: BTreeSet::from([0]),
                    folders: BTreeSet::new(),
                    staged: BTreeSet::new(),
                },
                &context,
            );
            if workspace.current.is_some() {
                finish_job(&mut workspace);
            }
            assert!(!workspace.has_staged_edits(), "{name}");
            workspace.error = None;

            let out = fixture.directory.join("out");
            fs::create_dir(&out).unwrap();
            workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
            workspace.extraction.placement = Placement::NewDirectory;
            let target = workspace.extraction.target();
            start_default_extraction(&mut workspace, &context);
            finish_job(&mut workspace);
            assert!(workspace.error.is_none(), "{name}: {:?}", workspace.error);
            assert_eq!(fs::read(target.join("noise.bin")).unwrap(), noise, "{name}");
            fs::remove_dir_all(&out).unwrap();
        }

        // The full edition changes numbered files and saves them as one.
        if name != "a.zip" {
            let before: Vec<_> = volumes.iter().map(|path| fs::read(path).unwrap()).collect();
            let mut full = ArchiveWorkspace::default();
            full.open(volumes[0].clone(), &context);
            finish_job(&mut full);
            full.select_row(0, egui::Modifiers::NONE);
            run(&mut full, C::DeleteSelected, &context);
            let state = full.toolbar_state();
            assert!(state.can_save_as && !state.can_save, "{name}");
            let copy = fixture.directory.join(format!("copy-{name}"));
            full.start_save_as(copy.clone(), &context);
            finish_job(&mut full);
            assert!(full.error.is_none(), "{name}: {:?}", full.error);
            let mut again = ArchiveWorkspace::default();
            again.open(copy, &context);
            finish_job(&mut again);
            assert_eq!(entry_names(&again), [""; 0], "{name}");
            let after: Vec<_> = volumes.iter().map(|path| fs::read(path).unwrap()).collect();
            assert!(before == after, "{name}: the volumes changed");
        }
    }
}

/// The full edition opens a set that needed one volume from that file, and
/// saves a change over it. Some formats are known only by the name before the
/// number.
#[test]
fn a_set_of_one_volume_opens_and_is_saved_over() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (noise, [plan, _]) = planned(&fixture);
    let CreationPlan::Combined(inputs) = plan else {
        unreachable!("the first plan is one archive")
    };
    let mut sets = sets();
    for format in StreamFormat::ALL {
        let Some(create) = CreateFormat::stream(format) else {
            continue;
        };
        let options = |format| CreateOptions {
            format,
            volumes: Some(VolumeOptions {
                size: 1 << 20,
                kind: VolumeKind::Numbered,
            }),
            ..CreateOptions::default()
        };
        let suffix = format.extension();
        let name: &str = Box::leak(format!("noise.bin.{suffix}").into_boxed_str());
        sets.push((name, options(create)));
        let tar = options(CreateFormat::Tar(TarWriteOptions {
            variant: TarVariant::Pax,
            compression: Some(StreamWriteOptions { format, level: 1 }),
        }));
        if tar.volumes_problem().is_none() {
            sets.push((Box::leak(format!("b.tar.{suffix}").into_boxed_str()), tar));
        }
    }
    for (index, (name, mut options)) in sets.into_iter().enumerate() {
        if let Some(volumes) = &mut options.volumes {
            volumes.size = 1 << 20;
        }
        if let CreateFormat::Rar(rar) = &mut options.format {
            rar.volume_size = Some(1 << 20);
        }
        let folder = fixture.directory.join(format!("set-{index}"));
        fs::create_dir(&folder).unwrap();
        let created = create_archive_files(
            &inputs,
            &folder.join(name),
            &options,
            None,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        let path = created.report.file_to_open(&folder.join(name)).to_owned();
        assert!(created.report.volumes.len() < 2, "{name}");
        let mut workspace = ArchiveWorkspace::default();
        workspace.open(path.clone(), &context);
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{name}: {:?}", workspace.error);
        workspace.review_extraction_parent(ExtractionScope::All, folder.clone(), false);
        workspace.extraction.placement = Placement::NewDirectory;
        let target = workspace.extraction.target();
        start_default_extraction(&mut workspace, &context);
        finish_job(&mut workspace);
        assert_eq!(fs::read(target.join("noise.bin")).unwrap(), noise, "{name}");
        workspace.select_row(0, egui::Modifiers::NONE);
        if workspace.toolbar_state().can_delete {
            run(&mut workspace, C::DeleteSelected, &context);
            run(&mut workspace, C::Save, &context);
            assert!(workspace.error.is_none(), "{name}: {:?}", workspace.error);
            assert!(!workspace.has_staged_edits(), "{name}");
            let mut again = ArchiveWorkspace::default();
            again.open(path, &context);
            finish_job(&mut again);
            assert!(again.error.is_none(), "{name}: {:?}", again.error);
            assert_eq!(entry_names(&again), [""; 0], "{name}");
        } else {
            // A RAR volume is not changed, whether it is alone or not, nor
            // is a TAR in Brotli, which has no checksum of its data.
            let fixed = matches!(
                options.format,
                CreateFormat::Cab | CreateFormat::Stream(_) | CreateFormat::Rar(_)
            );
            assert!(fixed || name.ends_with(".tar.br"), "{name} can be changed");
        }
    }
}
