//! Render client-area frames of the Quick Look preview for evidence.
//!
//! `render_scenes <fixtures> <output>` draws the real controller into PNG
//! files without a screen, a Quick Look host or window chrome, and prints
//! one JSON line per scene. `scripts/check_macos_quicklook.py` writes the
//! fixtures. Real Quick Look captures need an unlocked screen; see
//! screenshots/native-archive-preview/macos/README.md.

#[cfg(target_os = "macos")]
fn main() {
    use std::path::PathBuf;

    use arcforge_quicklook_macos::columns::{Column, Settings};
    use arcforge_quicklook_macos::{RenderScene, render_scene};

    let mut arguments = std::env::args_os().skip(1).map(PathBuf::from);
    let (Some(fixtures), Some(output)) = (arguments.next(), arguments.next()) else {
        eprintln!("usage: render_scenes <fixtures> <output>");
        std::process::exit(2);
    };
    let standard = Settings::default();
    let all_columns = Settings {
        columns: Column::ALL.to_vec(),
        ..Settings::default()
    };
    let expanded = Settings {
        expand_folders: true,
        ..Settings::default()
    };
    // (file, archive, size, dark, settings, expand, recursive, hidden, select)
    type Scene<'a> = (
        &'a str,
        &'a str,
        (f64, f64),
        bool,
        &'a Settings,
        &'a [&'a str],
        Option<&'a str>,
        bool,
        Option<&'a str>,
    );
    let trip: &[&str] = &["Trip"];
    let scenes: [Scene; 33] = [
        (
            "01-outline-light.png",
            "Trip Photos.zip",
            (760.0, 480.0),
            false,
            &standard,
            &[],
            None,
            false,
            None,
        ),
        (
            "02-outline-dark.png",
            "Trip Photos.zip",
            (760.0, 480.0),
            true,
            &standard,
            &[],
            None,
            false,
            None,
        ),
        (
            "03-expanded.png",
            "Trip Photos.zip",
            (760.0, 480.0),
            false,
            &standard,
            &["Trip Photos"],
            None,
            false,
            None,
        ),
        (
            "04-option-expand-all.png",
            "Trip Photos.zip",
            (760.0, 480.0),
            false,
            &standard,
            &[],
            Some("Trip Photos"),
            false,
            None,
        ),
        (
            "05-hidden-shown-keeps-expansion.png",
            "Trip Photos.zip",
            (760.0, 480.0),
            false,
            &standard,
            &["Trip Photos"],
            None,
            true,
            None,
        ),
        (
            "06-all-columns.png",
            "Trip Photos.zip",
            (900.0, 480.0),
            false,
            &all_columns,
            &[],
            Some("Trip Photos"),
            false,
            None,
        ),
        (
            "07-folders-start-expanded-dark.png",
            "Trip Photos.zip",
            (760.0, 480.0),
            true,
            &expanded,
            &[],
            None,
            false,
            None,
        ),
        (
            "08-narrow.png",
            "Trip Photos.zip",
            (360.0, 300.0),
            false,
            &standard,
            &["Trip Photos"],
            None,
            false,
            None,
        ),
        (
            "09-encrypted-entries.png",
            "Encrypted Entries.zip",
            (760.0, 480.0),
            false,
            &standard,
            &["Docs"],
            None,
            false,
            None,
        ),
        (
            "10-damaged.png",
            "Truncated.zip",
            (760.0, 480.0),
            false,
            &standard,
            &[],
            None,
            false,
            None,
        ),
        (
            "11-empty.png",
            "Empty.zip",
            (760.0, 480.0),
            false,
            &standard,
            &[],
            None,
            false,
            None,
        ),
        (
            "12-not-an-archive-dark.png",
            "notes.txt",
            (760.0, 480.0),
            true,
            &standard,
            &[],
            None,
            false,
            None,
        ),
        (
            "13-partial.png",
            "Partial.zip",
            (760.0, 480.0),
            false,
            &standard,
            &[],
            None,
            false,
            None,
        ),
        (
            "14-too-many-entries.png",
            "Too Many.zip",
            (760.0, 480.0),
            false,
            &standard,
            &[],
            None,
            false,
            None,
        ),
        (
            "15-7z.png",
            "Sample.7z",
            (760.0, 480.0),
            false,
            &standard,
            &[],
            Some("Trip"),
            false,
            None,
        ),
        (
            "16-rar5.png",
            "Sample RAR5.rar",
            (900.0, 480.0),
            false,
            &all_columns,
            &[],
            Some("Trip"),
            false,
            None,
        ),
        (
            "17-rar4-dark.png",
            "Sample RAR4.rar",
            (760.0, 480.0),
            true,
            &standard,
            &[],
            Some("Trip"),
            false,
            None,
        ),
        (
            "18-rar-encrypted-names.png",
            "Encrypted Names.rar",
            (760.0, 480.0),
            false,
            &standard,
            &[],
            None,
            false,
            None,
        ),
        (
            "19-rar-volume-set.png",
            "Volumes.part01.rar",
            (760.0, 480.0),
            false,
            &standard,
            &[],
            None,
            false,
            None,
        ),
        (
            "20-tar.png",
            "Sample.tar",
            (760.0, 480.0),
            false,
            &standard,
            trip,
            None,
            false,
            None,
        ),
        (
            "21-tar-gz.png",
            "Sample.tar.gz",
            (760.0, 480.0),
            false,
            &standard,
            &[],
            Some("Trip"),
            false,
            None,
        ),
        (
            "22-tar-bz2.png",
            "Sample.tar.bz2",
            (760.0, 480.0),
            false,
            &standard,
            trip,
            None,
            false,
            None,
        ),
        (
            "23-tar-xz.png",
            "Sample.tar.xz",
            (760.0, 480.0),
            false,
            &standard,
            trip,
            None,
            false,
            None,
        ),
        (
            "24-tar-zst-dark.png",
            "Sample.tar.zst",
            (760.0, 480.0),
            true,
            &standard,
            &[],
            Some("Trip"),
            false,
            None,
        ),
        (
            "25-tar-lz.png",
            "Sample.tar.lz",
            (760.0, 480.0),
            false,
            &standard,
            trip,
            None,
            false,
            None,
        ),
        (
            "26-tar-br.png",
            "Sample.tar.br",
            (760.0, 480.0),
            false,
            &standard,
            trip,
            None,
            false,
            None,
        ),
        (
            "27-gzip-stream.png",
            "Readme.txt.gz",
            (760.0, 480.0),
            false,
            &all_columns,
            &[],
            None,
            false,
            None,
        ),
        (
            "28-zstd-stream.png",
            "Readme.txt.zst",
            (760.0, 480.0),
            false,
            &standard,
            &[],
            None,
            false,
            None,
        ),
        (
            "29-xz-stream.png",
            "Readme.txt.xz",
            (760.0, 480.0),
            false,
            &standard,
            &[],
            None,
            false,
            None,
        ),
        (
            "30-lzma-stream.png",
            "Readme.txt.lzma",
            (760.0, 480.0),
            false,
            &standard,
            &[],
            None,
            false,
            None,
        ),
        (
            "31-compress-stream.png",
            "Readme.txt.Z",
            (760.0, 480.0),
            false,
            &standard,
            &[],
            None,
            false,
            None,
        ),
        (
            "32-brotli-stream-dark.png",
            "Readme.txt.br",
            (760.0, 480.0),
            true,
            &standard,
            &[],
            None,
            false,
            None,
        ),
        // What Quick Look shows for a volume set: its sandbox grants the
        // first volume only.
        (
            "33-rar-first-volume-alone.png",
            "First Part/Volumes.part01.rar",
            (760.0, 480.0),
            false,
            &standard,
            &[],
            None,
            false,
            None,
        ),
    ];
    // Increase Contrast, light and dark, and a message with its button.
    // AppKit has no larger text setting to apply to a view: macOS's text
    // size applies to the apps that adopt it, and the extension uses the
    // system font at its standard size, as Finder's list does by default.
    let volumes_alone: &[&str] = &[];
    let contrast: [Scene; 3] = [
        (
            "34-increase-contrast-light.png",
            "Encrypted Entries.zip",
            (760.0, 480.0),
            false,
            &all_columns,
            &["Docs"],
            None,
            false,
            Some("Readme.txt"),
        ),
        (
            "35-increase-contrast-dark.png",
            "Encrypted Entries.zip",
            (760.0, 480.0),
            true,
            &all_columns,
            &["Docs"],
            None,
            false,
            Some("Readme.txt"),
        ),
        (
            "36-increase-contrast-message.png",
            "First Part/Volumes.part01.rar",
            (760.0, 480.0),
            false,
            &standard,
            volumes_alone,
            None,
            false,
            None,
        ),
    ];
    let scenes = scenes
        .into_iter()
        .map(|scene| (scene, false))
        .chain(contrast.into_iter().map(|scene| (scene, true)));
    let mut failed = false;
    for ((file, archive, size, dark, settings, expand, recursive, hidden, select), high_contrast) in
        scenes
    {
        let archive = fixtures.join(archive);
        let png = output.join(file);
        let result = render_scene(&RenderScene {
            archive: &archive,
            output: &png,
            size,
            scale: 2.0,
            dark,
            high_contrast,
            settings: settings.clone(),
            expand,
            expand_recursively: recursive,
            toggle_hidden: hidden,
            select,
        });
        match result {
            Ok(report) => println!(
                "{{\"scene\":{},\"state\":{},\"rows\":{},\"summary\":{},\"message\":{},\"points\":[{},{}],\"pixels\":[{},{}],\"dark\":{dark},\"high_contrast\":{high_contrast}}}",
                json(file),
                json(&report.state),
                report.rows,
                json(&report.summary),
                json(&report.message),
                report.points.0,
                report.points.1,
                report.pixels.0,
                report.pixels.1
            ),
            Err(error) => {
                failed = true;
                println!("{{\"scene\":{},\"error\":{}}}", json(file), json(&error));
            }
        }
    }
    if failed {
        std::process::exit(1);
    }
}

/// A JSON string literal.
#[cfg(target_os = "macos")]
fn json(text: &str) -> String {
    let mut quoted = String::from('"');
    for character in text.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            character if u32::from(character) < 0x20 => {
                quoted.push_str(&format!("\\u{:04x}", u32::from(character)));
            }
            character => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("render_scenes draws AppKit views and runs only on macOS");
    std::process::exit(1);
}
