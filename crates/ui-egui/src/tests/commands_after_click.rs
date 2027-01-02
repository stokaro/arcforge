//! On a Mac the commands of the Edit menu do not come as keys. One that comes
//! in a frame with a click acts on what the click selected (#1215).

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1300.0, 780.0);

fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

/// A window whose menu bar sends its commands as the desktop shell does:
/// before the workspace is drawn.
struct Window {
    context: egui::Context,
    workspace: ArchiveWorkspace,
    after_click: CommandsAfterClick<WorkspaceCommand>,
    frame: u32,
    _fixture: Fixture,
}

impl Window {
    /// notes.txt and three folders, of which Docs is selected.
    fn new() -> Self {
        let fixture = Fixture::new(b"unused.txt");
        let context = egui::Context::default();
        let mut workspace = moving_workspace(&fixture, &context);
        let docs = RowKey::Folder("Docs/".into());
        workspace.select_row_key(&docs, egui::Modifiers::NONE, &context);
        Self {
            context,
            workspace,
            after_click: CommandsAfterClick::default(),
            frame: 0,
            _fixture: fixture,
        }
    }

    fn frame(
        &mut self,
        events: Vec<egui::Event>,
        commands: Vec<WorkspaceCommand>,
    ) -> egui::FullOutput {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)),
            time: Some(f64::from(self.frame) * 0.1),
            events,
            ..Default::default()
        };
        self.frame += 1;
        let mut commands = Some(commands);
        let mut output = self.context.run_ui(input, |ui| {
            let new = commands.take().unwrap_or_default();
            for command in self.after_click.take(new, |_| true, ui.ctx()) {
                self.workspace.dispatch_command(command, ui.ctx());
            }
            self.workspace.show(ui);
        });
        output.textures_delta.clear();
        output
    }

    /// Press the button on notes.txt, and release it in one frame with
    /// `commands`.
    fn click_notes_with(&mut self, commands: Vec<WorkspaceCommand>) {
        let output = self.frame(vec![], vec![]);
        let (notes, _) = painted_text_rect(&output, "notes.txt").expect("the notes.txt row");
        let at = notes.center();
        self.frame(
            vec![egui::Event::PointerMoved(at), button(at, true)],
            vec![],
        );
        self.frame(vec![button(at, false)], commands);
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.frame(vec![], vec![]);
        }
        finish_job(&mut self.workspace);
    }

    /// What Paste would take, as the workspace keeps it.
    fn clipboard(&self) -> String {
        let (copy, text) = self
            .workspace
            .clipboard_for_tests()
            .expect("rows on the clipboard");
        format!(
            "{} {}",
            if copy { "copied" } else { "cut" },
            text.trim_end_matches('/')
        )
    }

    fn left(&self) -> Vec<EntryId> {
        let document = self.workspace.document.as_ref().unwrap();
        (0..4).filter(|id| document.entry(*id).is_some()).collect()
    }
}

#[test]
fn cut_and_copy_with_a_click_take_the_clicked_row() {
    for (command, cut) in [
        (WorkspaceCommand::Cut, true),
        (WorkspaceCommand::Copy, false),
    ] {
        let mut window = Window::new();
        window.click_notes_with(vec![command]);
        window.settle();
        assert_eq!(
            window.clipboard(),
            format!("{} notes.txt", if cut { "cut" } else { "copied" })
        );
    }
}

#[test]
fn the_other_menu_commands_with_a_click_take_the_clicked_row() {
    let mut window = Window::new();
    window.click_notes_with(vec![WorkspaceCommand::DeleteSelected]);
    window.settle();
    assert_eq!(window.left(), [1, 2, 3], "only notes.txt is removed");

    let mut window = Window::new();
    window.click_notes_with(vec![WorkspaceCommand::RenameSelected]);
    window.settle();
    let text = window
        .workspace
        .inline_rename
        .as_ref()
        .map(|edit| &*edit.text);
    assert_eq!(text, Some("notes.txt"));
}

#[test]
fn a_menu_command_and_a_key_with_a_click_both_take_the_clicked_row() {
    let mut window = Window::new();
    let output = window.frame(vec![], vec![]);
    let (notes, _) = painted_text_rect(&output, "notes.txt").expect("the notes.txt row");
    let at = notes.center();
    window.frame(
        vec![egui::Event::PointerMoved(at), button(at, true)],
        vec![],
    );
    let delete = egui::Event::Key {
        key: egui::Key::Delete,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    window.frame(
        vec![button(at, false), delete],
        vec![WorkspaceCommand::Copy],
    );
    assert_eq!(window.left(), [0, 1, 2, 3], "the key waits too");
    window.frame(vec![], vec![]);
    assert_eq!(window.clipboard(), "copied notes.txt");
    window.settle();
    assert_eq!(window.left(), [1, 2, 3]);
}

#[test]
fn a_menu_command_without_a_click_runs_in_its_own_frame() {
    let mut window = Window::new();
    window.frame(vec![], vec![]);
    window.frame(vec![], vec![WorkspaceCommand::Copy]);
    assert_eq!(window.clipboard(), "copied Docs");
}

#[test]
fn commands_after_a_click_keep_their_order() {
    let context = egui::Context::default();
    let mut waiting = CommandsAfterClick::default();
    let mut frame = |events: Vec<egui::Event>, new: Vec<&'static str>| {
        let mut ran = Vec::new();
        let mut new = Some(new);
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut output = context.run_ui(input, |ui| {
            let new = new.take().unwrap_or_default();
            ran.append(&mut waiting.take(new, |command| *command != "answer", ui.ctx()));
        });
        output.textures_delta.clear();
        ran
    };
    let release = || vec![button(egui::Pos2::ZERO, false)];
    // An answer to an open menu or a sheet is not for the rows.
    assert_eq!(frame(release(), vec!["answer"]), ["answer"]);
    // All that follows a waiting command stays behind it.
    assert_eq!(
        frame(release(), vec!["answer", "copy", "answer"]),
        ["answer"]
    );
    // The next click is for the commands that come with it.
    assert_eq!(frame(release(), vec!["cut"]), ["copy", "answer"]);
    assert_eq!(frame(vec![], vec!["paste"]), ["cut", "paste"]);
    assert!(frame(vec![], vec![]).is_empty());
}
