use super::*;
use std::time::{Duration, Instant};

#[test]
fn undo_cannot_adopt_a_different_file_at_the_opened_path() {
    let context = egui::Context::default();
    let first = Fixture::new(b"Rose.txt");
    let other = Fixture::new(b"Mint.txt");
    let mut workspace = opened_workspace(&first, &context);
    workspace.edit(EditAction::Comment("Pending".into()), &context);
    finish_job(&mut workspace);
    assert!(workspace.has_unsaved_changes());
    fs::rename(&other.path, &first.path).unwrap();
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert!(!workspace.has_unsaved_changes());
    let mut pending = None;
    workspace.request_macos_share(&context, &mut pending, bind);
    assert!(outcome(&mut workspace, &mut pending).is_none());
}

fn bind(path: &std::path::Path) -> Option<(fs::File, PathBuf)> {
    Some((fs::File::open(path).ok()?, path.to_owned()))
}

fn outcome(
    workspace: &mut ArchiveWorkspace,
    pending: &mut Option<ArchiveShare<fs::File>>,
) -> Option<fs::File> {
    let until = Instant::now() + Duration::from_secs(10);
    while pending.is_some() {
        let result = workspace.take_macos_share(pending);
        if result.is_some() {
            return result;
        }
        assert!(Instant::now() < until, "file check did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

#[test]
fn share_uses_only_the_saved_file_and_keeps_selection() {
    let fixture = Fixture::new(b"Rose.txt");
    let original = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    assert!(!ArchiveWorkspace::default().can_share_archive());
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.select_row(0, egui::Modifiers::NONE);
    let selected = workspace.selected;
    assert!(selected.is_some());
    assert!(workspace.can_share_archive());
    let mut pending = None;
    workspace.request_macos_share(&context, &mut pending, bind);
    assert!(pending.is_some());
    workspace.request_macos_share(&context, &mut pending, |_| panic!("duplicate request"));
    let mut shared = outcome(&mut workspace, &mut pending).unwrap();
    let mut bytes = vec![];
    std::io::Read::read_to_end(&mut shared, &mut bytes).unwrap();
    assert_eq!(bytes, original);
    assert_eq!(workspace.selected, selected);
    workspace.edit(EditAction::Comment("Pending".into()), &context);
    finish_job(&mut workspace);
    assert!(!workspace.can_share_archive());
    let mut pending = None;
    workspace.request_macos_share(&context, &mut pending, bind);
    assert!(outcome(&mut workspace, &mut pending).is_none());
    assert!(workspace.has_unsaved_changes());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn a_replaced_file_or_a_new_document_cannot_inherit_a_share_request() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"Rose.txt");
    let replacement = Fixture::new(b"Mint.txt");
    let mut workspace = opened_workspace(&fixture, &context);
    let mut pending = None;
    workspace.request_macos_share(&context, &mut pending, bind);
    workspace.open(replacement.path.clone(), &context);
    finish_job(&mut workspace);
    assert!(outcome(&mut workspace, &mut pending).is_none());
    assert_eq!(
        workspace.macos_title_source(),
        Some(replacement.path.as_path())
    );
    fs::rename(&fixture.path, &replacement.path).unwrap();
    let mut pending = None;
    workspace.request_macos_share(&context, &mut pending, bind);
    assert!(outcome(&mut workspace, &mut pending).is_none());
    assert!(workspace.status.contains("share"), "{}", workspace.status);
    assert!(!workspace.can_share_archive());
}

#[test]
fn the_reference_must_resolve_to_the_opened_archive() {
    let context = egui::Context::default();
    let first = Fixture::new(b"Rose.txt");
    let other = Fixture::new(b"Mint.txt");
    let mut workspace = opened_workspace(&first, &context);
    let mut pending = None;
    let wrong = other.path.clone();
    workspace.request_macos_share(&context, &mut pending, move |_| bind(&wrong));
    assert!(outcome(&mut workspace, &mut pending).is_none());
    assert!(workspace.status.contains("share"), "{}", workspace.status);
}
