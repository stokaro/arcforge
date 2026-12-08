//! The inspector's macOS metadata (#554): the section on an item, the view
//! of its AppleDouble file, the way between them, and the states a read can
//! end in.

use super::*;
use crate::apple_double_view::{Part, State, ValueCommand};
use crate::{PasswordAnswer, Zeroizing};
use arcforge_core::archive::{StreamLimits, read_apple_double};

/// The ZIP `ditto -c -k --sequesterRsrc` wrote on macOS (see
/// docs/apple-double.md#fixtures).
const SEQUESTERED: &str =
    include_str!("../../../../tests/fixtures/ditto-macos-appledouble-sequestered.zip.hex");
/// Tall enough that the whole inspector is drawn without scrolling.
const SIZE: egui::Vec2 = egui::vec2(1280.0, 4000.0);

thread_local! {
    static FRAME: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The next frame's index: egui's clock must not go back.
fn next(frames: u32) -> u32 {
    FRAME.with(|frame| {
        let index = frame.get() + 1;
        frame.set(index + frames);
        index
    })
}

fn draw(context: &egui::Context, workspace: &mut ArchiveWorkspace) -> egui::FullOutput {
    native_workspace_frame(context, workspace, SIZE, next(0), vec![])
}

fn click(
    context: &egui::Context,
    workspace: &mut ArchiveWorkspace,
    output: &egui::FullOutput,
    text: &str,
) {
    let (rect, _) = painted_text_rect(output, text).unwrap_or_else(|| panic!("{text}"));
    click_workspace(
        context,
        workspace,
        SIZE,
        rect.center(),
        egui::PointerButton::Primary,
        next(3),
    );
}

fn unhex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
    digits
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

/// The bytes macOS wrote for `Notes/a.txt`: Finder info `TEXTttxt`,
/// `com.apple.provenance` and `com.example.note`.
fn finder_member() -> Vec<u8> {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(&fixture.path, unhex(SEQUESTERED)).unwrap();
    let document = fixture.document();
    let id = entry_id(&document, "__MACOSX/Notes/._a.txt");
    read_apple_double(
        &document.snapshot,
        id,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

/// An AppleDouble file with empty Finder info and a resource fork of
/// `fork` bytes.
fn fork_member(fork: usize) -> Vec<u8> {
    let mut member = vec![0, 5, 22, 7, 0, 2, 0, 0];
    member.extend([0; 16]);
    member.extend(2_u16.to_be_bytes());
    for (id, offset, length) in [(9_u32, 50_u32, 32_u32), (2, 82, fork as u32)] {
        member.extend(id.to_be_bytes());
        member.extend(offset.to_be_bytes());
        member.extend(length.to_be_bytes());
    }
    member.extend([0; 32]);
    member.extend((0..fork).map(|index| index as u8));
    member
}

fn entry_id(document: &PreparedDocument, path: &str) -> EntryId {
    document
        .snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == path)
        .unwrap_or_else(|| panic!("{path}"))
        .id
}

fn workspace_for(
    entries: &[(&[u8], &[u8])],
    context: &egui::Context,
) -> (Fixture, ArchiveWorkspace) {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(&fixture.path, stored_zip_entries(entries)).unwrap();
    let workspace = tabbed(opened_workspace(&fixture, context));
    (fixture, workspace)
}

fn tabbed(mut workspace: ArchiveWorkspace) -> ArchiveWorkspace {
    workspace.set_native_toolbar_attached(true);
    workspace.set_native_inspector_in_titlebar(false);
    workspace
}

/// Show `path` in the list and select it, as Show AppleDouble File does.
fn reveal(workspace: &mut ArchiveWorkspace, context: &egui::Context, path: &str) {
    let id = entry_id(workspace.document.as_ref().unwrap(), path);
    workspace.reveal_entry(id, context);
    finish_job(workspace);
    draw(context, workspace);
    finish_job(workspace);
    assert_eq!(workspace.selected, Some(id), "{path} is selected");
    assert_eq!(workspace.selection_count(), 1);
}

/// Run frames until the read of `member` ends, and one more to draw it.
fn settle(
    workspace: &mut ArchiveWorkspace,
    context: &egui::Context,
    member: EntryId,
) -> egui::FullOutput {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        draw(context, workspace);
        finish_job(workspace);
        if !matches!(
            workspace.apple_double.state(member),
            State::Reading { .. } | State::Unread
        ) {
            return draw(context, workspace);
        }
        assert!(std::time::Instant::now() < deadline, "the read did not end");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn painted(output: &egui::FullOutput, text: &str) -> bool {
    let found = painted_text_rect(output, text).is_some();
    if !found && std::env::var_os("AD_DUMP").is_some() {
        fn walk(shape: &egui::epaint::Shape, texts: &mut Vec<String>) {
            match shape {
                egui::epaint::Shape::Text(text) => {
                    texts.push(format!("{:?} {:?}", text.galley.job.text, text.pos))
                }
                egui::epaint::Shape::Vec(shapes) => {
                    shapes.iter().for_each(|shape| walk(shape, texts))
                }
                _ => {}
            }
        }
        let mut texts = Vec::new();
        output
            .shapes
            .iter()
            .for_each(|shape| walk(&shape.shape, &mut texts));
        eprintln!("missing {text:?}; painted: {texts:#?}");
    }
    found
}

#[test]
fn an_item_shows_its_metadata_and_the_way_to_its_appledouble_file() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"unused.txt");
    fs::write(&fixture.path, unhex(SEQUESTERED)).unwrap();
    let mut workspace = tabbed(opened_workspace(&fixture, &context));
    reveal(&mut workspace, &context, "Notes/a.txt");
    let document = workspace.document.clone().unwrap();
    let member = entry_id(&document, "__MACOSX/Notes/._a.txt");
    let output = settle(&mut workspace, &context, member);
    for text in [
        "Plain text",
        &crate::new_archive::platform_case("macOS Metadata"),
        "Stored in the archive in __MACOSX/Notes/._a.txt",
        &crate::new_archive::platform_case("Show AppleDouble File"),
        "Finder info · 2 attributes",
        &crate::new_archive::platform_case("Finder Info"),
        "“TEXT”",
        "“ttxt”",
        &crate::new_archive::platform_case("Extended Attributes"),
        "com.example.note",
        "Text · 14 bytes",
        "Not set by extraction: the system manages it.",
    ] {
        assert!(painted(&output, text), "{text}");
    }
    // The button selects the AppleDouble file, which names its item.
    click(
        &context,
        &mut workspace,
        &output,
        &crate::new_archive::platform_case("Show AppleDouble File"),
    );
    finish_job(&mut workspace);
    draw(&context, &mut workspace);
    finish_job(&mut workspace);
    assert_eq!(workspace.selected, Some(member));
    let output = settle(&mut workspace, &context, member);
    for text in [
        "AppleDouble file",
        "Metadata for “a.txt”",
        "Show “a.txt”",
        "“TEXT”",
        "com.example.note",
    ] {
        assert!(painted(&output, text), "{text}");
    }
    // Its File tab shows the metadata, not a preview of its bytes.
    assert!(!painted(&output, "Preview unavailable for this file."));
    click(&context, &mut workspace, &output, "Show “a.txt”");
    finish_job(&mut workspace);
    draw(&context, &mut workspace);
    assert_eq!(workspace.selected, Some(entry_id(&document, "Notes/a.txt")));
}

#[test]
fn a_reveal_clears_a_search_that_hides_the_file_and_opens_its_folder() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"unused.txt");
    fs::write(&fixture.path, unhex(SEQUESTERED)).unwrap();
    for mode in [ViewMode::Outline, ViewMode::List, ViewMode::Columns] {
        let mut workspace = tabbed(opened_workspace(&fixture, &context));
        workspace.set_view(mode, &context);
        finish_job(&mut workspace);
        workspace.query = "b.txt".into();
        workspace.filter(&context);
        finish_job(&mut workspace);
        reveal(&mut workspace, &context, "__MACOSX/Notes/Sub/._d.txt");
        assert!(workspace.query.is_empty(), "{mode:?}");
        reveal(&mut workspace, &context, "Notes/Sub/d.txt");
    }
}

#[test]
fn an_orphan_says_it_describes_no_item() {
    let context = egui::Context::default();
    let member = finder_member();
    let (_fixture, mut workspace) = workspace_for(
        &[
            (b"Notes/a.txt", b"alpha\n"),
            (b"Notes/._lonely.txt", &member),
        ],
        &context,
    );
    reveal(&mut workspace, &context, "Notes/._lonely.txt");
    let id = workspace.selected.unwrap();
    let output = settle(&mut workspace, &context, id);
    for text in [
        "Metadata for “lonely.txt”",
        "No matching item",
        "Nothing named “Notes/lonely.txt” is in the archive. Extraction treats this file as an ordinary file.",
        "com.example.note",
        "AppleDouble file",
    ] {
        assert!(painted(&output, text), "{text}");
    }
    assert!(!painted(&output, "Show “lonely.txt”"));
}

#[test]
fn an_item_with_two_appledouble_files_lists_both_and_reads_neither() {
    let context = egui::Context::default();
    let member = finder_member();
    let (_fixture, mut workspace) = workspace_for(
        &[
            (b"Notes/a.txt", b"alpha\n"),
            (b"Notes/._a.txt", &member),
            (b"__MACOSX/Notes/._a.txt", &member),
        ],
        &context,
    );
    reveal(&mut workspace, &context, "Notes/a.txt");
    let output = draw(&context, &mut workspace);
    assert!(painted(
        &output,
        "More than one AppleDouble file describes “a.txt”, so extraction applies none of them and treats each as an ordinary file:"
    ));
    assert!(painted(&output, "Notes/._a.txt"));
    assert!(painted(&output, "__MACOSX/Notes/._a.txt"));
    assert!(workspace.apple_double.export.is_none());
    for path in ["Notes/._a.txt", "__MACOSX/Notes/._a.txt"] {
        let id = entry_id(workspace.document.as_ref().unwrap(), path);
        assert!(matches!(workspace.apple_double.state(id), State::Unread));
    }
    // Each file names the other.
    reveal(&mut workspace, &context, "Notes/._a.txt");
    let id = workspace.selected.unwrap();
    let output = settle(&mut workspace, &context, id);
    assert!(painted(&output, "__MACOSX/Notes/._a.txt"));
    assert!(painted(&output, "com.example.note"));
}

#[test]
fn changing_the_selection_cancels_a_read_and_keeps_no_result() {
    let context = egui::Context::default();
    let member = finder_member();
    let (_fixture, mut workspace) = workspace_for(
        &[
            (b"a.txt", b"alpha\n"),
            (b"._a.txt", &member),
            (b"b.txt", b"bravo\n"),
        ],
        &context,
    );
    reveal(&mut workspace, &context, "a.txt");
    let id = entry_id(workspace.document.as_ref().unwrap(), "._a.txt");
    // The frame that selected the item started the read.
    assert!(matches!(
        workspace.apple_double.state(id),
        State::Reading { .. } | State::Read(_)
    ));
    reveal(&mut workspace, &context, "b.txt");
    // No read runs for a file the inspector no longer shows; one that had
    // finished keeps its result, one that had not is gone.
    assert_eq!(workspace.apple_double.reading(), None);
    assert!(matches!(
        workspace.apple_double.state(id),
        State::Unread | State::Read(_)
    ));
    // Selecting the item again reads it again and shows the result.
    reveal(&mut workspace, &context, "a.txt");
    let output = settle(&mut workspace, &context, id);
    assert!(painted(&output, "com.example.note"));
}

#[test]
fn a_large_file_waits_to_be_asked_and_its_read_can_be_canceled() {
    let context = egui::Context::default();
    let fork = 1_200_000;
    let member = fork_member(fork);
    let (_fixture, mut workspace) =
        workspace_for(&[(b"big.bin", b"data"), (b"._big.bin", &member)], &context);
    reveal(&mut workspace, &context, "big.bin");
    let id = entry_id(workspace.document.as_ref().unwrap(), "._big.bin");
    let output = draw(&context, &mut workspace);
    assert!(matches!(workspace.apple_double.state(id), State::Waiting));
    let read = crate::new_archive::platform_case("Read Metadata");
    assert!(painted(&output, &read));
    // Asked, and canceled at once.
    workspace.start_apple_double_read(
        &workspace
            .document
            .as_ref()
            .unwrap()
            .snapshot
            .apple_double_member(id)
            .unwrap(),
        true,
        &context,
    );
    workspace.apple_double.cancel_by_user();
    let output = draw(&context, &mut workspace);
    assert!(matches!(workspace.apple_double.state(id), State::Canceled));
    assert!(painted(&output, "Reading was canceled."));
    // Asked again with the button: no limit but the AppleDouble size.
    click(&context, &mut workspace, &output, &read);
    let output = settle(&mut workspace, &context, id);
    assert!(painted(
        &output,
        &crate::new_archive::platform_case("Resource Fork")
    ));
    assert!(painted(&output, &super::detailed_size(fork as u64)));
    // The fork's bytes are paged; Export Value… writes all of them.
    workspace.run_apple_double_command(
        ValueCommand::Export {
            member: id,
            part: Part::ResourceFork,
        },
        &context,
    );
    assert_eq!(
        workspace.native_picker_request,
        Some(NativePickerPurpose::ExportAppleDoubleValue)
    );
    assert_eq!(
        workspace.apple_double.export.as_ref().unwrap().name,
        "big.bin resource fork.rsrc"
    );
    let destination = _fixture.directory.join("fork.rsrc");
    workspace.native_picker_request = None;
    workspace.export_apple_double_value(destination.clone(), &context);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !workspace.status.starts_with("Exported") {
        draw(&context, &mut workspace);
        assert!(std::time::Instant::now() < deadline, "{}", workspace.status);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(fs::read(&destination).unwrap(), &member[82..]);
    assert!(
        workspace.status.contains("“fork.rsrc”"),
        "{}",
        workspace.status
    );
}

#[test]
fn copy_value_gives_the_text_or_the_bytes_and_export_names_the_value() {
    let context = egui::Context::default();
    let member = finder_member();
    let (fixture, mut workspace) =
        workspace_for(&[(b"a.txt", b"alpha\n"), (b"._a.txt", &member)], &context);
    reveal(&mut workspace, &context, "a.txt");
    let id = entry_id(workspace.document.as_ref().unwrap(), "._a.txt");
    settle(&mut workspace, &context, id);
    let note = Part::Attribute(1);
    // A value is copied off the interface thread, as it may be large.
    let mut copy = |part| {
        workspace.run_apple_double_command(ValueCommand::CopyValue { member: id, part }, &context);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let output = draw(&context, &mut workspace);
            if let Some(text) =
                output
                    .platform_output
                    .commands
                    .iter()
                    .find_map(|command| match command {
                        egui::OutputCommand::CopyText(text) => Some(text.clone()),
                        _ => None,
                    })
            {
                break text;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    assert_eq!(copy(note), "tagged by test");
    // Bytes are copied as hex rows.
    let copied = copy(Part::FinderInfo);
    assert!(
        copied.starts_with("00000000  54 45 58 54 74 74 78 74 "),
        "{copied}"
    );
    workspace.run_apple_double_command(
        ValueCommand::Export {
            member: id,
            part: note,
        },
        &context,
    );
    assert_eq!(
        workspace.apple_double.export.as_ref().unwrap().name,
        "a.txt com.example.note.txt"
    );
    let destination = fixture.directory.join("note.txt");
    workspace.export_apple_double_value(destination.clone(), &context);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !workspace.status.starts_with("Exported") {
        draw(&context, &mut workspace);
        assert!(std::time::Instant::now() < deadline, "{}", workspace.status);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(fs::read(&destination).unwrap(), b"tagged by test");
    assert_eq!(workspace.status, "Exported 14 bytes to “note.txt”.");
}

#[test]
fn a_damaged_file_shows_what_it_holds_and_why_it_is_an_ordinary_file() {
    let context = egui::Context::default();
    let mut member = fork_member(4);
    // The resource fork record becomes a data fork.
    member[26..30].copy_from_slice(&1_u32.to_be_bytes());
    let (_fixture, mut workspace) =
        workspace_for(&[(b"a.txt", b"alpha\n"), (b"._a.txt", &member)], &context);
    reveal(&mut workspace, &context, "._a.txt");
    let id = workspace.selected.unwrap();
    let output = settle(&mut workspace, &context, id);
    assert!(painted(
        &output,
        "Extraction treats this file as an ordinary file: it holds a data fork."
    ));
    assert!(painted(&output, "AppleDouble file"));
    assert!(painted(
        &output,
        &crate::new_archive::platform_case("Other Records")
    ));
    assert!(painted(&output, "data fork"));
}

#[test]
fn a_file_that_is_not_appledouble_keeps_its_kind_and_preview() {
    let context = egui::Context::default();
    let (_fixture, mut workspace) = workspace_for(
        &[(b"a.txt", b"alpha\n"), (b"._a.txt", b"plain text\n")],
        &context,
    );
    reveal(&mut workspace, &context, "._a.txt");
    let id = workspace.selected.unwrap();
    let output = settle(&mut workspace, &context, id);
    assert!(painted(
        &output,
        "Its data is not AppleDouble, so it is an ordinary file."
    ));
    // Once read, its kind comes from its extension, and its File tab
    // previews it again.
    let document = workspace.document.clone().unwrap();
    let entry = document.entry(id).unwrap();
    assert_eq!(crate::apple_double_view::kind(&document, entry), None);
    assert!(!crate::apple_double_view::replaces_preview(
        &document, entry
    ));
}

#[test]
fn an_encrypted_file_reads_its_metadata_once_the_password_is_given() {
    use arcforge_core::archive::rar::RarWriteOptions;
    use arcforge_core::archive::{
        ArchivePassword, CreateFormat, CreateOptions, InputLimits, NewArchiveEncryption,
        create_archive_encrypted, plan_new_archive_inputs,
    };
    let context = egui::Context::default();
    let mut fixture = Fixture::new(b"unused.txt");
    let notes = fixture.directory.join("Notes");
    fs::create_dir(&notes).unwrap();
    fs::write(notes.join("a.txt"), b"alpha\n").unwrap();
    fs::write(notes.join("._a.txt"), finder_member()).unwrap();
    let cancel = CancellationToken::new();
    let inputs = plan_new_archive_inputs(&[notes], &InputLimits::default(), &cancel).unwrap();
    fixture.path = fixture.directory.join("locked.rar");
    create_archive_encrypted(
        &inputs,
        &fixture.path,
        &CreateOptions {
            format: CreateFormat::Rar(RarWriteOptions::default()),
            ..CreateOptions::default()
        },
        Some(&NewArchiveEncryption {
            password: ArchivePassword::new("secret".into()).unwrap(),
            encrypt_names: false,
        }),
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let mut workspace = tabbed(opened_workspace(&fixture, &context));
    let asked = Arc::new(std::sync::Mutex::new(0));
    let counter = asked.clone();
    workspace.set_native_password_prompt(Box::new(move |_, _| {
        *counter.lock().unwrap() += 1;
        Box::pin(std::future::ready(PasswordAnswer::Typed {
            password: Zeroizing::new("secret".into()),
            confirmation: None,
            remember: false,
        }))
    }));
    reveal(&mut workspace, &context, "Notes/a.txt");
    let id = entry_id(workspace.document.as_ref().unwrap(), "Notes/._a.txt");
    // Without the password nothing is read: the section asks for it.
    let output = draw(&context, &mut workspace);
    assert!(matches!(workspace.apple_double.state(id), State::Unread));
    assert!(painted(&output, "Encrypted."));
    let label = crate::new_archive::platform_case("Enter Password…");
    click(&context, &mut workspace, &output, &label);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    // The unlocked document is a new one: the item stays selected and its
    // metadata is read with the password.
    let id = loop {
        workspace.service_native_picker(&NoNativeParent, &context);
        draw(&context, &mut workspace);
        finish_job(&mut workspace);
        let id = entry_id(workspace.document.as_ref().unwrap(), "Notes/._a.txt");
        if matches!(workspace.apple_double.state(id), State::Read(_)) {
            break id;
        }
        assert!(std::time::Instant::now() < deadline, "{}", workspace.status);
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!(*asked.lock().unwrap(), 1);
    let output = draw(&context, &mut workspace);
    assert!(painted(&output, "com.example.note"), "{id}");
}

#[test]
fn several_selected_items_ask_for_one() {
    let context = egui::Context::default();
    let member = finder_member();
    let (_fixture, mut workspace) = workspace_for(
        &[
            (b"a.txt", b"alpha\n"),
            (b"._a.txt", &member),
            (b"b.txt", b"bravo\n"),
        ],
        &context,
    );
    reveal(&mut workspace, &context, "a.txt");
    let b = entry_id(workspace.document.as_ref().unwrap(), "b.txt");
    let a = workspace.selected.unwrap();
    workspace.select_row_key(&RowKey::Entry(b), egui::Modifiers::COMMAND, &context);
    workspace.selected = Some(a);
    assert_eq!(workspace.selection_count(), 2);
    let output = draw(&context, &mut workspace);
    assert!(painted(
        &output,
        "Select one item to see its macOS metadata."
    ));
}

/// Run capture frames at the default window size until `scene` is ready.
#[cfg(feature = "native-capture")]
fn ready_capture_scene(
    workspace: &mut ArchiveWorkspace,
    context: &egui::Context,
    scene: crate::native_capture::Scene,
    saved_copy: &std::path::Path,
) -> crate::native_capture::ReadyScene {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        native_workspace_frame(
            context,
            workspace,
            egui::vec2(1280.0, 800.0),
            next(0),
            vec![],
        );
        finish_job(workspace);
        if let Some(ready) = workspace
            .prepare_native_capture(scene, context, saved_copy)
            .unwrap_or_else(|error| panic!("{scene:?}: {error}"))
        {
            return ready;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{scene:?} did not become ready: {}",
            workspace.status
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[cfg(feature = "native-capture")]
fn capture_scene(
    workspace: &mut ArchiveWorkspace,
    context: &egui::Context,
    scene: crate::native_capture::Scene,
    saved_copy: &std::path::Path,
) -> crate::native_capture::ReadyMetadataView {
    match ready_capture_scene(workspace, context, scene, saved_copy) {
        crate::native_capture::ReadyScene::MetadataView(view) => view,
        other => panic!("{scene:?}: {other:?}"),
    }
}

/// Follow the compact split ZIP capture with scenes 101 to 103: each heading
/// and summary is in view without scrolling, scene 102 is dark at the
/// narrowest width, and scene 103 returns to light and the width before.
#[cfg(feature = "native-capture")]
#[test]
fn the_metadata_capture_scenes_show_their_section_in_view() {
    use crate::native_capture::Scene;
    let context = egui::Context::default();
    let fixture = Fixture::new(b"unused.txt");
    let folder = fixture.directory.join("Storage scene fixtures");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("Notes from Finder.zip"), unhex(SEQUESTERED)).unwrap();
    let saved_copy = fixture.directory.join("saved.zip");
    let mut workspace = tabbed(opened_workspace(&fixture, &context));
    workspace.filesystem = Some(
        crate::filesystem::FilesystemBrowser::without_platform_places(context.clone()).unwrap(),
    );
    workspace.filesystem_initialized = true;
    let split = folder.join("Complete split ZIP");
    fs::create_dir(&split).unwrap();
    super::open_failure::split_zip_sets(&split);

    native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(1280.0, 800.0),
        next(0),
        vec![],
    );
    let normal_width = workspace.capture_pane_widths[2];
    let split_info =
        ready_capture_scene(&mut workspace, &context, Scene::SplitZipInfo, &saved_copy);
    assert!(matches!(
        split_info,
        crate::native_capture::ReadyScene::SplitZip(_)
    ));
    assert_eq!(workspace.capture_pane_widths[2], 300.0);
    assert!(normal_width > 300.0);
    assert!(
        workspace
            .prepare_native_capture(Scene::AppleDoubleReview, &context, &saved_copy)
            .unwrap()
            .is_none()
    );
    native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(1280.0, 800.0),
        next(0),
        vec![],
    );
    assert_eq!(workspace.capture_pane_widths[2], normal_width);
    assert!(workspace.current.is_none());

    let item = capture_scene(&mut workspace, &context, Scene::MetadataItem, &saved_copy);
    assert_eq!(workspace.capture_pane_widths[2], normal_width);
    assert_eq!(item.archive_name, "Notes from Finder.zip");
    assert_eq!(item.selected_entry, "Notes/a.txt");
    assert_eq!(item.kind, "Plain text");
    assert_eq!(item.member, "__MACOSX/Notes/._a.txt");
    assert_eq!(
        item.attributes,
        ["com.apple.provenance", "com.example.note"]
    );
    let heading = crate::new_archive::platform_case("macOS Metadata");
    assert_eq!(item.layout.heading, Some((heading.clone(), true)));
    assert_eq!(
        item.layout.summary,
        Some(("Finder info · 2 attributes".into(), true))
    );
    assert!(!context.global_style().visuals.dark_mode);

    let narrow = capture_scene(
        &mut workspace,
        &context,
        Scene::MetadataNarrowDark,
        &saved_copy,
    );
    assert!(context.global_style().visuals.dark_mode);
    assert_eq!(narrow.selected_entry, "Notes/Sub/d.txt");
    assert_eq!(narrow.layout.heading, Some((heading, true)));
    assert_eq!(narrow.layout.summary, Some(("3 attributes".into(), true)));
    assert_eq!(narrow.inspector_width, 280);
    assert!(item.inspector_width > narrow.inspector_width);

    let file = capture_scene(
        &mut workspace,
        &context,
        Scene::AppleDoubleFile,
        &saved_copy,
    );
    assert!(!context.global_style().visuals.dark_mode);
    assert_eq!(file.kind, "AppleDouble file");
    assert_eq!(file.target, "entry");
    assert_eq!(
        file.layout.heading,
        Some(("Metadata for “a.txt”".into(), true))
    );
    assert_eq!(file.layout.no_matching_item, None);
    assert_eq!(file.inspector_width, item.inspector_width);
}

/// A ZIP that Finder or `ditto --sequesterRsrc` made of one folder holds
/// its metadata in `__MACOSX`. Once the members are read, that tree writes
/// nothing unless they are kept as files, so Automatic placement puts the
/// one folder directly in the chosen folder, as the core's plan does.
#[test]
fn a_sequestered_metadata_tree_is_not_an_item_for_placement() {
    use crate::ExtractionScope;
    use crate::extract_into::TopLevel;
    let fixture = Fixture::new(b"unused.txt");
    fs::write(&fixture.path, unhex(SEQUESTERED)).unwrap();
    let mut workspace = ArchiveWorkspace {
        document: Some(fixture.document()),
        ..Default::default()
    };
    let document = workspace.document.clone().unwrap();
    let names: Vec<&str> = document
        .snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect();
    assert!(names.contains(&"__MACOSX/"), "{names:?}");
    let members: Vec<EntryId> = document
        .snapshot
        .entries
        .iter()
        .filter(|entry| document.snapshot.apple_double_member(entry.id).is_some())
        .map(|entry| entry.id)
        .collect();
    arcforge_core::archive::check_apple_double(
        &document.snapshot,
        members,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &Default::default(),
    )
    .unwrap();
    // The core's plan with the system's choice agrees.
    let plan = arcforge_core::archive::plan_extraction(
        &document.snapshot,
        &arcforge_core::archive::ExtractionSelection::All,
        &Default::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(plan.single_top_level.as_deref(), Some("Notes"));
    for choice in [AppleDoubleChoice::Apply, AppleDoubleChoice::Skip] {
        workspace.apple_double_choice = choice;
        assert_eq!(
            workspace.extraction_top_level(ExtractionScope::All),
            TopLevel::One {
                name: "Notes".into(),
                folder: true
            },
            "{choice:?}"
        );
    }
    workspace.apple_double_choice = AppleDoubleChoice::Keep;
    assert_eq!(
        workspace.extraction_top_level(ExtractionScope::All),
        TopLevel::Several
    );
}

/// The review reads the `._` files it involves as a named phase with the
/// bytes it has decoded, and the sheet's status says so.
#[test]
fn the_review_reports_reading_macos_metadata() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(&fixture.path, unhex(SEQUESTERED)).unwrap();
    let ticket = jobs::Ticket {
        generation: 1,
        request: 1,
    };
    let request = jobs::Request {
        ticket,
        order: Default::default(),
        cancel: CancellationToken::new(),
        zip_write_profile: Default::default(),
        task: jobs::Task::PreviewExtraction {
            document: fixture.document(),
            selection: ExtractionSelection::All,
            folders: BTreeSet::new(),
            destination: fixture.directory.join("review"),
            options: ExtractionOptions {
                apple_double: AppleDoubleChoice::Skip,
                ..ExtractionOptions::default()
            },
            #[cfg(feature = "native-capture")]
            capture_checkpoint: None,
        },
    };
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let report: jobs::ReportProgress = {
        let seen = Arc::clone(&seen);
        Arc::new(move |progress| {
            if let jobs::JobProgress::Extraction(sample) = progress {
                seen.lock().unwrap().push(sample);
            }
        })
    };
    assert!(jobs::execute(&request, &report).is_ok());
    let reading: Vec<ExtractionProgress> = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|sample| sample.phase == ExtractionPhase::ReadingMetadata)
        .cloned()
        .collect();
    let last = reading.last().expect("the review reports reading metadata");
    assert!(last.total_entries > 0 && last.completed_entries == last.total_entries);
    assert!(last.bytes_written > 0);

    let mut workspace = ArchiveWorkspace {
        document: Some(fixture.document()),
        current: Some(ticket),
        extraction: ExtractionDialog {
            open: true,
            state: ExtractionState::Running {
                progress: None,
                cancel_requested: false,
            },
            ..Default::default()
        },
        ..Default::default()
    };
    workspace.apply_progress(ProgressReply {
        ticket,
        progress: jobs::JobProgress::Extraction(ExtractionProgress {
            bytes_written: 2048,
            ..reading[0].clone()
        }),
    });
    assert!(
        workspace.status.starts_with(&format!(
            "Reading macOS metadata… 0 of {} ._ files",
            last.total_entries
        )),
        "{}",
        workspace.status
    );
}

/// The worker indexes the AppleDouble names of a document it prepares,
/// with staged renames too, so the first row drawn does not.
#[test]
fn the_worker_indexes_apple_double_names() {
    let context = egui::Context::default();
    let (_fixture, mut workspace) = workspace_for(
        &[(b"a.txt", b"alpha"), (b"._a.txt", &finder_member())],
        &context,
    );
    let document = workspace.document.clone().unwrap();
    assert!(document.snapshot.apple_double_indexed());
    let id = entry_id(&document, "._a.txt");
    reveal(&mut workspace, &context, "._a.txt");
    workspace.begin_inline_rename(&context);
    workspace.inline_rename.as_mut().expect("the editor").text = "keep-me.bin".into();
    workspace.finish_inline_rename(&context, true);
    finish_job(&mut workspace);
    let renamed = workspace.document.clone().unwrap();
    assert!(!Arc::ptr_eq(&renamed, &document), "{:?}", workspace.error);
    assert!(renamed.snapshot.apple_double_indexed());
    assert_eq!(renamed.snapshot.apple_double_member(id), None);
}
