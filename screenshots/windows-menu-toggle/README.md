# Second click on a Windows popup trigger

Use `windows-type-scale.yml` with `live_workspace=true`. The
[replay](../../scripts/check_windows_workspace_scale.ps1) opens Live display scale.zip
with Guide.txt. It finds View by UI Automation, clicks its center with real pointer
input, waits for a popup, clicks again, verifies the popup stays closed for 12
samples at 50 ms intervals, clicks once more and dismisses with Escape.

- [Before, 48a033a1](https://github.com/stokaro/arcforge/actions/runs/53285531364/job/165017929489) timed out waiting for the second click to close View at 100%.
- [After, 22a55c4d](https://github.com/stokaro/arcforge/actions/runs/53285967919/job/165019394530) passed all seven states, including the returns to 100%, 125%, 150%, narrow and Windows contrast. The later compact Files action change has separate egui coverage.

Windows Server 2025 Datacenter x64, 24H2 build 26100.34034, 1920 × 1080.
The PNGs contain the actual native frame and any extending popups. The pointer
remains on View, so its hover tooltip can appear after dismissal. The JSON
files retain only the source, environment, results and measurements from the two
replays. This Win32 menu loop does not run on Linux or macOS.

| Layout | First click | Second click |
| --- | --- | --- |
| Light, 150%, 1900 × 997 | ![Open](02-scaled-150-view-open.png) | ![Closed](02-scaled-150-view-closed.png) |
| Narrow, 100%, 780 × 563 and 706 × 563 | ![Open](06-narrow-view-open.png) | ![Closed](06-narrow-view-closed.png) |
| Contrast, 100%, 787 × 570 and 720 × 570 | ![Open](07-contrast-view-open.png) | ![Closed](07-contrast-view-closed.png) |
