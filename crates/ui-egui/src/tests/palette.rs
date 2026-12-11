//! Both appearances keep text and row markers readable (#173): WCAG 2.2 AA
//! asks 4.5:1 for text and 3:1 for the parts of a graphic that carry its
//! meaning.

use super::*;

/// WCAG relative luminance of an opaque sRGB color.
fn luminance(color: egui::Color32) -> f64 {
    let channel = |value: u8| {
        let value = f64::from(value) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
}

pub(super) fn contrast(first: egui::Color32, second: egui::Color32) -> f64 {
    let (first, second) = (luminance(first), luminance(second));
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}

#[test]
fn contrast_matches_the_wcag_examples() {
    let ratio = contrast(egui::Color32::BLACK, egui::Color32::WHITE);
    assert!((ratio - 21.0).abs() < 1e-9, "{ratio}");
    // #767676 on white is the lightest gray that passes 4.5:1.
    let ratio = contrast(egui::Color32::from_gray(0x76), egui::Color32::WHITE);
    assert!((4.5..4.6).contains(&ratio), "{ratio}");
}

#[test]
fn text_and_markers_meet_wcag_aa_in_both_appearances() {
    let mut failures = Vec::new();
    for (name, palette) in [("light", Palette::LIGHT), ("dark", Palette::DARK)] {
        let rows = [("content", palette.content), ("stripe", palette.stripe)];
        let mut check = |what: &str, on: &str, ratio: f64, minimum: f64| {
            if ratio < minimum {
                failures.push(format!(
                    "{name}: {what} on {on} is {ratio:.2}:1, below {minimum}:1"
                ));
            }
        };
        for (on, background) in [
            ("content", palette.content),
            ("stripe", palette.stripe),
            ("sidebar", palette.sidebar),
            ("chrome", palette.chrome),
            ("panel", palette.panel),
            ("window", palette.window),
        ] {
            check("text", on, contrast(palette.text, background), 4.5);
            check("quiet text", on, contrast(palette.quiet, background), 4.5);
        }
        check(
            "text",
            "sidebar selection",
            contrast(palette.text, palette.sidebar_selection),
            4.5,
        );
        check(
            "selected row text",
            "selection",
            contrast(egui::Color32::WHITE, selection_color()),
            4.5,
        );
        for (mark, color) in [
            ("added marker", palette.added),
            ("moved marker", palette.moved),
            ("contains marker", palette.contains),
        ] {
            for (on, background) in rows {
                check(mark, on, contrast(color, background), 3.0);
            }
            // A selected row rings its marker with the content color.
            check(mark, "its ring", contrast(color, palette.content), 3.0);
            if mark != "contains marker" {
                check(
                    "marker glyph",
                    mark,
                    contrast(palette.mark_glyph, color),
                    3.0,
                );
            }
        }
        check(
            "marker ring",
            "selection",
            contrast(palette.content, selection_color()),
            3.0,
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn the_style_uses_each_appearance_text_colors() {
    let context = egui::Context::default();
    configure_style(&context);
    for (theme, palette) in [
        (egui::Theme::Light, Palette::LIGHT),
        (egui::Theme::Dark, Palette::DARK),
    ] {
        let visuals = context.style_of(theme).visuals.clone();
        assert_eq!(visuals.widgets.noninteractive.fg_stroke.color, palette.text);
        assert_eq!(
            visuals.widgets.inactive.fg_stroke.color,
            palette.control_text
        );
        assert_eq!(visuals.panel_fill, palette.panel);
    }
    // Without a reported system appearance, the system choice is light.
    assert_eq!(
        context.options(|options| options.fallback_theme),
        egui::Theme::Light
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_side_panes_reveal_the_native_appkit_material() {
    let context = egui::Context::default();
    let mut colors = None;
    let mut output = context.run_ui(egui::RawInput::default(), |ui| {
        colors = Some((sidebar_color(ui), inspector_color(ui)));
    });
    output.textures_delta.clear();

    assert_eq!(
        colors,
        Some((egui::Color32::TRANSPARENT, egui::Color32::TRANSPARENT))
    );
}
