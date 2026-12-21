//! Capture the composited Windows workspace once the application's frame is ready.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde_json::{Value, json};

use super::{Result, file_sha256, logged_command, native_png_dimensions, read_json};

pub(super) fn windows_scene(scene: &str) -> bool {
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
                | "95-split-zip-info"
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

fn capture_checked(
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
