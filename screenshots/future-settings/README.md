# Settings written by a newer ArcForge

The synthetic profile has `schema_version` 99 and selects the light
appearance. The main window opens a synthetic ZIP and shows the notice in
its status bar. Settings > General keeps the notice available after the
status message expires. The replay compares the exact settings file with
the original after quitting.

## Windows x64

- [Status notice after opening the ZIP](windows-x64/01-status-notice.png)
- [Notice on the General page](windows-x64/02-settings-notice.png)

Windows Server 2025 used a 96 DPI hosted desktop in light appearance. The
main window was 962 × 621 pixels and the Settings window was 755 × 538
pixels, both with Win32 chrome. The application was built from `0afd07bd`,
which adds only the capture workflow to `b95f7ed3`. The observer found the
message in both windows and reported the exact settings bytes unchanged.
[Windows run and original evidence](https://github.com/stokaro/arcforge/actions/runs/49070384971/artifacts/16658176757).

Set `ARCFORGE_CAPTURE_FUTURE_SETTINGS=1` when using the Settings and Activity
capture scripts in a [native capture session](../../docs/native-captures.md).
The macOS and Linux pictures are pending native verification.
