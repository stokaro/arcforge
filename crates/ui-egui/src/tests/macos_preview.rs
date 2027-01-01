//! C07, C10, C16 and C27. Exercise the boundary to the native viewer without
//! relying on any particular Quick Look generator installed on the test Mac.

use super::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

#[test]
fn a_mac_binary_preview_requires_a_payload_check_before_saying_verified() {
    // Two single-file RAR 5 archives with identical stored bytes. Only
    // the second file header carries a CRC for the payload.
    for (header, checked) in [
        ("715551971402020300032000000b", false),
        ("952c0e9b18020203040320df6e61ac00000b", true),
    ] {
        let hex = format!(
            "526172211a070100c51a333203010000{header}50726f66696c652e646174ff00801d77565103050400"
        );
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect();
        let mut fixture = Fixture::new(b"Profile.dat");
        fixture.path.set_extension("rar");
        fs::write(&fixture.path, bytes).unwrap();
        let context = egui::Context::default();
        configure_style(&context);
        let mut workspace = opened_workspace(&fixture, &context);
        workspace.set_native_toolbar_attached(true);
        workspace.set_native_inspector_in_titlebar(false);
        workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
        finish_job(&mut workspace);
        let preview = &workspace.preview.as_ref().unwrap().preview;
        assert_eq!(preview.bytes.as_slice(), [0xff, 0, 0x80]);
        assert_eq!(preview.crc32_verified, checked);
        let size = egui::vec2(1092.0, 666.0);
        let frame = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
        assert!(painted_text_rect(&frame, "View in Hex").is_some());
        assert_eq!(
            painted_text_rect(&frame, "Data verified · No visual preview").is_some(),
            checked
        );
        assert_eq!(workspace.status.contains("Data verified"), checked);
    }
}

#[test]
fn rendered_mac_documents_expose_the_visible_text_once_without_active_links_or_markup() {
    use egui::accesskit::Role;

    for (name, data) in [
        (
            "Notes.md",
            "# Morning ferry\n\n[Boarding time](https://fixture.invalid/)\n\n<script>Hidden script</script>",
        ),
        (
            "Notes.html",
            "<h1>Morning ferry</h1><p><a href='https://fixture.invalid/'>Boarding time</a></p><script>Hidden script</script>",
        ),
    ] {
        let fixture = Fixture::new(name.as_bytes());
        fs::write(&fixture.path, stored_zip(name.as_bytes(), data.as_bytes())).unwrap();
        let context = egui::Context::default();
        context.enable_accesskit();
        configure_style(&context);
        let mut workspace = opened_workspace(&fixture, &context);
        workspace.set_native_toolbar_attached(true);
        workspace.set_native_inspector_in_titlebar(false);
        workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
        finish_job(&mut workspace);
        let size = egui::vec2(1092.0, 666.0);
        native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
        let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
        let tree = output
            .platform_output
            .accesskit_update
            .expect("Mac accessibility tree");
        for expected in ["Morning ferry", "Boarding time"] {
            let mut matching = tree
                .nodes
                .iter()
                .filter(|(_, node)| node.role() != Role::TextRun)
                .filter(|(_, node)| node.label().or(node.value()) == Some(expected));
            let (_, node) = matching
                .next()
                .unwrap_or_else(|| panic!("{name} omitted {expected}"));
            assert_eq!(node.role(), Role::Label);
            assert!(node.bounds().is_some());
            assert!(matching.next().is_none(), "{name} repeated {expected}");
        }
        for text in tree
            .nodes
            .iter()
            .flat_map(|(_, node)| [node.label(), node.value()])
            .flatten()
        {
            assert!(!text.contains("fixture.invalid") && !text.contains("Hidden script"));
        }
    }
}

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
fn information_does_not_present_a_derived_stream_path_as_recorded_bytes() {
    use std::io::Write as _;
    let context = egui::Context::default();
    configure_style(&context);
    let mut fixture = Fixture::new(b"unused.txt");
    fixture.path = fixture.directory.join("notes.txt.gz");
    let mut encoder = flate2::write::GzEncoder::new(
        fs::File::create(&fixture.path).unwrap(),
        flate2::Compression::fast(),
    );
    encoder.write_all(b"Notes").unwrap();
    encoder.finish().unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(1), &context);
    let size = egui::vec2(1092.0, 900.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    workspace.dispatch_command(WorkspaceCommand::ToggleInspectorMetadata, &context);
    let output = native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
    assert!(workspace.native_metadata_control().unwrap().1);
    assert!(painted_text_rect(&output, "notes.txt").is_some());
    assert!(painted_text_rect(&output, "Original filename bytes").is_none());
    assert!(painted_text_rect(&output, "6E 6F 74 65 73 2E 74 78 74").is_none());
    assert!(painted_text_rect(&output, "Derived path").is_some());
    assert!(workspace.native_encoding_control().is_none());
}

#[test]
fn information_scrolls_each_keyboard_stop_into_view_before_handing_it_to_appkit() {
    let context = egui::Context::default();
    configure_style(&context);
    let fixture = Fixture::new(("Notes-".repeat(23) + "Original.txt").as_bytes());
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.set_native_keyboard_navigation(true);
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(1), &context);
    let size = egui::vec2(1092.0, 414.0);
    let mut index = 0;
    let mut frame = |workspace: &mut ArchiveWorkspace, events| {
        index += 1;
        native_workspace_frame(&context, workspace, size, index, events);
        let mut stop = None;
        workspace.enter_native_control(&context, |control| {
            stop = Some(control);
            true
        });
        stop
    };
    frame(&mut workspace, vec![]);
    frame(&mut workspace, vec![]);
    assert!(workspace.native_metadata_control().is_none());
    workspace.leave_native_control(NativeControl::InspectorPreview, true, &context);
    let disclosure = (0..10).find_map(|step| {
        let events = if step == 0 {
            vec![]
        } else {
            archive_key(egui::Key::Tab, egui::Modifiers::NONE)
        };
        frame(&mut workspace, events).or_else(|| (0..6).find_map(|_| frame(&mut workspace, vec![])))
    });
    assert_eq!(disclosure, Some(NativeControl::InspectorMetadata));
    assert!(workspace.native_metadata_control().is_some());
    workspace.dispatch_command(WorkspaceCommand::ToggleInspectorMetadata, &context);
    frame(&mut workspace, vec![]);
    assert!(workspace.native_encoding_control().is_none());
    workspace.leave_native_control(NativeControl::InspectorMetadata, true, &context);
    let next = (0..10).find_map(|_| frame(&mut workspace, vec![]));
    assert_eq!(next, Some(NativeControl::InspectorEncoding));
    assert!(workspace.native_encoding_control().is_some());
    workspace.leave_native_control(NativeControl::InspectorEncoding, false, &context);
    let previous = (0..10).find_map(|_| frame(&mut workspace, vec![]));
    assert_eq!(previous, Some(NativeControl::InspectorMetadata));
    assert!(workspace.native_metadata_control().is_some());
}

#[test]
fn information_can_scroll_to_the_saved_suffix_past_the_normal_label_limit() {
    let context = egui::Context::default();
    configure_style(&context);
    let path = "Notes📚_".repeat(160) + "Original.txt";
    assert!(path.chars().count() > 1024);
    let fixture = Fixture::new(path.as_bytes());
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.edit(
        EditAction::Rename {
            key: RowKey::Entry(0),
            name: "Draft.txt".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    assert!(workspace.toolbar_state().dirty);
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(1), &context);
    let mut index = 0;
    let mut frame = |workspace: &mut ArchiveWorkspace, events| {
        index += 1;
        native_workspace_frame(
            &context,
            workspace,
            egui::vec2(1092.0, 960.0),
            index,
            events,
        )
    };
    frame(&mut workspace, vec![]);
    frame(&mut workspace, vec![]);
    workspace.dispatch_command(WorkspaceCommand::ToggleInspectorMetadata, &context);
    let output = frame(&mut workspace, vec![]);
    let (label, _) = painted_text_rect(&output, "Saved path").unwrap();
    let hover = label.left_bottom() + egui::vec2(43.0, 30.0);
    frame(
        &mut workspace,
        vec![
            egui::Event::PointerMoved(hover),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -1800.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    for _ in 0..4 {
        let output = frame(&mut workspace, vec![]);
        if let Some((suffix, clip)) = painted_text_rect(&output, "Original.txt")
            && clip.expand(0.5).contains_rect(suffix)
        {
            return;
        }
    }
    panic!("the saved suffix was not reachable");
}

#[test]
fn information_exposes_the_saved_name_when_a_rename_is_staged() {
    let context = egui::Context::default();
    configure_style(&context);
    let fixture = Fixture::new(b"News.txt");
    let original = fs::read(&fixture.path).unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.edit(
        EditAction::Rename {
            key: RowKey::Entry(0),
            name: "Draft.txt".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(1), &context);
    let size = egui::vec2(1092.0, 900.0);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    assert!(painted_text_rect(&output, "Draft.txt").is_some());
    assert!(painted_text_rect(&output, "Filename and Archive Metadata").is_some());
    assert!(painted_text_rect(&output, "Original filename bytes").is_none());
    assert!(!workspace.native_metadata_control().unwrap().1);
    assert!(workspace.native_encoding_control().is_none());
    workspace.dispatch_command(WorkspaceCommand::ToggleInspectorMetadata, &context);
    let output = native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
    let (toggle, expanded) = workspace.native_metadata_control().unwrap();
    assert!(expanded);
    let (bytes, clip) = painted_text_rect(&output, "4E 65 77 73 2E 74 78 74").expect("News.txt");
    assert!(clip.expand(0.5).contains_rect(bytes));
    assert!(painted_text_rect(&output, "News.txt").is_some());
    assert!(painted_text_rect(&output, "Original filename bytes").is_some());
    assert!(toggle.bottom() < bytes.top());
    assert!(workspace.native_encoding_control().unwrap().top() > bytes.bottom());
    assert_eq!(workspace.selected, Some(0));
    assert_eq!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .entry(0)
            .unwrap()
            .name
            .display,
        "Draft.txt"
    );
    assert!(workspace.toolbar_state().dirty);
    assert!(workspace.current.is_none());
    workspace.source_changed = true;
    let output = native_workspace_frame(&context, &mut workspace, size, 4, vec![]);
    assert!(workspace.native_encoding_control().is_none());
    assert!(workspace.native_metadata_control().is_none());
    assert!(painted_text_rect(&output, "Original filename bytes").is_none());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn opening_from_the_hex_inspector_keeps_the_same_verified_bytes_and_mode() {
    let context = egui::Context::default();
    let (_fixture, mut workspace, bytes) = open_picture(&context);
    let original = workspace.preview.as_ref().unwrap().preview.bytes.clone();
    assert_eq!(*original, bytes);
    assert!(workspace.preview_show_image);
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(2), &context);
    workspace.dispatch_command(WorkspaceCommand::OpenPreviewWindow, &context);
    assert!(workspace.preview_hex && !workspace.preview_show_image);
    assert!(workspace.quick_look_raster(0).is_none());
    assert!(workspace.current.is_none());
    assert!(Arc::ptr_eq(
        &original,
        &workspace.preview.as_ref().unwrap().preview.bytes
    ));
    workspace.close_preview_window();
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(0), &context);
    workspace.dispatch_command(WorkspaceCommand::OpenPreviewWindow, &context);
    assert!(workspace.preview_show_image);
    assert!(Arc::ptr_eq(
        &original,
        &workspace.preview.as_ref().unwrap().preview.bytes
    ));
}

#[test]
fn opening_a_text_member_from_hex_keeps_offsets_until_the_next_preview() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"Notes.txt");
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let row = workspace.preview.as_ref().unwrap().hex_row(0);
    assert!(!workspace.preview_hex);
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(2), &context);
    workspace.dispatch_command(WorkspaceCommand::OpenPreviewWindow, &context);
    let mut output = context.run_ui(Default::default(), |ui| {
        workspace.preview_view(ui, PreviewDisplay::Window);
    });
    output.textures_delta.clear();
    assert!(painted_text_rect(&output, &row).is_some());
    assert!(painted_text_rect(&output, "Fixture preview").is_none());
    workspace.close_preview_window();
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(0), &context);
    workspace.dispatch_command(WorkspaceCommand::OpenPreviewWindow, &context);
    assert!(!workspace.preview_hex);
    assert_eq!(workspace.selected, Some(0));
}

#[test]
fn opening_from_hex_during_a_read_does_not_change_the_next_overview() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"Notes.txt");
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace.dispatch_command(WorkspaceCommand::SelectInspectorTab(2), &context);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    let read = workspace.preview_request.unwrap().ticket;
    workspace.dispatch_command(WorkspaceCommand::OpenPreviewWindow, &context);
    assert_eq!(workspace.preview_request.unwrap().ticket, read);
    finish_job(&mut workspace);
    assert!(workspace.preview_hex);
    workspace.close_preview_window();
    workspace.show_inspector = false;
    workspace.dispatch_command(WorkspaceCommand::OpenPreviewWindow, &context);
    assert!(!workspace.preview_hex);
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
