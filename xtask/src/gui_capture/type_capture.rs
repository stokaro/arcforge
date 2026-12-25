//! `cargo xtask type-capture`: ArcForge's list text next to the platform's
//! own list at the same scale, in the light and the dark appearance (#167).
//!
//! The desktop app draws its list and reports where the name "Documents" is
//! drawn. A helper draws the same name in the platform's list: an AppKit
//! NSTableView, a Win32 ListView or a GTK 4 ColumnView. Both images are
//! measured the same way: the first glyph's cap height, edge width and stem
//! strength, plus the complete word's ink width. A difference beyond the
//! tolerances below fails the run, so the evidence cannot claim a match it
//! does not show.

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::{Value, json};

use super::{
    MAX_PROGRAM_BYTES, Output, Raster, bounded_sha256, build_capture_binary, decode_png,
    file_sha256, logged_command, prepare_mac_helper, read_json, runtime_provenance, write_json,
};
use crate::{Options, Result};

const APPEARANCES: [&str; 2] = ["light", "dark"];
const APP_DEADLINE: Duration = Duration::from_secs(120);
const HELPER_DEADLINE: Duration = Duration::from_secs(45);
/// Cap heights may differ by a pixel, or by this fraction of the native one
/// when that is larger: each rasterizer rounds a size to pixels its own way.
const CAP_TOLERANCE_RATIO: f64 = 0.08;
/// ArcForge's stem edge may take at most one more transitional pixel than
/// the native one. Fractional glyph placement can move one partially covered
/// pixel across the binary edge threshold at 2x, so word extent independently
/// guards against a visibly wider raster below.
const EDGE_TOLERANCE_PX: f64 = 1.0;
/// The whole rendered word may differ by one pixel after the two rasterizers
/// choose their fractional origin. A larger difference catches tracking or
/// coverage curves that expand every glyph while a single stem still passes.
/// A list that rounds each letter's advance is compared without that rounding
/// (`advance_rounding`).
const WORD_WIDTH_TOLERANCE_PX: f64 = 1.0;
/// ArcForge's stems may be at most this much weaker or heavier than the
/// native ones, as a fraction of full ink. Heavier counts too: egui's dark
/// text curve once drew Linux stems 0.2 heavier than GTK's.
const STEM_TOLERANCE: f64 = 0.15;
/// Coverage, as a fraction of the glyph's strongest pixel, from which a
/// pixel counts as ink.
const INK: f64 = 0.5;
/// A pixel between these fractions of the strongest coverage is neither
/// background nor ink: it belongs to an edge.
const EDGE_LOW: f64 = 0.1;
const EDGE_HIGH: f64 = 0.9;

pub(crate) fn run(root: &Path, options: &Options) -> Result<()> {
    let output = Output::prepare(root, options, "type-capture", "native-type")?;
    let mut evidence = json!({
        "schema_version": 1,
        "status": "preparing",
        "kind": "type-comparison",
        "target": output.target,
        "source_commit": output.source_commit(),
        "build": {
            "command": ["cargo", "build", "--locked", "--target", output.target, "-p", "arcforge", "--features", "native-capture"],
            "profile": "debug",
            "feature": "native-capture",
        },
        "tolerances": {
            "cap_height_px": format!("max(1, {CAP_TOLERANCE_RATIO} x native)"),
            "edge_px": EDGE_TOLERANCE_PX,
            "stem": STEM_TOLERANCE,
            "word_width_px": WORD_WIDTH_TOLERANCE_PX,
        },
        "runtime": runtime_provenance(),
        "runs": [],
    });
    output.record(root, &mut evidence, |evidence| {
        capture(root, &output, evidence)
    })?;
    println!(
        "Compared ArcForge's list text with the native list for {}: {}",
        output.target,
        output.directory.display()
    );
    Ok(())
}

fn capture(root: &Path, output: &Output, evidence: &mut Value) -> Result<()> {
    let directory = &output.directory;
    let binary = build_capture_binary(root, &output.target, &output.target_directory)?;
    evidence["binary_sha256"] = json!(bounded_sha256(&binary, MAX_PROGRAM_BYTES)?);
    let fixture = directory.join("type-demo.zip");
    let mut generate = Command::new(if cfg!(windows) { "python" } else { "python3" });
    generate
        .current_dir(root)
        .arg(root.join("scripts/generate_ui_fixture.py"))
        .arg(&fixture)
        .args(["--utc-only", "--file-types"]);
    crate::run(&mut generate)?;
    evidence["fixture"] = json!({
        "file": "type-demo.zip",
        "generator": "scripts/generate_ui_fixture.py",
        "sha256": file_sha256(&fixture)?,
    });
    let reference = Reference::prepare(root, directory)?;
    evidence["display"] = reference.display.clone();
    let mut failures = Vec::new();
    for (name, scale) in scales() {
        let run_directory = directory.join(name);
        let report = capture_run(root, &binary, &fixture, &reference, &run_directory, scale)?;
        for appearance in APPEARANCES {
            if let Some(failure) = report["appearances"][appearance]["failure"].as_str() {
                failures.push(format!("{name}, {appearance}: {failure}"));
            }
        }
        write_json(&run_directory.join("comparison.json"), &report)?;
        evidence["runs"]
            .as_array_mut()
            .expect("runs is an array")
            .push(json!({"directory": name, "comparison": report}));
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "ArcForge's text differs from the native list: {}",
            failures.join("; ")
        )
        .into())
    }
}

/// The runs, by folder name, with the scale requested from the X server on
/// Linux. macOS and Windows use the display's own scale, which is recorded.
fn scales() -> Vec<(&'static str, Option<u32>)> {
    if cfg!(any(target_os = "macos", windows)) {
        vec![("desktop", None)]
    } else {
        vec![("scale-1", Some(1)), ("scale-2", Some(2))]
    }
}

/// The platform's reference list helper, ready to run.
struct Reference {
    program: PathBuf,
    display: Value,
}

impl Reference {
    fn prepare(root: &Path, directory: &Path) -> Result<Self> {
        if cfg!(target_os = "macos") {
            // Ask for a Retina mode first, so the text is measured at two
            // pixels per point where the runner offers one.
            let display = match prepare_mac_helper(root, directory) {
                Ok(helper) => {
                    let mut command = Command::new(helper);
                    command.arg("--hidpi-desktop");
                    match logged_command(&mut command, directory, "mac-hidpi", HELPER_DEADLINE) {
                        Ok(()) => read_json(&directory.join("mac-hidpi.stdout.log"))?,
                        Err(error) => json!({"status": "unavailable", "reason": error.to_string()}),
                    }
                }
                Err(error) => json!({"status": "unavailable", "reason": error.to_string()}),
            };
            let program = directory.join("native-list-macos");
            let mut build = Command::new("xcrun");
            build
                .arg("swiftc")
                .arg(root.join("scripts/native_list_macos.swift"))
                .arg("-o")
                .arg(&program);
            logged_command(
                &mut build,
                directory,
                "native-list-build",
                Duration::from_secs(90),
            )?;
            Ok(Self { program, display })
        } else if cfg!(windows) {
            Ok(Self {
                program: root.join("scripts/native_list_windows.ps1"),
                display: json!({"status": "not-requested", "reason": "Windows runs at the desktop's DPI"}),
            })
        } else {
            Ok(Self {
                program: root.join("scripts/native_list_gtk.py"),
                display: json!({"status": "not-requested", "reason": "X11 scales are requested per run"}),
            })
        }
    }

    /// Draw the reference list in `appearance` into `png` and return the
    /// helper's report.
    fn capture(
        &self,
        root: &Path,
        directory: &Path,
        png: &Path,
        appearance: &str,
        font: &str,
        scale: Option<u32>,
    ) -> Result<Value> {
        let mut command = if cfg!(target_os = "macos") {
            let mut command = Command::new(&self.program);
            command.arg(png).arg(appearance);
            command
        } else if cfg!(windows) {
            let mut command = Command::new("pwsh");
            command
                .args(["-NoProfile", "-NonInteractive", "-File"])
                .arg(&self.program)
                .arg("-Output")
                .arg(png)
                .arg("-Appearance")
                .arg(appearance);
            command
        } else {
            let mut command = Command::new("python3");
            command
                .arg("-B")
                .arg(&self.program)
                .arg(png)
                .arg(appearance)
                .arg(font);
            if let Some(scale) = scale {
                command.env("GDK_SCALE", scale.to_string());
            }
            command
        };
        command.current_dir(root);
        let stem = format!("native-{appearance}");
        let result = logged_command(&mut command, directory, &stem, HELPER_DEADLINE);
        let report = read_json(&directory.join(format!("{stem}.stdout.log")));
        match (result, report) {
            (Ok(()), Ok(report)) if report["status"] == "captured" => Ok(report),
            (_, Ok(report)) => Err(format!(
                "the native list helper did not capture: {}",
                report["reason"].as_str().unwrap_or("no reason given")
            )
            .into()),
            (Err(error), Err(_)) | (Ok(()), Err(error)) => Err(error),
        }
    }
}

/// Capture ArcForge and the reference list at one scale and compare them.
fn capture_run(
    root: &Path,
    binary: &Path,
    fixture: &Path,
    reference: &Reference,
    directory: &Path,
    scale: Option<u32>,
) -> Result<Value> {
    fs::create_dir(directory)?;
    let app_directory = directory.join("arcforge");
    let mut command = Command::new(binary);
    command
        .arg("--capture-type")
        .arg(&app_directory)
        .arg("--")
        .arg(fixture)
        // The window shows recorded moments in the local time zone (#744).
        .env("TZ", "UTC")
        .current_dir(root);
    if let Some(scale) = scale {
        command.env("WINIT_X11_SCALE_FACTOR", scale.to_string());
    }
    logged_command(&mut command, directory, "arcforge", APP_DEADLINE)?;
    let mut appearances = serde_json::Map::new();
    for appearance in APPEARANCES {
        let app = read_json(&app_directory.join(format!("arcforge-{appearance}.json")))?;
        verify_time_cell(&app)?;
        verify_file_type_icons(&app, cfg!(target_os = "macos"))?;
        let app_png = app_directory.join(format!("arcforge-{appearance}.png"));
        let native_png = directory.join(format!("native-{appearance}.png"));
        let native = reference.capture(
            root,
            directory,
            &native_png,
            appearance,
            &gtk_font(&app),
            scale,
        )?;
        let (app_scale, native_scale) = (number(&app, "scale")?, number(&native, "scale")?);
        if (app_scale - native_scale).abs() > 0.01 {
            return Err(format!(
                "ArcForge ran at scale {app_scale} and the native list at {native_scale}"
            )
            .into());
        }
        let app_raster = decode_png(&app_png)?;
        let native_raster = decode_png(&native_png)?;
        let app_glyph = measure(&app_raster, label_rect(&app)?)
            .map_err(|error| format!("ArcForge {appearance}: {error}"))?;
        let native_glyph = measure(&native_raster, label_rect(&native)?)
            .map_err(|error| format!("native {appearance}: {error}"))?;
        for (who, glyph) in [("ArcForge", &app_glyph), ("the native list", &native_glyph)] {
            if (appearance == "dark") != (glyph.background < 128.0) {
                return Err(format!(
                    "{who} did not draw the {appearance} appearance: its background luma is {:.0}",
                    glyph.background
                )
                .into());
            }
        }
        let failure = compare(&app_glyph, &native_glyph, advance_rounding(&native)?);
        let side_by_side = format!("compare-{appearance}.png");
        compose(
            &directory.join(&side_by_side),
            [(&app_raster, &app_glyph), (&native_raster, &native_glyph)],
        )?;
        appearances.insert(
            appearance.into(),
            json!({
                "arcforge": {"report": app, "glyph": app_glyph.to_json()},
                "native": {"report": native, "glyph": native_glyph.to_json()},
                "side_by_side": side_by_side,
                "matched": failure.is_none(),
                "failure": failure,
            }),
        );
    }
    Ok(json!({
        "requested_scale": scale,
        "environment": scale.map(|scale| json!({
            "WINIT_X11_SCALE_FACTOR": scale.to_string(),
            "GDK_SCALE": scale.to_string(),
        })),
        "appearances": appearances,
    }))
}

fn verify_file_type_icons(report: &Value, require_native_unknown: bool) -> Result<()> {
    let [width, height]: [f64; 2] = serde_json::from_value(report["pixel_dimensions"].clone())?;
    for kind in [
        "text",
        "image",
        "folder",
        "empty_folder",
        "files_only_folder",
        "unknown",
    ] {
        let icon = &report["file_type_icons"][kind];
        let [left, top, right, bottom]: [f64; 4] =
            serde_json::from_value(icon["bounds_px"].clone())?;
        if !(0.0 <= left
            && left < right
            && right <= width
            && 0.0 <= top
            && top < bottom
            && bottom <= height)
            || !icon["native"].is_boolean()
            || ((kind != "unknown" || require_native_unknown) && icon["native"] != true)
        {
            return Err(
                format!("the file type specimen has no visible {kind} icon: {icon}").into(),
            );
        }
    }
    Ok(())
}

fn verify_time_cell(report: &Value) -> Result<()> {
    let modified = &report["readme_modified"];
    if modified["text"] != "1970-01-01 00:16:40" {
        return Err("ArcForge did not render the type fixture's exact date".into());
    }
    let bounds = |key| -> Result<[f64; 4]> {
        let value = &modified[key];
        let rect: [f64; 4] = serde_json::from_value(value.clone())?;
        if rect[0] >= rect[2] || rect[1] >= rect[3] {
            return Err(format!("invalid Modified cell bounds for {key}").into());
        }
        Ok(rect)
    };
    let [left, top, right, bottom] = bounds("text_bounds_px")?;
    let [clip_left, clip_top, clip_right, clip_bottom] = bounds("clip_bounds_px")?;
    if clip_left > left || clip_top > top || right > clip_right || bottom > clip_bottom {
        return Err("the Modified column clipped the UTC label".into());
    }
    Ok(())
}

/// The Pango description of ArcForge's body font, so GTK draws the same
/// face at the same size: "Open Sans 14.67px" for "Open Sans Regular".
fn gtk_font(app: &Value) -> String {
    let name = app["font"]["name"].as_str().unwrap_or("Sans");
    let family = name.strip_suffix(" Regular").unwrap_or(name);
    let size = app["font"]["points"].as_f64().unwrap_or(14.67);
    format!("{family} {size}px")
}

fn number(report: &Value, key: &str) -> Result<f64> {
    report[key]
        .as_f64()
        .filter(|value| value.is_finite() && *value > 0.0)
        .ok_or_else(|| format!("the capture report lacks a positive {key}").into())
}

fn label_rect(report: &Value) -> Result<[f64; 4]> {
    let values: Vec<f64> = report["label_rect"]
        .as_array()
        .map(|values| values.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    match values.as_slice() {
        [x, y, width, height]
            if values.iter().all(|value| value.is_finite()) && *width > 0.0 && *height > 0.0 =>
        {
            Ok([*x, *y, *width, *height])
        }
        _ => Err("the capture report lacks the label's rectangle".into()),
    }
}

/// How much wider the native list lays the label out than the font's own
/// advances make it. GDI rounds every letter's advance to a whole pixel and
/// the Win32 helper reports both widths; ArcForge, AppKit and GTK keep the
/// fractions, and their helpers report nothing.
fn advance_rounding(report: &Value) -> Result<f64> {
    if report["label_advances"].is_null() {
        return Ok(0.0);
    }
    let width = |name: &str| {
        report["label_advances"][name]
            .as_f64()
            .filter(|width| width.is_finite() && *width > 0.0)
            .ok_or_else(|| format!("the native report lacks label_advances.{name}"))
    };
    let rounding = width("drawn_px")? - width("exact_px")?;
    let letters = report["label"]
        .as_str()
        .map_or(0, |label| label.chars().count());
    if rounding.abs() > 0.5 * letters as f64 {
        return Err(format!(
            "the native list's advances are {rounding:.2} px off, more than rounding {letters} letters explains"
        )
        .into());
    }
    Ok(rounding)
}

/// What the first glyph of a label looks like in one image.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Glyph {
    /// Cap height in pixels: the summed coverage of the glyph's rows, each
    /// row counted by its strongest pixel relative to the strongest of all.
    pub(super) cap_height: f64,
    /// Rows of the glyph with ink.
    pub(super) cap_rows: usize,
    /// Mean count of edge pixels, between 10% and 90% of the stem's peak in
    /// their row, on the way into the stem, over the middle half of its rows.
    pub(super) edge: f64,
    /// Mean strongest coverage of the stem over those rows, out of 1.
    pub(super) stem: f64,
    /// Luma of the background, out of 255.
    pub(super) background: f64,
    /// Left, top, width and height of the glyph's ink in image pixels.
    pub(super) glyph_box: [usize; 4],
    /// The columns from the first glyph to the end of the word's ink.
    pub(super) word: [usize; 2],
}

impl Glyph {
    fn to_json(&self) -> Value {
        json!({
            "cap_height_px": round2(self.cap_height),
            "cap_rows": self.cap_rows,
            "edge_px": round2(self.edge),
            "stem": round2(self.stem),
            "background_luma": self.background.round(),
            "glyph_box": self.glyph_box,
            "word_columns": self.word,
            "word_width_px": self.word[1] - self.word[0],
        })
    }
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// Measure the first glyph inside `rect` (left, top, width, height in image
/// pixels), searched with a margin of three pixels. The background is the
/// median luma there and the ink is the luma furthest from it, so dark text
/// on light and light text on dark are measured alike.
pub(super) fn measure(raster: &Raster, rect: [f64; 4]) -> Result<Glyph> {
    const MARGIN: f64 = 3.0;
    let clamp = |value: f64, limit: usize| (value.max(0.0) as usize).min(limit);
    let left = clamp((rect[0] - MARGIN).floor(), raster.width);
    let top = clamp((rect[1] - MARGIN).floor(), raster.height);
    let right = clamp((rect[0] + rect[2] + MARGIN).ceil(), raster.width);
    let bottom = clamp((rect[1] + rect[3] + MARGIN).ceil(), raster.height);
    if right < left + 4 || bottom < top + 4 {
        return Err("the label's rectangle is outside the image".into());
    }
    let mut lumas: Vec<f64> = (top..bottom)
        .flat_map(|y| (left..right).map(move |x| (x, y)))
        .map(|(x, y)| raster.luma(x, y))
        .collect();
    lumas.sort_by(f64::total_cmp);
    let background = lumas[lumas.len() / 2];
    let ink = if (lumas[0] - background).abs() >= (lumas[lumas.len() - 1] - background).abs() {
        lumas[0]
    } else {
        lumas[lumas.len() - 1]
    };
    if (ink - background).abs() < 60.0 {
        return Err("there is no text in the label's rectangle".into());
    }
    let coverage = |x: usize, y: usize| {
        ((raster.luma(x, y) - background) / (ink - background)).clamp(0.0, 1.0)
    };
    let column_peak = |x: usize| (top..bottom).map(|y| coverage(x, y)).fold(0.0, f64::max);
    let first = (left..right)
        .find(|x| column_peak(*x) >= INK)
        .ok_or("there is no ink in the label's rectangle")?;
    let word_end = (first..right)
        .rev()
        .find(|x| column_peak(*x) >= INK)
        .map_or(right, |x| x + 1);
    // The word's ink rows estimate the cap height: "Documents" has no
    // ascender above its capital and no descender.
    let word_rows = (top..bottom)
        .filter(|y| (first..word_end).any(|x| coverage(x, *y) >= INK))
        .count();
    // At small sizes the capital touches the next letter through
    // anti-aliased pixels, so no column is background. It ends at the
    // lightest column where a capital's gap lies, 0.6 to 1.4 cap heights
    // from its left edge; its own lighter columns, between the stem and
    // the bowl, lie before that.
    let column_mass = |x: usize| (top..bottom).map(|y| coverage(x, y)).sum::<f64>();
    let window = (first + word_rows * 3 / 5).min(word_end)
        ..(first + (word_rows * 7).div_ceil(5) + 1).min(word_end);
    let end = window
        .clone()
        .min_by(|a, b| column_mass(*a).total_cmp(&column_mass(*b)))
        .unwrap_or(word_end);
    let row_peak = |y: usize| (first..end).map(|x| coverage(x, y)).fold(0.0, f64::max);
    let strongest = (top..bottom).map(row_peak).fold(0.0, f64::max);
    let ink_rows: Vec<usize> = (top..bottom)
        .filter(|y| row_peak(*y) >= INK * strongest)
        .collect();
    let (glyph_top, glyph_bottom) = match (ink_rows.first(), ink_rows.last()) {
        (Some(first_row), Some(last_row)) => (*first_row, *last_row),
        _ => return Err("the first glyph has no ink rows".into()),
    };
    let cap_rows = glyph_bottom - glyph_top + 1;
    let width = end - first;
    if width < 2 {
        return Err(format!("the first glyph is {width} pixels wide").into());
    }
    let cap_height = (top..bottom)
        .map(|y| (row_peak(y) / strongest).min(1.0))
        .sum();
    // The middle half of the rows crosses only the stem and the bowl.
    let quarter = cap_rows / 4;
    let middle: Vec<usize> = (glyph_top + quarter..=glyph_bottom - quarter).collect();
    let stem_columns = first..(first + (cap_rows / 4).max(2)).min(end);
    let mut edge_total = 0.0;
    let mut stem_total = 0.0;
    for y in &middle {
        let peak = stem_columns
            .clone()
            .map(|x| coverage(x, *y))
            .fold(0.0, f64::max);
        if peak <= 0.0 {
            continue;
        }
        stem_total += peak;
        // Walk in from the left of the glyph to the stem's peak in this
        // row, which lies within the stem columns, so the walk never
        // reaches the bowl.
        let mut edges = 0;
        for x in first.saturating_sub(2).max(left)..end {
            let value = coverage(x, *y) / peak;
            if value >= EDGE_HIGH {
                break;
            }
            if value > EDGE_LOW {
                edges += 1;
            }
        }
        edge_total += f64::from(edges);
    }
    let rows = middle.len().max(1) as f64;
    Ok(Glyph {
        cap_height,
        cap_rows,
        edge: edge_total / rows,
        stem: stem_total / rows,
        background,
        glyph_box: [first, glyph_top, width, cap_rows],
        word: [first, word_end],
    })
}

/// Why ArcForge's glyph does not match the native one, if it does not.
/// `rounding` is the part of the native word's width that comes from whole
/// pixel advances.
pub(super) fn compare(app: &Glyph, native: &Glyph, rounding: f64) -> Option<String> {
    let cap_tolerance = (CAP_TOLERANCE_RATIO * native.cap_height).max(1.0);
    let mut reasons = Vec::new();
    if (app.cap_height - native.cap_height).abs() > cap_tolerance {
        reasons.push(format!(
            "cap height {:.2} px against {:.2} px",
            app.cap_height, native.cap_height
        ));
    }
    if app.edge > native.edge + EDGE_TOLERANCE_PX {
        reasons.push(format!(
            "stem edge {:.2} px wide against {:.2} px",
            app.edge, native.edge
        ));
    }
    if (app.stem - native.stem).abs() > STEM_TOLERANCE {
        reasons.push(format!(
            "stem strength {:.2} against {:.2}",
            app.stem, native.stem
        ));
    }
    let app_word = app.word[1] - app.word[0];
    let native_word = native.word[1] - native.word[0];
    if (app_word as f64 - (native_word as f64 - rounding)).abs() > WORD_WIDTH_TOLERANCE_PX {
        let rounded = if rounding == 0.0 {
            String::new()
        } else {
            format!(", {rounding:+.2} px of it from whole-pixel advances")
        };
        reasons.push(format!(
            "word width {app_word} px against {native_word} px{rounded}"
        ));
    }
    (!reasons.is_empty()).then(|| reasons.join(", "))
}

/// Write ArcForge's word and the native one side by side, enlarged without
/// smoothing so each pixel stays visible, with the tops of their first
/// glyphs on one line.
fn compose(path: &Path, parts: [(&Raster, &Glyph); 2]) -> Result<()> {
    const GAP: usize = 4;
    let tallest = parts
        .iter()
        .map(|(_, glyph)| glyph.cap_rows)
        .max()
        .unwrap_or(1);
    let zoom = (64 / tallest).clamp(2, 8);
    let pad = tallest;
    let crops: Vec<(&Raster, [usize; 2], usize)> = parts
        .iter()
        .map(|(raster, glyph)| {
            let left = glyph.word[0].saturating_sub(pad / 2);
            let right = (glyph.word[1] + pad / 2).min(raster.width);
            (*raster, [left, right], glyph.glyph_box[1])
        })
        .collect();
    let width = crops
        .iter()
        .map(|(_, [left, right], _)| (right - left) * zoom)
        .sum::<usize>()
        + GAP * zoom;
    let height = (tallest + 2 * pad) * zoom;
    let mut pixels = vec![128_u8; width * height * 3];
    let mut origin = 0;
    for (raster, [left, right], glyph_top) in crops {
        let top = glyph_top.saturating_sub(pad);
        for row in 0..height / zoom {
            let source_y = top + row;
            if source_y >= raster.height {
                break;
            }
            for column in 0..right - left {
                let [r, g, b, _] = raster.pixel(left + column, source_y);
                for dy in 0..zoom {
                    for dx in 0..zoom {
                        let x = origin + column * zoom + dx;
                        let index = ((row * zoom + dy) * width + x) * 3;
                        pixels[index..index + 3].copy_from_slice(&[r, g, b]);
                    }
                }
            }
        }
        origin += (right - left) * zoom + GAP * zoom;
    }
    let mut encoder = png::Encoder::new(
        BufWriter::new(File::create_new(path)?),
        u32::try_from(width)?,
        u32::try_from(height)?,
    );
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&pixels)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_specimen_requires_visible_native_artwork_for_known_types() {
        let native = json!({"native": true, "bounds_px": [244, 140, 260, 156]});
        let generic = json!({"native": false, "bounds_px": [244, 164, 260, 180]});
        let mut frame = json!({
            "pixel_dimensions": [1280, 800],
            "file_type_icons": {
                "text": native, "image": native, "folder": native, "empty_folder": native,
                "files_only_folder": native,
                "unknown": generic,
            },
        });
        verify_file_type_icons(&frame, false).unwrap();
        assert!(verify_file_type_icons(&frame, true).is_err());
        frame["file_type_icons"]["unknown"]["native"] = json!(true);
        verify_file_type_icons(&frame, true).unwrap();
        frame["file_type_icons"]["image"]["native"] = json!(false);
        assert!(verify_file_type_icons(&frame, false).is_err());
        frame["file_type_icons"]["image"]["native"] = json!(true);
        frame["file_type_icons"]["image"]["bounds_px"][2] = json!(1300);
        assert!(verify_file_type_icons(&frame, false).is_err());
    }

    #[test]
    fn the_time_specimen_requires_the_exact_label_inside_the_modified_clip() {
        let mut frame = json!({"readme_modified": {
            "text": "1970-01-01 00:16:40",
            "text_bounds_px": [430, 80, 590, 96],
            "clip_bounds_px": [425, 76, 604, 100],
        }});
        verify_time_cell(&frame).unwrap();
        frame["readme_modified"]["clip_bounds_px"][2] = json!(578);
        assert!(
            verify_time_cell(&frame)
                .unwrap_err()
                .to_string()
                .contains("clipped")
        );
        frame["readme_modified"]["text"] = json!("1970-01-01 00:16:40 UTC");
        assert!(
            verify_time_cell(&frame)
                .unwrap_err()
                .to_string()
                .contains("exact date")
        );
    }

    /// A light image with a "D"-like glyph: a stem and a closed bowl, `cap`
    /// rows tall from row 10, and an "o" after a gap. `soft` spreads every
    /// edge over one more pixel on each side.
    fn specimen(cap: usize, soft: bool, dark: bool) -> Raster {
        specimen_with_neighbor(cap, soft, dark, 20 + cap, None)
    }

    /// The neighbor represents the last letter of the word. At small
    /// advances it can touch the capital through a column of partial ink.
    fn specimen_with_neighbor(
        cap: usize,
        soft: bool,
        dark: bool,
        o_left: usize,
        touching: Option<f64>,
    ) -> Raster {
        let (width, height) = (60, cap + 20);
        let mut coverage = vec![0.0_f64; width * height];
        let mut ink = |x: usize, y: usize| coverage[y * width + x] = 1.0;
        for y in 10..10 + cap {
            ink(10, y);
            ink(11, y);
            ink(10 + cap * 2 / 3, y);
        }
        for x in 10..10 + cap * 2 / 3 {
            ink(x, 10);
            ink(x, 10 + cap - 1);
        }
        for y in 10 + cap / 3..10 + cap {
            ink(o_left, y);
            ink(o_left + 1, y);
        }
        if let Some(joined) = touching {
            for y in 10 + cap / 3..10 + cap {
                coverage[y * width + o_left - 1] = joined;
            }
        }
        if soft {
            let sharp = coverage.clone();
            for y in 1..height - 1 {
                for x in 1..width - 1 {
                    let around = [(1, 1), (0, 1), (2, 1), (1, 0), (1, 2)]
                        .iter()
                        .map(|(dx, dy)| sharp[(y + dy - 1) * width + x + dx - 1])
                        .sum::<f64>();
                    coverage[y * width + x] = (around / 3.0).min(1.0);
                }
            }
        }
        let (background, text) = if dark { (30.0, 235.0) } else { (250.0, 20.0) };
        let rgba = coverage
            .iter()
            .flat_map(|value| {
                let luma = (background + (text - background) * value).round() as u8;
                [luma, luma, luma, 255]
            })
            .collect();
        Raster {
            width,
            height,
            rgba,
        }
    }

    const RECT: [f64; 4] = [8.0, 6.0, 50.0, 20.0];

    #[test]
    fn a_crisp_glyph_measures_its_cap_height_and_sharp_edges() {
        for dark in [false, true] {
            let glyph = measure(&specimen(10, false, dark), RECT).unwrap();
            assert_eq!(glyph.cap_rows, 10);
            assert!((glyph.cap_height - 10.0).abs() < 0.01, "{glyph:?}");
            assert_eq!(glyph.edge, 0.0);
            assert_eq!(glyph.stem, 1.0);
            assert_eq!(glyph.glyph_box, [10, 10, 7, 10]);
            assert_eq!(glyph.word, [10, 32]);
            assert_eq!(dark, glyph.background < 128.0);
        }
    }

    #[test]
    fn a_capital_joined_to_the_next_letter_ends_at_the_lightest_column() {
        let glyph = measure(
            &specimen_with_neighbor(10, false, false, 18, Some(0.3)),
            RECT,
        )
        .unwrap();
        assert_eq!(glyph.glyph_box, [10, 10, 7, 10]);
        assert_eq!(glyph.cap_rows, 10);
        assert_eq!(glyph.word, [10, 20]);
    }

    #[test]
    fn one_fractional_edge_pixel_is_tolerated_but_a_wider_edge_fails() {
        for dark in [false, true] {
            let crisp = measure(&specimen(10, false, dark), RECT).unwrap();
            let mut raster = specimen(10, true, dark);
            let soft = measure(&raster, RECT).unwrap();
            assert_eq!(soft.edge, 1.0, "{soft:?}");
            assert_eq!(compare(&soft, &crisp, 0.0), None);
            let just_over = Glyph { edge: 1.01, ..soft };
            assert!(
                compare(&just_over, &crisp, 0.0)
                    .unwrap()
                    .contains("stem edge")
            );

            // Extend only the fractional column left of the stem. Both
            // columns stay below the threshold for the word's ink extent.
            for row in raster.rgba.chunks_exact_mut(raster.width * 4) {
                row.copy_within(9 * 4..10 * 4, 8 * 4);
            }
            let wider = measure(&raster, RECT).unwrap();
            assert_eq!(wider.edge, 2.0);
            assert_eq!(wider.word, crisp.word);
            let failure = compare(&wider, &crisp, 0.0).unwrap();
            assert!(failure.contains("stem edge"), "{failure}");
            // Sharper edges than the reference remain acceptable.
            assert_eq!(compare(&crisp, &wider, 0.0), None);
        }
    }

    #[test]
    fn a_stem_much_weaker_or_heavier_than_the_native_one_fails() {
        for dark in [false, true] {
            let crisp = measure(&specimen(10, false, dark), RECT).unwrap();
            let with_stem = |stem| Glyph {
                stem,
                ..crisp.clone()
            };
            let native = with_stem(0.7);
            for stem in [0.5, 0.9] {
                let failure = compare(&with_stem(stem), &native, 0.0).unwrap();
                assert!(failure.contains("stem strength"), "{failure}");
            }
            assert_eq!(compare(&with_stem(0.6), &native, 0.0), None);
            assert_eq!(compare(&with_stem(0.8), &native, 0.0), None);
        }
    }

    #[test]
    fn a_word_can_drift_one_pixel_in_either_direction_but_not_two() {
        for dark in [false, true] {
            let native = measure(&specimen(10, false, dark), RECT).unwrap();
            // The first glyph never moves. Only the extent of the complete
            // word reveals a change in the accumulated advances.
            for x in [28, 29, 31, 32] {
                let raster = specimen_with_neighbor(10, false, dark, x, None);
                let actual = measure(&raster, RECT).unwrap();
                assert_eq!(actual.glyph_box, native.glyph_box);
                assert_eq!(actual.word, [10, x + 2]);
                let result = compare(&actual, &native, 0.0);
                if x.abs_diff(30) == 1 {
                    assert_eq!(result, None);
                } else {
                    let failure = result.unwrap();
                    assert!(failure.contains("word width"), "{failure}");
                }
            }
        }
    }

    /// Segoe UI at 24 px: GDI's whole-pixel advances make the word wider
    /// than its outlines, and only that part is taken off.
    #[test]
    fn whole_pixel_advances_of_the_native_list_are_not_a_difference() {
        let report = |drawn: f64, exact: f64| json!({"label": "Documents", "label_advances": {"drawn_px": drawn, "exact_px": exact}});
        let rounding = advance_rounding(&report(122.0, 120.7)).unwrap();
        assert!((rounding - 1.3).abs() < 1e-9);
        assert_eq!(
            advance_rounding(&json!({"label": "Documents"})).unwrap(),
            0.0
        );
        assert!(advance_rounding(&report(126.0, 120.7)).is_err());
        assert!(advance_rounding(&json!({"label": "D", "label_advances": {}})).is_err());

        let native = measure(&specimen(10, false, false), RECT).unwrap();
        let native_width = native.word[1] - native.word[0];
        let with_width = |width| Glyph {
            word: [native.word[0], native.word[0] + width],
            ..native.clone()
        };
        assert_eq!(
            compare(&with_width(native_width - 2), &native, rounding),
            None
        );
        let failure = compare(&with_width(native_width - 3), &native, rounding).unwrap();
        assert!(failure.contains("+1.30 px"), "{failure}");
        assert!(compare(&with_width(native_width + 1), &native, rounding).is_some());
    }

    #[test]
    fn cap_heights_match_within_a_pixel() {
        for dark in [false, true] {
            let native = measure(&specimen(10, false, dark), RECT).unwrap();
            let one_more = measure(&specimen(11, false, dark), RECT).unwrap();
            let two_more = measure(&specimen(12, false, dark), RECT).unwrap();
            assert_eq!(compare(&one_more, &native, 0.0), None);
            let failure = compare(&two_more, &native, 0.0).unwrap();
            assert!(
                failure.contains("cap height 12.00 px against 10.00 px"),
                "{failure}"
            );
        }
    }

    #[test]
    fn an_empty_or_misplaced_rectangle_is_an_error() {
        let raster = specimen(10, false, false);
        let error = measure(&raster, [40.0, 0.0, 12.0, 6.0]).unwrap_err();
        assert!(error.to_string().contains("no text"), "{error}");
        let error = measure(&raster, [200.0, 0.0, 10.0, 10.0]).unwrap_err();
        assert!(error.to_string().contains("outside"), "{error}");
    }

    #[test]
    fn the_gtk_font_names_arcforge_s_family_and_pixel_size() {
        let app = json!({"font": {"name": "Open Sans Regular", "points": 14.67}});
        assert_eq!(gtk_font(&app), "Open Sans 14.67px");
        assert_eq!(gtk_font(&json!({})), "Sans 14.67px");
    }

    #[test]
    fn the_side_by_side_image_holds_both_words() {
        let directory =
            std::env::temp_dir().join(format!("arcforge-type-compose-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir(&directory).unwrap();
        let path = directory.join("compare.png");
        let raster = specimen(10, false, false);
        let glyph = measure(&raster, RECT).unwrap();
        compose(&path, [(&raster, &glyph), (&raster, &glyph)]).unwrap();
        let written = decode_png(&path).unwrap();
        // Zoom 6: two words of 22 + 10 columns and a gap of 4, 30 rows tall.
        assert_eq!([written.width, written.height], [(32 * 2 + 4) * 6, 30 * 6]);
        fs::remove_dir_all(&directory).unwrap();
    }
}
