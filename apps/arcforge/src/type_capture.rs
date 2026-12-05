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
const LABEL_ROW: &str = "Guide 02 日本語.txt";
const LABEL: &str = LABEL_ROW;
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
    let mut native = super::platform::native_options(None);
    let width = if std::env::var_os("ARCFORGE_CJK_COMPACT").is_some() {
        900.0
    } else {
        1280.0
    };
    native.viewport = native.viewport.with_inner_size([width, 660.0]);
    let result = eframe::run_native(
        "ArcForge",
        native,
        Box::new(move |context| {
            let mut workspace = super::desktop_workspace(Some(options.archive));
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
    selected: bool,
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
            selected: false,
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
        layer: egui::LayerId,
        _shell: &super::platform::NativeShell,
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
                if label.is_some() && !self.selected {
                    self.selected = workspace.capture_select_row_path(LABEL_ROW);
                    if self.selected {
                        workspace.dispatch_command(WorkspaceCommand::PreviewSelected, context);
                    }
                }
                let waiting = [
                    (!workspace.capture_idle(), "the workspace to be idle"),
                    (
                        workspace.appearance() != appearance
                            || context.global_style().visuals.dark_mode != dark,
                        "the appearance",
                    ),
                    (label.is_none(), "the CJK filename row"),
                    (
                        workspace.capture_verified_text_selection().is_none(),
                        "the selected text preview",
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
                let mut metadata = metadata(appearance, label.expect("checked above"), context);
                metadata["requested_width_points"] =
                    json!(if std::env::var_os("ARCFORGE_CJK_COMPACT").is_some() {
                        900
                    } else {
                        1280
                    });
                metadata["pane_widths_points"] = json!(workspace.capture_pane_widths());
                metadata["painted_names"] = painted_names(context, layer);
                metadata["glyph_coverage"] = context.fonts_mut(|fonts| {
                    let ascii_width = fonts
                        .layout_no_wrap(
                            "Archive 123".into(),
                            arcforge_ui_egui::typography::regular(
                                arcforge_ui_egui::typography::METRICS.body,
                            ),
                            egui::Color32::WHITE,
                        )
                        .size()
                        .x;
                    let regular =
                        fonts.has_glyphs(&arcforge_ui_egui::typography::regular(13.0), "日本語");
                    let semibold =
                        fonts.has_glyphs(&arcforge_ui_egui::typography::semibold(15.0), "日本語");
                    let faces = fonts
                        .discovered_fonts()
                        .iter()
                        .map(|font| &font.name)
                        .collect::<Vec<_>>();
                    json!({
                        "regular": regular, "semibold": semibold,
                        "discovered_faces": faces, "ascii_width_points": ascii_width,
                    })
                });
                #[cfg(target_os = "macos")]
                {
                    let Some((titles, image)) = _shell.capture_archive_path_view() else {
                        self.waiting = "the AppKit path control".into();
                        return;
                    };
                    if titles.last().is_none_or(|title| title != LABEL) {
                        self.waiting = "the selected title in the AppKit path control".into();
                        return;
                    }
                    let name = format!("arcforge-{}-path.png", key(appearance));
                    if let Err(error) = fs::write(self.directory.join(&name), image) {
                        self.finish(
                            Err(format!("write the AppKit path image: {error}")),
                            context,
                        );
                        return;
                    }
                    metadata["appkit_path"] = json!({"titles": titles, "png": name});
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

fn painted_names(context: &egui::Context, layer: egui::LayerId) -> Value {
    fn collect(shape: &egui::Shape, clip: egui::Rect, names: &mut Vec<Value>) {
        match shape {
            egui::Shape::Text(text) if text.galley.job.text == LABEL => {
                let rect = text.galley.rect.translate(text.pos.to_vec2());
                names.push(json!({
                    "bounds_points": [rect.left(), rect.top(), rect.right(), rect.bottom()],
                    "fully_visible": !text.galley.elided && clip.expand(0.5).contains_rect(rect),
                }));
            }
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect(shape, clip, names);
                }
            }
            _ => {}
        }
    }

    let mut names = Vec::new();
    context.graphics(|graphics| {
        if let Some(paint) = graphics.get(layer) {
            for item in paint.all_entries() {
                collect(&item.shape, item.clip_rect, &mut names);
            }
        }
    });
    json!(names)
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
fn metadata(appearance: Appearance, label: egui::Rect, context: &egui::Context) -> Value {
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
        "row_points": metrics.list_row,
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
    let [width, height] = image.size;
    if width < 320 || height < 240 || image.pixels.len() != width * height {
        return Err("the screenshot has invalid pixel dimensions".into());
    }
    let bytes: Vec<u8> = image
        .pixels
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
