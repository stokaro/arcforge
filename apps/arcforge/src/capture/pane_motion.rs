use arcforge_platform_macos::PaneCaptureInput;
use arcforge_ui_egui::ArchiveWorkspace;
use eframe::egui;
use serde_json::{Value, json};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Open,
    FavoritesClosing,
    FavoritesOpening,
    FavoritesClosingAgain,
    FavoritesOpeningAgain,
    FavoritesReversingClose,
    FavoritesReversingOpen,
    InspectorClosing,
    InspectorOpening,
    Restored,
}

impl Stage {
    fn label(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::FavoritesClosing => "favorites-closing",
            Self::FavoritesOpening => "favorites-opening",
            Self::FavoritesClosingAgain => "favorites-closing-again",
            Self::FavoritesOpeningAgain => "favorites-opening-again",
            Self::FavoritesReversingClose => "favorites-reversing-close",
            Self::FavoritesReversingOpen => "favorites-reversing-open",
            Self::InspectorClosing => "inspector-closing",
            Self::InspectorOpening => "inspector-opening",
            Self::Restored => "restored",
        }
    }
}

#[derive(Default)]
pub(super) struct Probe {
    stage: Stage,
    initial_widths: [f32; 3],
    initial_selection: Option<(String, u64)>,
    reverse_from: f32,
    saw_intermediate: bool,
    reduced_motion: bool,
    input: Option<PaneCaptureInput>,
    frames: Vec<Value>,
    actions: Vec<&'static str>,
    last_frame: Option<(Stage, [f32; 2])>,
}

impl Probe {
    pub(super) fn observe(
        &mut self,
        workspace: &ArchiveWorkspace,
        fractions: [f32; 2],
        widths: [f32; 3],
        context: &eframe::egui::Context,
    ) -> Result<bool, String> {
        if self.stage == Stage::Restored {
            return Ok(true);
        }
        if self.stage == Stage::Open {
            if fractions != [1.0, 1.0] {
                return Err("pane motion requires two open side panes".into());
            }
            self.initial_widths = widths;
            let (snapshot, entry) = workspace
                .capture_verified_text_selection()
                .ok_or("pane motion requires the original verified text selection")?;
            self.initial_selection = Some((snapshot.to_owned(), entry));
            self.reduced_motion = arcforge_platform_macos::reduce_motion();
            let animation_disabled = context.global_style().animation_time == 0.0;
            if animation_disabled != self.reduced_motion {
                return Err(
                    "the workspace animation setting does not match AppKit Reduce Motion".into(),
                );
            }
        }
        let [favorites, inspector] = fractions;
        let fixed_pane = match self.stage {
            Stage::FavoritesClosing
            | Stage::FavoritesOpening
            | Stage::FavoritesClosingAgain
            | Stage::FavoritesOpeningAgain
            | Stage::FavoritesReversingClose
            | Stage::FavoritesReversingOpen => Some(("Inspector", inspector)),
            Stage::InspectorClosing | Stage::InspectorOpening => Some(("Files", favorites)),
            Stage::Open | Stage::Restored => None,
        };
        if let Some((pane, fraction)) = fixed_pane
            && fraction != 1.0
        {
            return Err(format!("{pane} moved during {}", self.stage.label()));
        }
        let expected_favorites = self.initial_widths[0] * favorites;
        let expected_inspector = self.initial_widths[2] * inspector;
        let expected_archive =
            self.initial_widths.iter().sum::<f32>() - expected_favorites - expected_inspector;
        let expected = [expected_favorites, expected_archive, expected_inspector];
        if widths
            .into_iter()
            .zip(expected)
            .any(|(actual, expected)| (actual - expected).abs() > 1.0)
        {
            return Err(format!(
                "the rendered archive did not follow its moving panes: {widths:?}, expected {expected:?}"
            ));
        }
        self.record(fractions, widths, context);
        let intermediate = |value| value > 0.0 && value < 1.0;
        if self.reduced_motion && fractions.into_iter().any(intermediate) {
            return Err("a side pane animated while Reduce Motion was enabled".into());
        }
        match self.stage {
            Stage::Open => {
                self.go_to(Stage::FavoritesClosing, PaneCaptureInput::FavoritesToolbar);
            }
            Stage::FavoritesClosing => {
                self.saw_intermediate |= intermediate(favorites);
                if favorites == 0.0 {
                    self.require_intermediate("Sidebar closing")?;
                    self.go_to(Stage::FavoritesOpening, PaneCaptureInput::FavoritesToolbar);
                }
            }
            Stage::FavoritesOpening => {
                self.saw_intermediate |= intermediate(favorites);
                if favorites == 1.0 {
                    self.require_intermediate("Sidebar opening")?;
                    self.go_to(
                        Stage::FavoritesClosingAgain,
                        PaneCaptureInput::FavoritesToolbar,
                    );
                }
            }
            Stage::FavoritesClosingAgain => {
                self.saw_intermediate |= intermediate(favorites);
                if favorites == 0.0 {
                    self.require_intermediate("Sidebar closing again")?;
                    self.go_to(
                        Stage::FavoritesOpeningAgain,
                        PaneCaptureInput::FavoritesToolbar,
                    );
                }
            }
            Stage::FavoritesOpeningAgain => {
                self.saw_intermediate |= intermediate(favorites);
                if favorites == 1.0 {
                    self.require_intermediate("Sidebar opening again")?;
                    self.go_to(
                        Stage::FavoritesReversingClose,
                        PaneCaptureInput::FavoritesMenu,
                    );
                }
            }
            Stage::FavoritesReversingClose if favorites <= 0.65 => {
                if favorites == 0.0 && !self.reduced_motion {
                    return Err("Sidebar closed before Command-B could reverse its motion".into());
                }
                self.reverse_from = favorites;
                self.go_to(
                    Stage::FavoritesReversingOpen,
                    PaneCaptureInput::FavoritesShortcut,
                );
            }
            Stage::FavoritesReversingOpen => {
                if favorites < self.reverse_from {
                    return Err("Sidebar moved farther closed after Command-B".into());
                }
                self.saw_intermediate |= favorites > self.reverse_from && intermediate(favorites);
                self.reverse_from = favorites;
                if favorites == 1.0 {
                    self.require_intermediate("Sidebar reversal")?;
                    self.go_to(Stage::InspectorClosing, PaneCaptureInput::InspectorToolbar);
                }
            }
            Stage::InspectorClosing => {
                self.saw_intermediate |= intermediate(inspector);
                if inspector == 0.0 {
                    self.require_intermediate("Inspector closing")?;
                    self.go_to(Stage::InspectorOpening, PaneCaptureInput::InspectorToolbar);
                }
            }
            Stage::InspectorOpening => {
                self.saw_intermediate |= intermediate(inspector);
                if inspector == 1.0 {
                    self.require_intermediate("Inspector opening")?;
                    if widths != self.initial_widths {
                        return Err(
                            "the reopened panes did not restore their initial widths".into()
                        );
                    }
                    self.stage = Stage::Restored;
                    self.record(fractions, widths, context);
                    return Ok(true);
                }
            }
            Stage::FavoritesReversingClose | Stage::Restored => {}
        }
        context.request_repaint();
        Ok(false)
    }

    pub(super) fn verify_state(
        &self,
        workspace: &ArchiveWorkspace,
        context: &egui::Context,
    ) -> Result<(), String> {
        if let Some((snapshot, entry)) = &self.initial_selection {
            if !context.input(|input| input.viewport().focused == Some(true)) {
                return Err("a pane action took focus from the archive window".into());
            }
            if workspace.capture_verified_text_selection() != Some((snapshot.as_str(), *entry)) {
                return Err(
                    "a pane action changed the selected entry or its verified preview".into(),
                );
            }
        }
        Ok(())
    }

    fn record(&mut self, fractions: [f32; 2], widths: [f32; 3], context: &eframe::egui::Context) {
        if self.last_frame != Some((self.stage, fractions)) {
            self.frames.push(json!({
                "stage": self.stage.label(),
                "time_seconds": context.input(|input| input.time),
                "fractions": fractions,
                "widths_points": widths,
            }));
            self.last_frame = Some((self.stage, fractions));
        }
    }

    fn go_to(&mut self, stage: Stage, input: PaneCaptureInput) {
        self.stage = stage;
        self.saw_intermediate = false;
        self.input = Some(input);
    }

    fn require_intermediate(&self, action: &str) -> Result<(), String> {
        if self.saw_intermediate || self.reduced_motion {
            Ok(())
        } else {
            Err(format!("no intermediate frame rendered during {action}"))
        }
    }

    pub(super) fn dispatch(&mut self, shell: &crate::platform::NativeShell) -> Result<(), String> {
        if let Some(input) = self.input.take() {
            shell
                .capture_pane_input(input)
                .map_err(|error| format!("{}: {error}", self.stage.label()))?;
            self.actions.push(match input {
                PaneCaptureInput::FavoritesMenu => "appkit-view-menu-favorites",
                PaneCaptureInput::FavoritesShortcut => "appkit-command-b",
                PaneCaptureInput::FavoritesToolbar => "appkit-toolbar-sidebar",
                PaneCaptureInput::InspectorToolbar => "appkit-toolbar-inspector",
            });
        }
        Ok(())
    }

    pub(super) fn report(&self) -> Value {
        json!({
            "reduce_motion": self.reduced_motion,
            "initial_selection": self.initial_selection,
            "inputs": self.actions,
            "frames": self.frames,
        })
    }
}
