//! Pictures of images in the Icons view (#51).

use std::time::{Duration, Instant};

use image::{DynamicImage, ImageFormat, Rgb, RgbImage};

use super::*;

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut output = std::io::Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(RgbImage::from_pixel(width, height, Rgb([30, 120, 210])))
        .write_to(&mut output, ImageFormat::Png)
        .unwrap();
    output.into_inner()
}

/// Frames of the Icons view until every image has a picture or none.
fn pictures(
    workspace: &mut ArchiveWorkspace,
    context: &egui::Context,
    images: usize,
) -> (std::collections::BTreeMap<EntryId, Option<[usize; 2]>>, u32) {
    let started = Instant::now();
    for frame in 1.. {
        native_workspace_frame(context, workspace, egui::vec2(1200.0, 800.0), frame, vec![]);
        let pictures = workspace.thumbnails.as_ref().unwrap().pictures();
        if pictures.len() == images {
            return (pictures, frame);
        }
        assert!(started.elapsed() < Duration::from_secs(20), "{pictures:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
    unreachable!()
}

#[test]
fn the_icons_view_shows_small_pictures_of_the_images_it_can_read() {
    let fixture = Fixture::new(b"unused.txt");
    let too_large = vec![0; 17 * 1024 * 1024];
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"wide.png", &png(400, 100)),
            (b"tiny.png", &png(8, 8)),
            (b"broken.png", b"no image"),
            (b"large.png", &too_large),
            (b"note.txt", b"text"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let ids: Vec<_> = workspace
        .document
        .as_ref()
        .unwrap()
        .snapshot
        .entries
        .iter()
        .map(|entry| entry.id)
        .collect();
    assert!(workspace.thumbnails.is_none(), "only the Icons view reads");

    workspace.dispatch_command(WorkspaceCommand::ViewIcons, &context);
    finish_job(&mut workspace);
    let (pictures, last_frame) = pictures(&mut workspace, &context, 4);
    assert_eq!(pictures[&ids[0]], Some([48, 12]), "keeps the proportions");
    assert_eq!(pictures[&ids[1]], Some([8, 8]), "is not enlarged");
    assert_eq!(pictures[&ids[2]], None);
    assert_eq!(pictures[&ids[3]], None);
    assert!(!pictures.contains_key(&ids[4]));

    // Another archive starts without the pictures of this one.
    let other = Fixture::new(b"other.txt");
    workspace.open(other.path.clone(), &context);
    finish_job(&mut workspace);
    native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(1200.0, 800.0),
        last_frame + 1,
        vec![],
    );
    assert!(workspace.thumbnails.as_ref().unwrap().pictures().is_empty());
}
