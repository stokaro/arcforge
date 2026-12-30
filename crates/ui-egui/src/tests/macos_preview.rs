//! C10, C16 and C27. Exercise the boundary to the native viewer without
//! relying on any particular Quick Look generator installed on the test Mac.

use super::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

fn open_picture(context: &egui::Context) -> (Fixture, ArchiveWorkspace, Vec<u8>) {
    let fixture = Fixture::new(b"Lake.png");
    let mut image = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(32, 24)
        .write_to(&mut image, image::ImageFormat::Png)
        .unwrap();
    let bytes = image.into_inner();
    fs::write(&fixture.path, stored_zip(b"Lake.png", &bytes)).unwrap();
    configure_style(context);
    let mut workspace = opened_workspace(&fixture, context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.set_view(ViewMode::Icons, context);
    finish_job(&mut workspace);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, context);
    finish_job(&mut workspace);
    assert!(workspace.preview.as_ref().unwrap().preview.crc32_verified);
    (fixture, workspace, bytes)
}

pub(super) fn prepare_image(context: &egui::Context, workspace: &mut ArchiveWorkspace) {
    context.set_embed_viewports(false);
    let document = workspace.document.clone().unwrap();
    workspace.open_preview_window(context);
    // The encoder has a single slot shared by all Mac preview windows.
    // Poll through the same deciding and preparing states as the UI.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !matches!(workspace.quick_look_phase, quick_look::Phase::Ready { .. }) {
        assert!(Instant::now() < deadline, "no Quick Look raster");
        assert!(workspace.prepare_quick_look(context, &document, document.entry(0).unwrap()));
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn draw_window(context: &egui::Context, workspace: &mut ArchiveWorkspace) {
    context
        .run_ui(Default::default(), |ui| {
            workspace.preview_view(ui, PreviewDisplay::Window);
        })
        .textures_delta
        .clear();
}

#[test]
fn information_uses_the_original_image_dimensions_when_the_preview_was_reduced() {
    let fixture = Fixture::new(b"Lake.png");
    let mut image = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(3072, 24)
        .write_to(&mut image, image::ImageFormat::Png)
        .unwrap();
    fs::write(&fixture.path, stored_zip(b"Lake.png", &image.into_inner())).unwrap();
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let raster = workspace.preview.as_ref().unwrap().image.as_ref().unwrap();
    assert!(raster.resolution()[0] < 3072);
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(1), &context);
    let size = egui::vec2(900.0, 580.0);
    let _ = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    assert!(painted_text_rect(&output, "3072 × 24").is_some());
    assert!(painted_text_rect(&output, "Recorded CRC32").is_some());
    workspace.source_changed = true;
    let changed = native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
    assert!(painted_text_rect(&changed, "3072 × 24").is_none());
    assert!(painted_text_rect(&changed, "Recorded CRC32").is_none());
}

#[test]
fn a_renderer_failure_preserves_the_original_bytes_and_selection() {
    let context = egui::Context::default();
    let (fixture, mut workspace, bytes) = open_picture(&context);
    let calls = Rc::new(Cell::new(0));
    workspace.set_embedded_quick_look(|_, _| true, {
        let calls = calls.clone();
        move |request| {
            if let EmbeddedQuickLookRequest::Show { .. } = request {
                calls.set(calls.get() + 1);
            }
            false
        }
    });
    let request = workspace.request;
    prepare_image(&context, &mut workspace);
    draw_window(&context, &mut workspace);
    assert!(matches!(
        workspace.quick_look_phase,
        quick_look::Phase::ArcForge
    ));
    let window = workspace.preview_window.expect("keep the built-in viewer");
    draw_window(&context, &mut workspace);
    assert_eq!(calls.get(), 1);
    workspace.preview_show_image = false;
    workspace.preview_hex = true;
    draw_window(&context, &mut workspace);
    assert_eq!(workspace.request, request);
    assert_eq!(workspace.preview_window, Some(window));
    assert_eq!(workspace.selected, Some(0));
    let preview = workspace.preview.as_ref().unwrap();
    assert!(preview.image.is_some());
    assert_eq!(preview.preview.bytes.as_slice(), bytes);
    assert!(workspace.toolbar_state().can_extract_selected);
    assert_eq!(
        fs::read(&fixture.path).unwrap(),
        stored_zip(b"Lake.png", &bytes)
    );
}

#[test]
fn a_changed_archive_retires_the_hidden_window_and_previous_pixels() {
    let context = egui::Context::default();
    let (fixture, mut workspace, _) = open_picture(&context);
    let size = egui::vec2(1280.0, 800.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    assert!(workspace.thumbnails.is_some());
    workspace.start_entry_hash(0, &context);
    finish_job(&mut workspace);
    assert!(workspace.entry_hash(0).unwrap().sha256.is_some());
    let visible = Rc::new(Cell::new(false));
    workspace.set_embedded_quick_look(|_, _| true, {
        let visible = visible.clone();
        move |request| {
            visible.set(matches!(request, EmbeddedQuickLookRequest::Show { .. }));
            visible.get()
        }
    });
    prepare_image(&context, &mut workspace);
    draw_window(&context, &mut workspace);
    assert!(visible.get());

    let newer = stored_zip(b"Lake.png", b"Another revision");
    fs::write(&fixture.path, &newer).unwrap();
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    assert!(workspace.source_changed);
    // A minimized window polls, but AppKit need not request a new frame.
    workspace.poll_background(&context);
    assert!(
        !visible.get(),
        "the previous revision is still in Quick Look"
    );
    assert!(workspace.preview_window.is_none());
    assert!(
        workspace.preview.is_none(),
        "the Inspector retained the previous bytes"
    );
    assert!(workspace.thumbnails.is_none());
    let frame = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    assert!(workspace.entry_hash(0).is_none());
    assert!(painted_text_rect(&frame, "Reopen the archive to preview this file.").is_some());
    assert!(
        workspace.thumbnails.is_none(),
        "do not queue another stale thumbnail"
    );
    assert!(workspace.toolbar_state().can_reopen);
    assert_eq!(workspace.selected, Some(0));
    assert_eq!(fs::read(&fixture.path).unwrap(), newer);
}
