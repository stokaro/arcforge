//! ArcForge Unpacker Free (#643) changes and creates nothing. These tests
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
        edition: BuildVariant::UnpackerFree,
        ..ArchiveWorkspace::default()
    };
    workspace.open(path.to_owned(), context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    workspace
}

/// ArcForge Unpacker Free reads and extracts a ZIP. A command that would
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
        password: None,
    });
    for edition in [BuildVariant::Full, BuildVariant::Free] {
        assert!(
            crate::edition::check(edition, &repair).is_ok(),
            "{edition:?}"
        );
    }
    let refused = crate::edition::check(BuildVariant::UnpackerFree, &repair).unwrap_err();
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
            edition,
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

/// A dropped file meets the same two readers as one opened from the menu.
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
    const SCOPE: &str = "ArcForge Unpacker Free opens ZIP archives and TAR archives";
    let password = "ArcForge Unpacker Free opens archives without a password only.";
    for (name, bytes, says, inline) in [
        (
            "Field Data.zip",
            b"Rar!\x1a\x07\x01\x00more".to_vec(),
            "which ArcForge Unpacker Free does not open",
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
            edition: BuildVariant::UnpackerFree,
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
        assert!(workspace.document.is_none(), "{name} opened");
        assert_eq!(fs::read(&dropped).unwrap(), bytes, "{name} changed");
    }
}
