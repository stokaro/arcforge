//! ArcForge Unpacker (#643) changes and creates nothing. These tests
//! run in the full build, as the interface's other tests do, and with
//! `cargo xtask test --variant unpacker-free` in the edition's own build,
//! whose core has only the ZIP and TAR readers; `crates/core/tests/unpacker.rs`
//! tests that core.

use arcforge_core::BuildVariant;

use super::*;
use crate::WorkspaceCommand as C;

fn run(workspace: &mut ArchiveWorkspace, command: C, context: &egui::Context) {
    workspace.dispatch_command(command, context);
    finish_job(workspace);
}

fn unpacker(path: &std::path::Path, context: &egui::Context) -> ArchiveWorkspace {
    let mut workspace = ArchiveWorkspace {
        edition: BuildVariant::UnpackerFree.into(),
        ..ArchiveWorkspace::default()
    };
    workspace.open(path.to_owned(), context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    workspace
}

/// ArcForge Unpacker reads and extracts a ZIP. A command that would
/// create a file or change the archive does nothing when a shell sends it
/// anyway, and the worker refuses such a job.
#[test]
fn the_unpacker_changes_and_creates_nothing() {
    use crate::recovery::RecoveryTask;

    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    drop(moving_workspace(&fixture, &context));
    let before = fs::read(&fixture.path).unwrap();
    let mut workspace = unpacker(&fixture.path, &context);
    select_entry(&mut workspace, "notes.txt");
    let state = workspace.toolbar_state();
    assert!(state.can_extract_all && state.can_extract_selected && state.can_test);
    assert!(state.can_preview);
    assert!(!state.can_delete && !state.can_add && !state.can_new_folder);
    assert!(!state.can_rename && !state.can_move && !state.can_copy);
    assert!(!state.can_save && !state.can_save_as && !state.can_undo);
    for command in [
        C::DeleteSelected,
        C::RenameSelected,
        C::NewFolder,
        C::Cut,
        C::Copy,
        C::Paste,
        C::AddFiles(UpdateMode::AddReplace),
        C::AddFolder(UpdateMode::AddReplace),
        C::PortableCleanup,
        C::ConvertFilenamesToUtf8,
        C::Undo,
        C::Redo,
        C::Save,
        C::SaveAs,
        C::MoveArchive(MoveTarget::Rename),
        C::MoveArchive(MoveTarget::Trash),
        C::NewArchive,
        C::RepairArchive,
        C::RebuildVolumes,
        C::ZipWriteLimits,
        C::ForgetAllRememberedPasswords,
    ] {
        run(&mut workspace, command.clone(), &context);
        assert!(!workspace.has_staged_edits(), "{command:?}");
        assert!(workspace.native_picker_request.is_none(), "{command:?}");
        assert!(workspace.new_archive.is_none(), "{command:?}");
        assert!(workspace.relocating.is_none(), "{command:?}");
        assert!(workspace.write_limits_dialog.is_none(), "{command:?}");
        assert!(!workspace.has_clipboard_items(), "{command:?}");
    }
    // A comment is an edit as well; the window does not start the job.
    workspace.edit(crate::edits::EditAction::Comment("A note".into()), &context);
    assert!(workspace.current.is_none());
    let repair = crate::jobs::Task::Recovery(RecoveryTask::Repair {
        source: fixture.path.clone(),
        destination: fixture.directory.join("repaired.zip"),
        #[cfg(target_os = "macos")]
        snapshot: None,
        #[cfg(not(target_os = "macos"))]
        password: None,
    });
    assert!(crate::edition::check(BuildVariant::Full.into(), &repair).is_ok());
    let refused = crate::edition::check(BuildVariant::UnpackerFree.into(), &repair).unwrap_err();
    assert!(refused.to_string().contains("does not have this command"));
    assert_eq!(fs::read(&fixture.path).unwrap(), before);
}

/// A file dropped on the open archive is not added: the window opens it as
/// an archive instead.
#[test]
fn a_drop_on_the_unpackers_archive_adds_nothing() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    drop(moving_workspace(&fixture, &context));
    let before = fs::read(&fixture.path).unwrap();
    let note = fixture.directory.join("note.txt");
    fs::write(&note, b"note").unwrap();
    let mut workspace = unpacker(&fixture.path, &context);
    super::disk_drop::drop_from_disk(&mut workspace, &context, [note]);
    finish_job(&mut workspace);
    assert!(workspace.add_review.is_none());
    assert!(!workspace.has_staged_edits());
    assert_eq!(fs::read(&fixture.path).unwrap(), before);
}

/// The empty window offers Open Archive, and no New Archive.
#[test]
fn the_empty_window_offers_no_new_archive() {
    let size = egui::vec2(1100.0, 700.0);
    for (edition, new_archive) in [
        (BuildVariant::Full, true),
        (BuildVariant::UnpackerFree, false),
    ] {
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace {
            edition: edition.into(),
            ..ArchiveWorkspace::default()
        };
        let frame = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
        assert!(painted_text_rect(&frame, crate::STARTUP_ACTIONS[0]).is_some());
        assert_eq!(
            painted_text_rect(&frame, crate::STARTUP_ACTIONS[1]).is_some(),
            new_archive,
            "{edition:?}"
        );
    }
}

/// One line at the lower edge of the empty window points to ArcForge, as one
/// link (#1163). It moves nothing and is absent from the other editions.
#[test]
fn only_the_unpackers_empty_window_points_to_arcforge() {
    const LINE: &str = "ArcForge creates ZIP files. Pro opens RAR and 7z. View in App Store";
    for size in [
        egui::vec2(1100.0, 700.0),
        egui::vec2(1024.0, 681.0),
        egui::vec2(760.0, 420.0),
    ] {
        for (edition, shown) in [
            (BuildVariant::Full, false),
            (BuildVariant::AppStore, false),
            (BuildVariant::UnpackerFree, true),
        ] {
            let context = egui::Context::default();
            context.enable_accesskit();
            let mut workspace = ArchiveWorkspace {
                edition: edition.into(),
                ..ArchiveWorkspace::default()
            };
            let frame = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
            let links: Vec<_> = (frame.platform_output.accesskit_update.as_ref())
                .expect("an accessibility tree")
                .nodes
                .iter()
                .filter(|(_, node)| node.role() == egui::accesskit::Role::Link)
                .collect();
            assert_eq!(links.len(), usize::from(shown), "{edition:?} {size:?}");
            if let [(_, link)] = links[..] {
                let bounds = link.bounds().expect("bounds");
                if size.x >= 1024.0 {
                    assert!(
                        bounds.height() <= 28.0,
                        "wrapped line at {size:?}: {bounds:?}"
                    );
                }
                assert_eq!(link.label(), Some(LINE));
                assert!(bounds.y1 <= f64::from(size.y), "{bounds:?} in {size:?}");
                let (open, _) = painted_text_rect(&frame, crate::STARTUP_ACTIONS[0]).unwrap();
                assert!(f64::from(open.max.y) <= bounds.y0, "{open:?} {bounds:?}");
            }
        }
    }
}

/// A dropped file meets the same two readers as one opened from the menu.
#[cfg(all(target_os = "macos", arcforge_variant = "unpacker-free"))]
#[test]
fn an_encrypted_pdf_in_a_plain_zip_keeps_its_verified_bytes_in_hex() {
    let pdf = include_bytes!("../../../../tests/fixtures/pdf/aes-256.pdf");
    let fixture = Fixture::new(b"Overview.pdf");
    let archive = stored_zip(b"Overview.pdf", pdf);
    fs::write(&fixture.path, &archive).unwrap();
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = unpacker(&fixture.path, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let preview = workspace.preview.as_ref().unwrap();
    assert!(preview.pdf);
    assert_eq!(preview.preview.bytes.as_slice(), pdf);
    let first = &preview.hex_row(0)[..33]; // Offset and the first eight PDF bytes.
    let size = egui::vec2(1092.0, 666.0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    let mut index = 0;
    let center = loop {
        index += 1;
        let frame = native_workspace_frame(&context, &mut workspace, size, index, vec![]);
        if let Some((button, clip)) = painted_text_rect(&frame, "View in Hex") {
            assert!(clip.contains_rect(button));
            assert!(
                painted_text_rect(&frame, "ArcForge Unpacker can’t preview encrypted PDFs.")
                    .is_some()
            );
            break button.center();
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Missing encrypted PDF fallback"
        );
        std::thread::sleep(std::time::Duration::from_millis(15));
    };
    let hex = click_workspace(
        &context,
        &mut workspace,
        size,
        center,
        egui::PointerButton::Primary,
        index + 1,
    );
    assert_eq!(workspace.toolbar_state().inspector_tab, 2);
    assert!(painted_text_rect(&hex, first).is_some());
    assert!(workspace.current.is_none());
    assert!(workspace.toolbar_state().can_extract_selected);
    assert!(workspace.open_failure_alert().is_none());
    assert_eq!(workspace.selected, Some(0));
    assert_eq!(fs::read(&fixture.path).unwrap(), archive);
}

/// In the edition's own build a RAR named like a ZIP, a gzip file without a
/// TAR archive in it and an encrypted ZIP are refused with the reason, and
/// nothing opens (#643). The full build reads RAR, so only that build runs
/// this.
#[cfg(arcforge_variant = "unpacker-free")]
#[test]
fn a_drop_of_what_the_unpacker_does_not_open_is_refused() {
    use std::io::Write;

    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gzip.write_all(b"plain text\n").unwrap();
    // The fixture's ZIP with the encryption flag set in its headers.
    let mut encrypted = fs::read(&fixture.path).unwrap();
    for (signature, flags) in [(b"PK\x03\x04", 6), (b"PK\x01\x02", 8)] {
        let at = encrypted
            .windows(4)
            .position(|window| window == signature)
            .unwrap();
        encrypted[at + flags] |= 1;
    }
    // The alert's reason, and the start of what the window says without a
    // desktop to hand the file to.
    const SCOPE: &str = "ArcForge Unpacker opens ZIP archives and TAR archives";
    let password = "ArcForge Unpacker opens archives without a password only.";
    for (name, bytes, says, inline) in [
        (
            "Field Data.zip",
            include_bytes!("../../../../tests/fixtures/rars/rar50/multifile.rar").to_vec(),
            "which ArcForge Unpacker does not open",
            SCOPE,
        ),
        (
            "Notes.tar.gz",
            gzip.finish().unwrap(),
            "holds no TAR archive",
            SCOPE,
        ),
        ("Sealed.zip", encrypted, "is encrypted", password),
    ] {
        let dropped = fixture.directory.join(name);
        fs::write(&dropped, &bytes).unwrap();
        let mut workspace = ArchiveWorkspace {
            edition: BuildVariant::UnpackerFree.into(),
            ..ArchiveWorkspace::default()
        };
        super::disk_drop::drop_from_disk(&mut workspace, &context, [dropped.clone()]);
        finish_job(&mut workspace);
        let message = workspace
            .open_failure_alert()
            .map(|alert| format!("{} {}", alert.question, alert.detail))
            .or_else(|| workspace.error.clone())
            .unwrap_or_else(|| panic!("{name}: nothing was said"));
        assert!(
            message.contains(says) || message.starts_with(inline),
            "{name}: {message}"
        );
        // It names the application that opens the file, and no price.
        let level = if name == "Sealed.zip" {
            "Free level of ArcForge"
        } else {
            "ArcForge Pro and Ultimate"
        };
        assert!(
            message.contains(level) && !message.contains('$'),
            "{name}: {message}"
        );
        assert!(workspace.document.is_none(), "{name} opened");
        assert_eq!(fs::read(&dropped).unwrap(), bytes, "{name} changed");
    }
}

#[test]
fn the_unpacker_link_survives_zoom_and_does_not_depend_on_color_for_increased_contrast() {
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        let context = egui::Context::default();
        context.set_theme(theme);
        context.set_zoom_factor(2.0);
        let mut workspace = ArchiveWorkspace {
            edition: BuildVariant::UnpackerFree.into(),
            ..ArchiveWorkspace::default()
        };
        for (native, size) in [
            (true, egui::vec2(512.0, 384.0)),
            (false, egui::vec2(468.0, 358.0)),
            (false, egui::vec2(512.0, 384.0)),
        ] {
            workspace.set_native_toolbar_attached(native);
            for (index, increase) in [false, true, false].into_iter().enumerate() {
                workspace.set_increased_contrast(increase);
                let mut frame = || {
                    native_workspace_frame(&context, &mut workspace, size, index as u32 + 1, vec![])
                };
                frame();
                let output = frame();
                let (shape, clip) = output
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t)
                            if t.galley.job.text.starts_with("ArcForge creates ZIP") =>
                        {
                            Some((t, s.clip_rect))
                        }
                        _ => None,
                    })
                    .expect("one line about ArcForge");
                let line = shape.galley.rect.translate(shape.pos.to_vec2());
                assert!(clip.contains_rect(line), "{line:?} outside {clip:?}");
                assert!(!shape.galley.elided);
                let open = workspace.native_startup_controls()[0]
                    .or_else(|| {
                        painted_text_rect(&output, crate::STARTUP_ACTIONS[0]).map(|(rect, _)| rect)
                    })
                    .expect("Open Archive");
                assert!(open.bottom() < line.top(), "{open:?} overlaps {line:?}");
                let sections = &shape.galley.job.sections;
                let action = &sections.last().unwrap().format;
                assert_eq!(action.underline.width > 0.0, increase);
                if increase {
                    assert_eq!(action.color, sections[0].format.color);
                    assert!(
                        super::palette::contrast(
                            action.color,
                            context.global_style().visuals.panel_fill
                        ) >= 7.0
                    );
                }
            }
        }
    }
}
