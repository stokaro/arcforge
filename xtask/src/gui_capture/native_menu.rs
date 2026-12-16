//! The selected row's context menu (scene 11), the menu for the empty part
//! of the list (scene 39), the menu for a row outside the selection
//! (scene 40) and a row menu in the dark appearance (scene 43). macOS and Windows show the platform's own
//! menu, a separate window the client image does not contain, so an OS
//! observer captures it while the application keeps it open. Linux draws the
//! menu inside the window.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::{Value, json};

use super::{Result, dark_luma, file_sha256, logged_command, png_dimensions_at_least, read_json};

/// A context menu is far smaller than a window; the helpers reject menus
/// under 80 by 40 pixels.
const MENU_MINIMUM: [u32; 2] = [80, 40];

/// A capture scene that opens a context menu.
pub(super) struct MenuScene {
    pub scene: &'static str,
    /// The scene metadata key that describes the menu.
    key: &'static str,
    /// Items the menu must offer, in this order, in macOS and GNOME title
    /// case; Windows writes them in sentence case (#502).
    required: &'static [&'static str],
    /// The menu is shown in the dark appearance.
    dark: bool,
    /// The file's Open With submenu follows Open in Default App.
    open_with: bool,
}

const MENU_SCENES: [MenuScene; 4] = [
    MenuScene {
        scene: "11-entry-context-menu",
        key: "entry_context_menu",
        required: &[
            "Open in Default App",
            "Extract Selected…",
            "Rename…",
            "Copy",
            "Delete Selected",
        ],
        dark: false,
        open_with: true,
    },
    MenuScene {
        scene: "39-background-context-menu",
        key: "background_context_menu",
        required: &[
            "New Folder",
            "Paste",
            "Extract All…",
            "Select All",
            "as Outline",
            "as List",
        ],
        dark: false,
        open_with: false,
    },
    MenuScene {
        scene: "40-unselected-row-menu",
        key: "unselected_row_context_menu",
        required: &[
            "Open in Default App",
            "Extract Selected…",
            "Rename…",
            "Copy",
            "Delete Selected",
        ],
        dark: false,
        open_with: true,
    },
    MenuScene {
        scene: "43-dark-row-menu",
        key: "dark_row_context_menu",
        required: &["Rename…", "Copy", "Delete Selected"],
        dark: true,
        open_with: false,
    },
];

/// The menu `scene` opens, if it opens one.
pub(super) fn menu_scene(scene: &str) -> Option<&'static MenuScene> {
    MENU_SCENES.iter().find(|menu| menu.scene == scene)
}

/// The last item of both menus, which shows the inspector: named as the
/// macOS menu bar names it, and as Explorer and GNOME Files name it.
fn info_title(os: &str) -> &'static str {
    if os == "macos" {
        "Show Inspector"
    } else {
        "Properties"
    }
}

/// The Open With submenu's title, in Explorer's sentence case on Windows.
fn open_with_title(os: &str) -> &'static str {
    if os == "windows" {
        "Open with"
    } else {
        "Open With"
    }
}

/// macOS `kCGPopUpMenuWindowLevel`.
const MAC_MENU_LAYER: u64 = 101;

/// The presentation scene 11 must use on `os`.
fn expected_presentation(os: &str) -> &'static str {
    if matches!(os, "macos" | "windows") {
        "native"
    } else {
        "drawn"
    }
}

/// The menu items the application reports, separators as "-". The menu
/// must be the platform's own where one exists and offer the row commands.
pub(super) fn validate_metadata(
    observed: &Value,
    os: &str,
    scene: &MenuScene,
) -> Result<Vec<String>> {
    let menu = &observed[scene.key];
    let presentation = expected_presentation(os);
    if menu["presentation"] != presentation {
        return Err(format!(
            "the row menu must be {presentation} on {os}, not {}",
            menu["presentation"]
        )
        .into());
    }
    let items = menu["items"]
        .as_array()
        .ok_or("the row menu metadata has no items")?
        .iter()
        .map(|item| item.as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .ok_or("the row menu items are not all text")?;
    let mut remaining = items.iter();
    for required in scene.required {
        let required = super::os_case(os, required);
        if !remaining.any(|item| *item == required) {
            return Err(format!("the row menu lacks {required} in its place: {items:?}").into());
        }
    }
    if scene.open_with {
        let open = super::os_case(os, "Open in Default App");
        let after_open = items
            .iter()
            .position(|item| *item == open)
            .and_then(|index| items.get(index + 1));
        if after_open.map(String::as_str) != Some(open_with_title(os)) {
            return Err(format!(
                "the file's menu lacks {} after {open}: {items:?}",
                open_with_title(os)
            )
            .into());
        }
    }
    if items.last().map(String::as_str) != Some(info_title(os)) {
        return Err(format!("the menu does not end with {}: {items:?}", info_title(os)).into());
    }
    if items.first().is_none_or(|item| item == "-")
        || items.last().is_none_or(|item| item == "-")
        || items
            .windows(2)
            .any(|pair| pair[0] == "-" && pair[1] == "-")
    {
        return Err(format!("the row menu has stray separators: {items:?}").into());
    }
    Ok(items)
}

/// Check the observer's report against the application's items.
pub(super) fn validate_report(
    report: &Value,
    app_pid: u32,
    os: &str,
    items: &[String],
    dimensions: [u32; 2],
) -> Result<()> {
    if report["status"] != "captured"
        || report["process_id"].as_u64() != Some(u64::from(app_pid))
        || dimensions[0] < 80
        || dimensions[1] < 40
    {
        return Err("the native row menu capture is missing or not the application's".into());
    }
    match os {
        "macos" => {
            if report["capture_presentation"] != "menu"
                || report["window_layer"].as_u64() != Some(MAC_MENU_LAYER)
                || report["capture_api"] != "/usr/sbin/screencapture -x -R"
            {
                return Err("the macOS capture is not a pop-up menu window".into());
            }
            // The image covers the menu window's bounds and nothing else, at
            // the display's whole-number scale.
            let region: Option<Vec<u64>> = report["capture_region"]
                .as_array()
                .and_then(|values| values.iter().map(Value::as_u64).collect());
            let fits = region.is_some_and(|region| {
                region.len() == 4
                    && (1..=3).any(|scale| {
                        u64::from(dimensions[0]) == region[2] * scale
                            && u64::from(dimensions[1]) == region[3] * scale
                    })
            });
            if !fits {
                return Err(format!(
                    "the macOS menu image {dimensions:?} does not match the menu bounds {}",
                    report["capture_region"]
                )
                .into());
            }
        }
        "windows" => {
            let expected: Vec<&str> = items
                .iter()
                .map(String::as_str)
                .filter(|item| *item != "-")
                .collect();
            let reported: Option<Vec<&str>> = report["menu_items"]
                .as_array()
                .and_then(|names| names.iter().map(Value::as_str).collect());
            if report["window_class"] != "#32768"
                || report["ownership_verified"] != true
                || !matches!(
                    report["capture_mode"].as_str(),
                    Some("desktop-copy" | "print-window")
                )
                || reported.as_deref() != Some(expected.as_slice())
            {
                return Err(format!(
                    "the Win32 menu does not show the application's items: {:?}",
                    report["menu_items"]
                )
                .into());
            }
        }
        _ => return Err(format!("no native row menu on {os}").into()),
    }
    Ok(())
}

fn validate_windows_open_with(
    report: &Value,
    measurement: &Value,
    app_pid: u32,
    parent: u64,
    dimensions: [u32; 2],
) -> Result<()> {
    let items = report["menu_items"]
        .as_array()
        .ok_or("the Win32 Open with submenu has no item names")?;
    let icons = report["bitmap_items"]
        .as_array()
        .ok_or("the Win32 Open with submenu has no bitmap inspection")?;
    let positions = report["bitmap_positions"]
        .as_array()
        .ok_or("the Win32 Open with submenu has no bitmap item positions")?;
    let menu = report["menu_handle"]
        .as_u64()
        .filter(|&handle| handle != 0)
        .ok_or("the Win32 Open with submenu has no menu handle")?;
    let parent_menu = report["parent_menu_handle"]
        .as_u64()
        .filter(|&handle| handle != 0 && handle != menu)
        .ok_or("the Win32 Open with submenu has no distinct parent menu handle")?;
    let bitmaps = measurement["bitmaps"]
        .as_array()
        .ok_or("the Win32 Open with submenu has no measured bitmap dimensions")?;
    let application_dpi = measurement["application_dpi"]
        .as_u64()
        .filter(|&dpi| dpi > 0 && u32::try_from(dpi).is_ok())
        .ok_or("the Win32 Open with submenu has no ArcForge window DPI")?;
    // The Windows command menu uses a 16-pixel icon at 96 DPI, rounded to the
    // nearest pixel, with an 80-pixel maximum at 500% desktop scaling.
    let icon_pixels = ((16 * application_dpi + 48) / 96).clamp(16, 80);
    let expected_bitmap = json!([icon_pixels, icon_pixels]);
    if report["status"] != "captured"
        || report["window_id"]
            .as_u64()
            .is_none_or(|id| id == 0 || id == parent)
        || report["parent_window_id"] != parent
        || report["process_id"] != app_pid
        || report["window_class"] != "#32768"
        || report["input"] != "pointer-hover"
        || !matches!(
            report["capture_mode"].as_str(),
            Some("desktop-copy" | "print-window")
        )
        || report["pixel_dimensions"] != json!(dimensions)
        || report["dpi"].as_u64().is_none_or(|dpi| dpi == 0)
        || items.last().and_then(Value::as_str) != Some("Choose another app")
        || items.iter().any(|name| {
            name.as_str()
                .is_some_and(|name| name.starts_with("Looking for"))
        })
        || icons.is_empty()
        || icons.iter().any(|name| {
            name.as_str().is_none_or(str::is_empty)
                || name == "Choose another app"
                || !items.contains(name)
        })
    {
        return Err(format!("invalid native Windows Open with evidence: {report}").into());
    }
    if measurement["process_id"] != app_pid
        || measurement["menu_handle"] != menu
        || measurement["parent_menu_handle"] != parent_menu
    {
        return Err(format!(
            "ArcForge's bitmap measurement belongs to a different menu: {measurement}"
        )
        .into());
    }
    if icons.len() != positions.len()
        || bitmaps.len() != positions.len()
        || positions.iter().zip(bitmaps).any(|(position, bitmap)| {
            position.as_u64().is_none() || *bitmap != json!([position, expected_bitmap])
        })
    {
        return Err(format!(
            "Win32 Open with expected {icon_pixels} × {icon_pixels} icons at positions {positions:?} for ArcForge at {application_dpi} DPI: {measurement}"
        )
        .into());
    }
    Ok(())
}

fn menu_dimensions(scene: &str, report: &Value, png: &Path) -> Result<[u32; 2]> {
    if report["status"] != "captured" {
        let reason = report["reason"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("the helper did not confirm the capture");
        return Err(format!("{scene}: native menu unavailable: {reason}").into());
    }
    png_dimensions_at_least(png, MENU_MINIMUM)
        .map_err(|error| format!("{scene}: invalid native menu image: {error}").into())
}

/// Capture the scene's open native menu, or None where the menu is drawn in
/// the client image.
pub(super) fn capture(
    root: &Path,
    mac_helper: &Result<PathBuf>,
    directory: &Path,
    scene: &MenuScene,
    app_pid: u32,
    observed: &Value,
) -> Result<Option<Value>> {
    let os = std::env::consts::OS;
    let items = validate_metadata(observed, os, scene)?;
    if expected_presentation(os) == "drawn" {
        return Ok(None);
    }
    let stem = format!("{}-native-menu", scene.scene);
    let png = directory.join(format!("{stem}.png"));
    let open_with = cfg!(windows) && scene.scene == "11-entry-context-menu";
    let submenu_name = format!("{}-open-with.png", scene.scene);
    let submenu_png = directory.join(&submenu_name);
    let helper = if cfg!(windows) {
        "scripts/capture_windows_menu.ps1"
    } else {
        "scripts/capture_macos_window.swift"
    };
    let mut command = if cfg!(windows) {
        let mut command = Command::new("pwsh");
        command
            .args(["-NoProfile", "-NonInteractive", "-File"])
            .arg(root.join(helper))
            .arg("-AppProcessId")
            .arg(app_pid.to_string())
            .arg("-Output")
            .arg(&png);
        if open_with {
            command.arg("-OpenWithOutput").arg(&submenu_png);
        }
        command
    } else {
        let binary = mac_helper
            .as_ref()
            .map_err(|error| format!("the macOS capture helper is unavailable: {error}"))?;
        let mut command = Command::new(binary);
        command.arg(app_pid.to_string()).arg(&png).arg("--menu");
        command
    };
    command.current_dir(root);
    logged_command(&mut command, directory, &stem, Duration::from_secs(35))?;
    let mut report = read_json(&directory.join(format!("{stem}.stdout.log")))?;
    let dimensions = menu_dimensions(scene.scene, &report, &png)?;
    validate_report(&report, app_pid, os, &items, dimensions)?;
    if open_with {
        let parent = report["window_id"]
            .as_u64()
            .ok_or("the Win32 context menu has no window ID")?;
        let submenu = &mut report["open_with"];
        match submenu["status"].as_str() {
            Some("blocked") if submenu["reason"].as_str().is_some_and(|s| !s.is_empty()) => {}
            Some("captured") => {
                let dimensions = png_dimensions_at_least(&submenu_png, MENU_MINIMUM)?;
                let bitmaps = directory
                    .join("client")
                    .join(format!("{}-bitmaps.json", scene.scene));
                let deadline = std::time::Instant::now() + Duration::from_secs(2);
                while !bitmaps.try_exists()? && std::time::Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(25));
                }
                let measurement = read_json(&bitmaps)?;
                validate_windows_open_with(submenu, &measurement, app_pid, parent, dimensions)?;
                submenu["bitmap_measurement"] = measurement;
                submenu["bitmap_measurement_sha256"] = json!(file_sha256(&bitmaps)?);
                submenu["png"] = json!(submenu_name);
                submenu["sha256"] = json!(file_sha256(&submenu_png)?);
            }
            _ => return Err(format!("missing native Windows Open with capture: {submenu}").into()),
        }
    }
    if scene.dark {
        report["mean_luma"] = json!(dark_luma(&png, &format!("the {} menu", scene.scene))?);
    }
    report["window_role"] = json!("context-menu");
    report["png"] = json!(format!("{stem}.png"));
    report["sha256"] = json!(file_sha256(&png)?);
    report["pixel_dimensions"] = json!(dimensions);
    report["helper"] = json!(helper);
    report["helper_sha256"] = json!(file_sha256(&root.join(helper))?);
    Ok(Some(report))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<String> {
        items_on("linux")
    }

    fn items_on(os: &str) -> Vec<String> {
        [
            "Open in Default App",
            open_with_title(os),
            "Preview",
            "-",
            "Extract Selected…",
            "-",
            "Rename…",
            "New Folder",
            "-",
            "Cut",
            "Copy",
            "Paste",
            "-",
            "Delete Selected",
            "-",
            info_title(os),
        ]
        .map(|item| super::super::os_case(os, item))
        .to_vec()
    }

    fn observed(presentation: &str, items: &[String]) -> Value {
        json!({"entry_context_menu": {"presentation": presentation, "items": items}})
    }

    fn entry() -> &'static MenuScene {
        menu_scene("11-entry-context-menu").unwrap()
    }

    #[test]
    fn windows_open_with_requires_native_application_bitmaps() {
        let report = json!({
            "status": "captured",
            "window_id": 25,
            "parent_window_id": 24,
            "process_id": 7,
            "window_class": "#32768",
            "input": "pointer-hover",
            "capture_mode": "desktop-copy",
            "menu_items": ["Notepad", "Choose another app"],
            "bitmap_items": ["Notepad"],
            "bitmap_positions": [0],
            "menu_handle": 35,
            "parent_menu_handle": 34,
            "dpi": 192,
            "pixel_dimensions": [200, 80],
        });
        let measurement = json!({
            "process_id": 7,
            "parent_menu_handle": 34,
            "menu_handle": 35,
            "application_dpi": 192,
            "bitmaps": [[0, [32, 32]]],
        });
        for (dpi, size) in [(96, 16), (120, 20), (168, 28), (192, 32), (480, 80)] {
            let mut scaled = measurement.clone();
            scaled["application_dpi"] = json!(dpi);
            scaled["bitmaps"] = json!([[0, [size, size]]]);
            validate_windows_open_with(&report, &scaled, 7, 24, [200, 80]).unwrap();
        }

        for (field, invalid) in [
            ("parent_window_id", json!(23)),
            ("process_id", json!(8)),
            ("window_id", json!(24)),
            ("capture_mode", json!("client")),
            ("bitmap_items", json!([])),
            ("bitmap_items", json!(["Choose another app"])),
            ("bitmap_items", json!(["Word"])),
            ("dpi", json!(0)),
            ("bitmap_positions", json!([1])),
            ("bitmap_positions", json!([0, 1])),
            (
                "menu_items",
                json!(["Notepad", "Looking for applications…", "Choose another app"]),
            ),
        ] {
            let mut altered = report.clone();
            altered[field] = invalid;
            assert!(
                validate_windows_open_with(&altered, &measurement, 7, 24, [200, 80]).is_err(),
                "{field}"
            );
        }
        for (field, invalid) in [
            ("process_id", json!(8)),
            ("menu_handle", json!(36)),
            ("parent_menu_handle", json!(36)),
            ("application_dpi", json!(0)),
            ("bitmaps", json!([])),
            ("bitmaps", json!([[0, [16, 16]]])),
            ("bitmaps", json!([[0, [32, 16]]])),
        ] {
            let mut altered = measurement.clone();
            altered[field] = invalid;
            assert!(
                validate_windows_open_with(&report, &altered, 7, 24, [200, 80]).is_err(),
                "{field}"
            );
        }
    }

    #[test]
    fn the_menu_is_native_on_macos_and_windows_and_drawn_on_linux() {
        for (os, presentation) in [
            ("macos", "native"),
            ("windows", "native"),
            ("linux", "drawn"),
        ] {
            let valid = observed(presentation, &items_on(os));
            assert_eq!(
                validate_metadata(&valid, os, entry()).unwrap(),
                items_on(os)
            );
            let other = if presentation == "native" {
                "drawn"
            } else {
                "native"
            };
            let invalid = observed(other, &items_on(os));
            assert!(validate_metadata(&invalid, os, entry()).is_err(), "{os}");
            // Another platform's name for the info item is not this one's.
            let foreign = if os == "macos" { "linux" } else { "macos" };
            let renamed = observed(presentation, &items_on(foreign));
            assert!(validate_metadata(&renamed, os, entry()).is_err(), "{os}");
        }
    }

    #[test]
    fn the_menu_must_offer_the_row_commands_without_stray_separators() {
        let mut missing = items();
        missing.retain(|item| item != "Delete Selected");
        assert!(validate_metadata(&observed("drawn", &missing), "linux", entry()).is_err());
        let mut reordered = items();
        reordered.swap(0, 15);
        assert!(validate_metadata(&observed("drawn", &reordered), "linux", entry()).is_err());
        let mut doubled = items();
        doubled.insert(3, "-".into());
        assert!(validate_metadata(&observed("drawn", &doubled), "linux", entry()).is_err());
        assert!(validate_metadata(&json!({}), "linux", entry()).is_err());
    }

    #[test]
    fn a_files_menu_has_open_with_in_the_platforms_words_after_open() {
        let mut without = items();
        without.retain(|item| item != "Open With");
        assert!(validate_metadata(&observed("drawn", &without), "linux", entry()).is_err());
        let windows = items_on("windows");
        assert_eq!(windows[1], "Open with");
        assert!(validate_metadata(&observed("native", &windows), "windows", entry()).is_ok());
        assert!(validate_metadata(&observed("native", &windows), "macos", entry()).is_err());
        // Windows writes the row commands in sentence case (#502).
        assert_eq!(windows[0], "Open in default app");
        assert_eq!(windows[13], "Delete selected");
        let macos = items_on("macos");
        assert!(validate_metadata(&observed("native", &macos), "windows", entry()).is_err());
        let mut moved = items();
        moved.swap(1, 2);
        assert!(validate_metadata(&observed("drawn", &moved), "linux", entry()).is_err());
    }

    #[test]
    fn the_empty_area_menu_offers_folder_commands_under_its_own_key() {
        let background = menu_scene("39-background-context-menu").unwrap();
        let items: Vec<String> = [
            "New Folder",
            "Paste",
            "-",
            "Extract All…",
            "Select All",
            "-",
            "as Outline",
            "as List",
            "-",
            "Properties",
        ]
        .map(str::to_owned)
        .to_vec();
        let value = json!({"background_context_menu": {"presentation": "drawn", "items": items}});
        assert_eq!(
            validate_metadata(&value, "linux", background).unwrap(),
            items
        );
        // The row menu's metadata does not stand in for it.
        assert!(validate_metadata(&observed("drawn", &items), "linux", background).is_err());
        assert!(validate_metadata(&value, "linux", entry()).is_err());
        assert!(menu_scene("12-rename-editor").is_none());
    }

    #[test]
    fn a_windows_report_must_list_the_same_items_from_the_app_process() {
        let names: Vec<String> = items().into_iter().filter(|item| item != "-").collect();
        let report = json!({
            "status": "captured", "process_id": 7, "window_class": "#32768",
            "ownership_verified": true, "menu_items": names, "capture_mode": "desktop-copy",
        });
        validate_report(&report, 7, "windows", &items(), [200, 300]).unwrap();
        assert!(validate_report(&report, 8, "windows", &items(), [200, 300]).is_err());
        assert!(validate_report(&report, 7, "windows", &items(), [20, 300]).is_err());
        let mut renamed = report.clone();
        renamed["menu_items"][0] = json!("&Open in Default App");
        assert!(validate_report(&renamed, 7, "windows", &items(), [200, 300]).is_err());
        let mut dialog = report.clone();
        dialog["window_class"] = json!("#32770");
        assert!(validate_report(&dialog, 7, "windows", &items(), [200, 300]).is_err());
        let mut printed = report.clone();
        printed["capture_mode"] = json!("print-window");
        validate_report(&printed, 7, "windows", &items(), [200, 300]).unwrap();
        let mut unknown = report.clone();
        unknown["capture_mode"] = json!("client-area");
        assert!(validate_report(&unknown, 7, "windows", &items(), [200, 300]).is_err());
    }

    #[test]
    fn an_unavailable_menu_reports_the_scene_and_helper_failure_without_opening_a_png() {
        let scene = "11-entry-context-menu";
        let reason = "screencapture exceeded ten seconds";
        let report = json!({"status":"unavailable","reason":reason});
        let message = menu_dimensions(scene, &report, Path::new(""))
            .unwrap_err()
            .to_string();
        assert!(
            message.contains(scene) && message.contains(reason),
            "{message}"
        );
        // A report alone never replaces the image.
        let captured = json!({"status":"captured"});
        let missing = menu_dimensions(scene, &captured, Path::new(""))
            .unwrap_err()
            .to_string();
        assert!(
            missing.contains(scene) && missing.contains("image"),
            "{missing}"
        );
    }

    #[test]
    fn a_macos_report_must_be_a_pop_up_menu_window() {
        let report = json!({
            "status": "captured", "process_id": 7, "capture_presentation": "menu",
            "window_layer": 101, "capture_api": "/usr/sbin/screencapture -x -R",
            "capture_region": [704, 279, 155, 305],
        });
        validate_report(&report, 7, "macos", &items(), [155, 305]).unwrap();
        validate_report(&report, 7, "macos", &items(), [310, 610]).unwrap();
        // The whole document window is not the menu.
        assert!(validate_report(&report, 7, "macos", &items(), [1280, 884]).is_err());
        let mut by_window = report.clone();
        by_window["capture_api"] = json!("/usr/sbin/screencapture -x -o -l");
        assert!(validate_report(&by_window, 7, "macos", &items(), [155, 305]).is_err());
        let mut window = report.clone();
        window["window_layer"] = json!(0);
        assert!(validate_report(&window, 7, "macos", &items(), [155, 305]).is_err());
        let mut sheet = report.clone();
        sheet["capture_presentation"] = json!("sheet");
        assert!(validate_report(&sheet, 7, "macos", &items(), [155, 305]).is_err());
        assert!(validate_report(&report, 7, "linux", &items(), [155, 305]).is_err());
    }
}
