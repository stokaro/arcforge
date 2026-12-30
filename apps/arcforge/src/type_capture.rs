//! Developer-only type specimen for #167: the contents list of a real native
//! window in the light and the dark appearance, at the display's own scale,
//! with where the first folder name is drawn. `xtask type-capture` measures
//! it against the platform's own list.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arcforge_ui_egui::{Appearance, ArchiveWorkspace, WorkspaceCommand};
use eframe::egui;
use serde_json::{Value, json};

const DEADLINE: Duration = Duration::from_secs(60);
/// The folder row whose name is measured.
/// Folder rows end in a slash.
const LABEL_ROW: &str = "Documents/";
const LABEL: &str = "Documents";
/// Frames drawn in the final state before the screenshot, so fonts and the
/// window's appearance have settled.
const SETTLE_FRAMES: u32 = 3;

type Outcome = Arc<Mutex<Option<Result<(), String>>>>;

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Options {
    pub directory: PathBuf,
    pub archive: PathBuf,
}

pub(crate) fn run(options: Options) -> ExitCode {
    let outcome = Outcome::default();
    let app_outcome = outcome.clone();
    if let Err(error) = fs::create_dir(&options.directory) {
        eprintln!("arcforge type capture: create a new output directory: {error}");
        return ExitCode::FAILURE;
    }
    arcforge_ui_egui::typography::prepare();
    let result = eframe::run_native(
        "ArcForge",
        super::platform::native_options(None),
        Box::new(move |context| {
            let mut workspace = super::desktop_workspace(Some(options.archive));
            super::platform::install_clipboard(&context.egui_ctx, false);
            super::platform::install_file_icons(&mut workspace, &context.egui_ctx);
            // The archive specimen must only show files from its fixture.
            workspace.dispatch_command(WorkspaceCommand::ToggleFavorites, &context.egui_ctx);
            workspace.show_appearance(Appearance::Light, &context.egui_ctx);
            Ok(Box::new(super::DesktopApp {
                workspace,
                type_capture: Some(Session::new(options.directory, app_outcome)),
                ..Default::default()
            }))
        }),
    );
    if let Err(error) = result {
        eprintln!("arcforge type capture: could not run the native window: {error}");
        return ExitCode::FAILURE;
    }
    match outcome.lock().ok().and_then(|mut result| result.take()) {
        Some(Ok(())) => ExitCode::SUCCESS,
        Some(Err(error)) => {
            eprintln!("arcforge type capture: {error}");
            ExitCode::FAILURE
        }
        None => {
            eprintln!("arcforge type capture: window closed before both appearances were captured");
            ExitCode::FAILURE
        }
    }
}

enum Phase {
    /// Waiting for the list to show the measured row in `appearance`.
    Preparing {
        appearance: Appearance,
        settled: u32,
    },
    /// The screenshot is requested; its callback fills `shot`.
    Shooting {
        appearance: Appearance,
        metadata: Value,
    },
    Finished,
}

pub(crate) struct Session {
    directory: PathBuf,
    outcome: Outcome,
    phase: Phase,
    shot: Arc<Mutex<Option<Arc<egui::ColorImage>>>>,
    started: Instant,
    /// What the last frame still waited for, reported on a timeout.
    waiting: String,
}

impl Session {
    fn new(directory: PathBuf, outcome: Outcome) -> Self {
        Self {
            directory,
            outcome,
            phase: Phase::Preparing {
                appearance: Appearance::Light,
                settled: 0,
            },
            shot: Arc::default(),
            started: Instant::now(),
            waiting: "the first frame".into(),
        }
    }

    pub(crate) fn finished(&self) -> bool {
        matches!(self.phase, Phase::Finished)
    }

    pub(crate) fn after_frame(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &egui::Context,
    ) {
        if self.finished() {
            return;
        }
        if self.started.elapsed() > DEADLINE {
            let error = format!(
                "the list did not reach a measurable state in time; it waited for {}",
                self.waiting
            );
            self.finish(Err(error), context);
            return;
        }
        if let Some(error) = workspace.capture_error() {
            self.finish(
                Err(format!("the workspace reported an error: {error}")),
                context,
            );
            return;
        }
        context.request_repaint_after(Duration::from_millis(25));
        match &mut self.phase {
            Phase::Preparing {
                appearance,
                settled,
            } => {
                let appearance = *appearance;
                let dark = appearance == Appearance::Dark;
                let label = workspace.capture_name_rect(LABEL_ROW);
                let row = workspace.capture_row_rect(LABEL_ROW);
                let scale = context.pixels_per_point();
                let file_icons = [
                    ("text", "README.txt"),
                    ("image", "Image.png"),
                    ("folder", LABEL_ROW),
                    ("empty_folder", "Empty/"),
                    ("files_only_folder", "Data/"),
                    ("unknown", "Unknown.arcforge-unknown-type-test"),
                ]
                .map(|(kind, name)| (kind, workspace.capture_file_type_icon(name)));
                let waiting = [
                    (!workspace.capture_idle(), "the workspace to be idle"),
                    (
                        workspace.appearance() != appearance
                            || context.global_style().visuals.dark_mode != dark,
                        "the appearance",
                    ),
                    (label.is_none() || row.is_none(), "the Documents row"),
                    (
                        file_icons.iter().any(|(_, icon)| icon.is_none()),
                        "the file-type icons",
                    ),
                ]
                .into_iter()
                .filter_map(|(missing, what)| missing.then_some(what))
                .collect::<Vec<_>>();
                if !waiting.is_empty() {
                    self.waiting = waiting.join(", ");
                    *settled = 0;
                    return;
                }
                *settled += 1;
                if *settled < SETTLE_FRAMES {
                    return;
                }
                let mut metadata = metadata(
                    appearance,
                    label.expect("checked above"),
                    row.expect("checked above").height(),
                    context,
                );
                let pixel_rect = |rect: egui::Rect| {
                    [rect.left(), rect.top(), rect.right(), rect.bottom()].map(|v| v * scale)
                };
                metadata["file_type_icons"] = Value::Object(
                    file_icons
                        .into_iter()
                        .map(|(kind, icon)| {
                            let (rect, native) = icon.expect("checked above");
                            (
                                kind.into(),
                                json!({"native": native, "bounds_px": pixel_rect(rect)}),
                            )
                        })
                        .collect(),
                );
                if let Some((value, text, clip)) = workspace.capture_readme_modified() {
                    metadata["readme_modified"] = json!({
                        "text": value,
                        "text_bounds_px": pixel_rect(text),
                        "clip_bounds_px": pixel_rect(clip),
                    });
                }
                let shot = self.shot.clone();
                let repaint = context.clone();
                context.request_screenshot(move |image| {
                    if let Ok(mut slot) = shot.lock() {
                        *slot = Some(image);
                    }
                    repaint.request_repaint();
                });
                self.phase = Phase::Shooting {
                    appearance,
                    metadata,
                };
            }
            Phase::Shooting {
                appearance,
                metadata,
            } => {
                let Some(image) = self.shot.lock().ok().and_then(|mut slot| slot.take()) else {
                    return;
                };
                let appearance = *appearance;
                let mut metadata = metadata.take();
                if let Err(error) = save(&self.directory, appearance, &image, &mut metadata) {
                    self.finish(Err(error), context);
                    return;
                }
                if appearance == Appearance::Light {
                    workspace.show_appearance(Appearance::Dark, context);
                    self.phase = Phase::Preparing {
                        appearance: Appearance::Dark,
                        settled: 0,
                    };
                } else {
                    self.finish(Ok(()), context);
                }
            }
            Phase::Finished => {}
        }
    }

    fn finish(&mut self, result: Result<(), String>, context: &egui::Context) {
        if let Ok(mut outcome) = self.outcome.lock() {
            *outcome = Some(result);
        }
        self.phase = Phase::Finished;
        context.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

fn key(appearance: Appearance) -> &'static str {
    if appearance == Appearance::Dark {
        "dark"
    } else {
        "light"
    }
}

/// What the screenshot shows: the label's rectangle in its pixels, the scale
/// and the fonts and sizes in use.
fn metadata(
    appearance: Appearance,
    label: egui::Rect,
    row_height: f32,
    context: &egui::Context,
) -> Value {
    let scale = context.pixels_per_point();
    let metrics = arcforge_ui_egui::typography::METRICS;
    let fonts = arcforge_ui_egui::typography::selection();
    json!({
        "schema_version": 1,
        "toolkit": "ArcForge (egui)",
        "appearance": key(appearance),
        "label": LABEL,
        "label_rect": [
            label.min.x * scale,
            label.min.y * scale,
            label.width() * scale,
            label.height() * scale,
        ],
        "scale": scale,
        "native_pixels_per_point": context.native_pixels_per_point(),
        "font": {
            "name": fonts.regular.font_name,
            "source_path": fonts.regular.source_path.to_string_lossy(),
            "embedded": fonts.regular.embedded,
            "weight": fonts.regular.weight,
            "points": metrics.body,
        },
        "row_points": row_height,
        "icon_points": metrics.list_icon,
        "os": std::env::consts::OS,
        "architecture": std::env::consts::ARCH,
        "capture_api": "egui::Context::request_screenshot",
    })
}

fn save(
    directory: &Path,
    appearance: Appearance,
    image: &egui::ColorImage,
    metadata: &mut Value,
) -> Result<(), String> {
    let [width, height] = image.resolution();
    if width < 320 || height < 240 || image.pixels().len() != width * height {
        return Err("the screenshot has invalid pixel dimensions".into());
    }
    let bytes: Vec<u8> = image
        .pixels()
        .iter()
        .flat_map(egui::Color32::to_srgba_unmultiplied)
        .collect();
    let name = format!("arcforge-{}", key(appearance));
    super::capture::write_png(
        &directory.join(format!("{name}.png")),
        width as u32,
        height as u32,
        &bytes,
    )?;
    metadata["png"] = json!(format!("{name}.png"));
    metadata["pixel_dimensions"] = json!([width, height]);
    let text = serde_json::to_vec_pretty(metadata).map_err(|error| error.to_string())?;
    fs::write(directory.join(format!("{name}.json")), text)
        .map_err(|error| format!("write the type metadata: {error}"))
}
