//! What a preview says about a picture of which a part is missing (#1122).

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// A PNG of 64 rows without its second half.
fn cut_png() -> Vec<u8> {
    let pixels = image::RgbImage::from_fn(64, 64, |x, y| {
        image::Rgb([(x * 37 + y * 101) as u8, (x * y) as u8, (x ^ (y * 7)) as u8])
    });
    let mut png = std::io::Cursor::new(Vec::new());
    pixels
        .write_to(&mut png, image::ImageFormat::Png)
        .expect("encode PNG");
    let mut png = png.into_inner();
    png.truncate(png.len() / 2);
    png
}

fn check(workspace: &mut ArchiveWorkspace, context: &egui::Context, note: &str) {
    assert!(note.starts_with("The file ends too early: "), "{note}");
    assert!(note.ends_with(" rows are missing."), "{note}");
    configure_style(context);
    native_workspace_frame(context, workspace, SIZE, 1, vec![]);
    let output = native_workspace_frame(context, workspace, SIZE, 2, vec![]);
    assert!(workspace.preview_texture.is_some(), "the rest is shown");
    assert!(painted_text_rect(&output, note).is_some(), "{note}");
}

#[test]
fn the_preview_says_how_much_of_a_damaged_picture_is_missing() {
    let fixture = Fixture::new(b"unused.txt");
    let png = cut_png();
    fs::write(&fixture.path, stored_zip(b"photo.png", &png)).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    // The window is drawn in the workspace, so its text is found only once.
    workspace.show_inspector = false;
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.open_preview_window(&context);
    let note = workspace.preview.as_ref().unwrap().image_note.clone();
    check(&mut workspace, &context, &note.expect("a note"));
}

#[test]
fn the_paged_preview_says_it_too() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(&fixture.path, stored_zip(b"photo.png", &cut_png())).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.show_inspector = false;
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    workspace.open_preview_window(&context);
    finish_job(&mut workspace);
    let document = workspace.document.clone().unwrap();
    workspace.load_range_page(document.clone(), 0, None, 0, &context);
    finish_job(&mut workspace);
    let page = workspace.range_preview.as_ref().unwrap();
    let source = Arc::clone(&page.source);
    let raster = page.raster.expect("PNG recognized");
    workspace.submit_preview_read(
        Task::PreviewImage {
            document,
            source,
            raster,
        },
        0,
        super::super::PreviewOrigin::Window,
        &context,
    );
    finish_job(&mut workspace);
    workspace.preview_show_image = true;
    let page = workspace.range_preview.as_ref().unwrap();
    let decoded = page.image.clone().unwrap().expect("shows what is left");
    check(&mut workspace, &context, &decoded.note.expect("a note"));
}
