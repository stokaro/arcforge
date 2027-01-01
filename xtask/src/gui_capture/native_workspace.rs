//! Capture the visible Windows or X11 workspace once the application's frame is ready.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde_json::{Value, json};

use super::{Result, file_sha256, logged_command, native_png_dimensions, read_json};

pub(super) fn windows_scene(scene: &str) -> bool {
    // The full Windows replay can afford an additional process per
    // scene. GUI capture has already kept any owned sheet for this scene.
    if std::env::var("ARCFORGE_CAPTURE_ALL_WINDOWS").as_deref() == Ok("1") {
        return cfg!(windows);
    }
    cfg!(windows)
        && matches!(
            scene,
            "00-fresh-start"
                | "01-text-preview"
                | "159-filtered-workspace"
                | "02-image-preview"
                | "03-empty-window"
                | "41-dark-staged-changes"
                | "61-compact-toolbar"
                | "62-zoomed-workspace"
                | "63-restored-workspace"
                // The integrated caption band is transparent in the client
                // image; the composited window shows the caption DWM draws.
                | "65-scanned-archive-info"
                | "70-rar-entry-details"
                | "71-rar-archive-info"
                | "132-compound-stream"
                | "133-installer-file"
                | "134-installer-media"
                | "135-resource-bitmap"
                | "136-nsis-file"
                | "137-inno-file"
                | "138-apple-archive-file"
                | "139-apple-package-file"
                | "140-uefi-section"
                | "141-hex-address-range"
                | "142-gpt-partition"
                | "143-qcow-inside"
                | "144-dmg-inside"
                | "145-exfat-file"
                | "146-ntfs-file"
                | "147-ext4-file"
                | "148-squash-file"
                | "149-cram-file"
                | "150-wim-image"
                | "160-apfs-snapshots"
                | "161-mac-binhex"
                | "95-split-zip-info"
                | super::previews::PICTURE_SCENE
                | super::previews::PDF_SCENE
                // The title names the archive inside another and its chain.
                | "116-nested-archive"
                | "130-nested-child-staged"
                | "131-nested-parent-saved"
        )
}

pub(super) fn capture(
    root: &Path,
    directory: &Path,
    scene: &str,
    pid: u32,
    observed: &Value,
) -> Value {
    capture_checked(root, directory, scene, pid, observed)
        .unwrap_or_else(|error| json!({"status": "unavailable", "reason": error.to_string()}))
}

pub(super) fn capture_checked(
    root: &Path,
    directory: &Path,
    scene: &str,
    pid: u32,
    observed: &Value,
) -> Result<Value> {
    let title = observed["window_title"]
        .as_str()
        .filter(|title| !title.is_empty())
        .ok_or("the workspace title is missing")?;
    let integrated = observed["integrated_title_bar"] == true;
    let helper = "scripts/capture_windows_workspace.ps1";
    let stem = format!("{scene}-native-window");
    let png = directory.join(format!("{stem}.png"));
    let mut command = Command::new("pwsh");
    command
        .current_dir(root)
        .args(["-NoProfile", "-NonInteractive", "-File"])
        .arg(root.join(helper))
        .arg("-AppProcessId")
        .arg(pid.to_string())
        .arg("-Title")
        .arg(title)
        .arg("-Output")
        .arg(&png);
    if integrated {
        command.arg("-IntegratedTitleBar");
    }
    logged_command(&mut command, directory, &stem, Duration::from_secs(25))?;
    let mut report = read_json(&directory.join(format!("{stem}.stdout.log")))?;
    if report["status"] != "captured"
        || report["capture_kind"] != "native-window"
        || report["native_window_chrome"] != true
        || report["app_process_id"] != pid
        || report["window_title"] != title
        || report["ownership_verified"] != true
        || report["integrated_title_bar"] != integrated
        || report["native_caption_bounds_verified"] != true
        || report["native_caption_hit_tests"]
            .as_array()
            .is_none_or(|hits| hits.len() != 3)
        || report["native_menu_present"] != !integrated
        || report["pixel_dimensions"] != json!(native_png_dimensions(&png, false)?)
    {
        return Err("the Windows workspace observer did not verify the composited window".into());
    }
    report["png"] = json!(format!("{stem}.png"));
    report["sha256"] = json!(file_sha256(&png)?);
    report["helper"] = json!(helper);
    report["helper_sha256"] = json!(file_sha256(&root.join(helper))?);
    Ok(report)
}

pub(super) fn linux_scene(scene: &str) -> bool {
    cfg!(target_os = "linux")
        && matches!(
            scene,
            "01-text-preview"
                | "159-filtered-workspace"
                | "61-compact-toolbar"
                | "62-zoomed-workspace"
                | "63-restored-workspace"
                | "41-dark-staged-changes"
                | super::previews::PICTURE_SCENE
                | super::previews::PDF_SCENE
        )
        && isolated_x11()
}

/// Whether the capture runs on the private X11 desktop of its script.
pub(super) fn isolated_x11() -> bool {
    std::env::var("ARCFORGE_CAPTURE_ISOLATED_X11").as_deref() == Ok("1")
}

pub(super) fn capture_linux(
    root: &Path,
    directory: &Path,
    scene: &str,
    pid: u32,
    client: &Value,
    window: &mut Option<u64>,
) -> Result<Value> {
    let title = client["window_title"]
        .as_str()
        .ok_or("missing Linux workspace title")?;
    let helper = "scripts/capture_linux_dialog.py";
    let stem = format!("{scene}-native-window");
    let png = directory.join(format!("{stem}.png"));
    let mut command = Command::new("/usr/bin/python3");
    command
        .current_dir(root)
        .arg(root.join(helper))
        .arg("--app-pid")
        .arg(pid.to_string())
        .args(["--title", title, "--kind", "workspace", "--output"])
        .arg(&png);
    logged_command(&mut command, directory, &stem, Duration::from_secs(25))?;
    let mut report = read_json(&directory.join(format!("{stem}.stdout.log")))?;
    verify_linux(
        &report,
        pid,
        client,
        native_png_dimensions(&png, false)?,
        window,
    )?;
    report["png"] = json!(format!("{stem}.png"));
    report["sha256"] = json!(file_sha256(&png)?);
    report["helper"] = json!(helper);
    report["helper_sha256"] = json!(file_sha256(&root.join(helper))?);
    Ok(report)
}

pub(super) fn verify_linux(
    report: &Value,
    pid: u32,
    client: &Value,
    dimensions: [u32; 2],
    window: &mut Option<u64>,
) -> Result<()> {
    let id = report["window_id"]
        .as_u64()
        .filter(|id| *id != 0)
        .ok_or("missing X11 workspace ID")?;
    let frame = report["frame_window_id"]
        .as_u64()
        .filter(|id| *id != 0)
        .ok_or("missing X11 frame ID")?;
    let [left, right, top, bottom]: [u32; 4] =
        serde_json::from_value(report["frame_extents"].clone())?;
    let [width, height]: [u32; 2] = serde_json::from_value(client["pixel_dimensions"].clone())?;
    let bounds = &report["bounds"];
    let inner = &report["client_bounds"];
    let origin = |axis: &str, inset: u32| {
        bounds[axis]
            .as_u64()
            .and_then(|v| v.checked_add(u64::from(inset)))
            .is_some_and(|v| inner[axis] == v)
    };
    let outer_width = width.checked_add(left).and_then(|v| v.checked_add(right));
    let outer_height = height.checked_add(top).and_then(|v| v.checked_add(bottom));
    if report["status"] != "captured"
        || report["capture_kind"] != "native-window"
        || report["window_role"] != "workspace"
        || report["native_window_chrome"] != true
        || report["decorations"] != "window-manager"
        || report["app_process_id"] != pid
        || report["window_title"] != client["window_title"]
        || report["ownership_verified"] != true
        || frame == id
        || window.is_some_and(|previous| previous != id)
        || top == 0
        || !origin("x", left)
        || !origin("y", top)
        || inner["width"] != width
        || inner["height"] != height
        || bounds["width"] != dimensions[0]
        || bounds["height"] != dimensions[1]
        || outer_width != Some(dimensions[0])
        || outer_height != Some(dimensions[1])
        || report["pixel_dimensions"] != json!(dimensions)
    {
        return Err(
            "the X11 workspace did not match the application window and its complete frame".into(),
        );
    }
    *window = Some(id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x11_requires_the_same_window_with_all_its_decorations() {
        let client = json!({
            "window_title": "Notes.zip — ArcForge",
            "pixel_dimensions": [900, 800],
        });
        let frame = json!({
            "app_process_id": 42, "window_title": client["window_title"],
            "window_role": "workspace", "capture_kind": "native-window", "status": "captured",
            "native_window_chrome": true, "ownership_verified": true,
            "window_id": 21, "frame_window_id": 22, "decorations": "window-manager",
            "bounds": {"x": 100, "y": 120, "width": 902, "height": 825},
            "client_bounds": {"x": 101, "y": 140, "width": 900, "height": 800},
            "frame_extents": [1, 1, 20, 5], "pixel_dimensions": [902, 825],
        });
        let mut window = None;
        let mut verify =
            |report: &Value| verify_linux(report, 42, &client, [902, 825], &mut window);
        verify(&frame).unwrap();
        for (field, wrong) in [
            ("app_process_id", json!(99)),
            ("window_title", json!("Other.zip — ArcForge")),
            ("ownership_verified", json!(false)),
            ("window_id", json!(23)),
            ("frame_window_id", json!(21)),
            ("native_window_chrome", json!(false)),
            ("frame_extents", json!([1, 1, 5, 20])),
            ("frame_extents", json!([2, 0, 20, 5])),
            (
                "client_bounds",
                json!({"x": 101, "y": 141, "width": 900, "height": 800}),
            ),
            (
                "client_bounds",
                json!({"x": 101, "y": 140, "width": 900, "height": 799}),
            ),
            (
                "bounds",
                json!({"x": 100, "y": 120, "width": 901, "height": 825}),
            ),
            ("frame_extents", json!([1, 1, 20, 4])),
            ("frame_extents", json!([1, 1, 0, 25])),
            ("frame_extents", json!([1, 1, u64::MAX, 5])),
            ("pixel_dimensions", json!([900, 800])),
        ] {
            let mut changed = frame.clone();
            changed[field] = wrong;
            assert!(verify(&changed).is_err(), "{field}");
        }
        verify(&frame).unwrap();
        assert_eq!(window, Some(21));
    }
}
