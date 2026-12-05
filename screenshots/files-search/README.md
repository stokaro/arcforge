# Search in the Files pane

Open the synthetic `FilesDemo.zip` with Files hidden in portable settings.
Use archive search to enter `g`, which leaves `Guide.txt` visible. Press
**Option+Command+F** on macOS or **Ctrl+Shift+F** on Windows and Linux, then
type `needle`. Files opens and takes the input. `Guide.txt` remains visible,
and the archive's search field still shows `g`.

The application was built in debug mode with the pinned Rust toolchain from
product source `3a00241174b9c488c96c650133480cf136622504`. The native runners
built with `cargo build --locked --target "$TARGET" -p arcforge`. All frames
show light appearance at 100% app zoom and include window controls.

| Desktop session | Initial workspace | Files search focused |
| --- | --- | --- |
| macOS 26.7.2 ARM64, build 25G332, 900 × 660 px at 1× | [01](macos-26-arm64/01-hidden.png) | [02](macos-26-arm64/02-focused.png) |
| Windows Server 2025 x64, build 26100, 902 × 601 px | [01](windows-server-2025-x64/01-hidden.png) | [02](windows-server-2025-x64/02-focused.png) |
| Ubuntu 24.04.5 ARM64, GNOME Shell 46.0 and Mutter 46.2, 1600 × 1000 px outer display | [01](gnome-wayland-arm64/01-hidden.png) | [02](gnome-wayland-arm64/02-focused.png) |

[AppKit input replay](https://github.com/stokaro/arcforge/actions/runs/47539099303/job/145733086041)
used Quartz keyboard events, checked the focused AppKit search field and its
value through Accessibility, and captured the composed window.

[Windows input replay](https://github.com/stokaro/arcforge/actions/runs/47538275463/job/145730528551)
verified the focused value through UI Automation and captured the composed DWM
frame. The compact window requires horizontal scrolling for the final column.

[GNOME input replay](https://github.com/stokaro/arcforge/actions/runs/47538275463/job/145730528388)
sent keyboard events to nested Mutter through XTEST and read the Wayland
application's focused field through AT-SPI. The originals show the 1440 × 900
nested desktop inside its 1600 × 1000 X11 test display.

[AppKit observation](macos-26-arm64/replay.json) ·
[Windows observation](windows-server-2025-x64/replay.json) ·
[GNOME observation](gnome-wayland-arm64/replay.json)

The fixture contains two stored entries, `Guide.txt` with the line
`ArcForge guide.` and `Notes.txt` with the line `ArcForge notes.`.
