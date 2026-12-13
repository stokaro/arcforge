# Settings written by a newer ArcForge

The synthetic profile has `schema_version` 99 and selects the light
appearance. The main window opens a synthetic ZIP and shows the notice in
its status bar. Settings > General keeps the notice available after the
status message expires. The replay compares the exact settings file with
the original after quitting.

## macOS ARM64

- [Status notice after opening the ZIP](macos-arm64/01-status-notice.png)
- [Notice on the General page](macos-arm64/02-settings-notice.png)

The packaged full edition ran on macOS 26.7.3 in light appearance. The
hosted display was 1024 × 768 points at 1×. The isolated window captures
include AppKit chrome and have transparent corners. The archive window
was 1024 × 674 pixels and Settings was 800 × 540 pixels. The package was
built from `9d884073`, which contains `d8b6af90` and the corrected observer.
The observer read the status notice through Accessibility and verified
the General notice in the captured pixels. The settings file matched
its original bytes after quit.
[macOS run and original evidence](https://github.com/stokaro/arcforge/actions/runs/49072178844/artifacts/16658956071).

## Windows x64

- [Status notice after opening the ZIP](windows-x64/01-status-notice.png)
- [Notice on the General page](windows-x64/02-settings-notice.png)

Windows Server 2025 used a 96 DPI hosted desktop in light appearance. The
main window was 962 × 621 pixels and the Settings window was 755 × 538
pixels, both with Win32 chrome. The application was built from `0afd07bd`,
which adds only the capture workflow to `b95f7ed3`. The observer found the
message in both windows and reported the exact settings bytes unchanged.
[Windows run and original evidence](https://github.com/stokaro/arcforge/actions/runs/49070384971/artifacts/16658176757).

## Linux x64

- [Status notice after opening the ZIP](linux-x64/01-status-notice.png)
- [Notice on the General page](linux-x64/02-settings-notice.png)

Ubuntu 24.04 used an isolated 1600 × 1000 X11 desktop at 1× with Openbox
window frames and light appearance. The application was built from
`f3ac5b96`, which contains `d8b6af90` and the capture workflow.
The observer found the message in both windows and reported the exact
settings bytes unchanged.
[Linux run and original evidence](https://github.com/stokaro/arcforge/actions/runs/49070978952/artifacts/16658445967).

Set `ARCFORGE_CAPTURE_FUTURE_SETTINGS=1` when using the Settings and Activity
capture scripts in a [native capture session](../../docs/native-captures.md).
