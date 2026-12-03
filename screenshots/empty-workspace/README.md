# Empty archive workspace

The empty Inspector displays a document icon and one hint. Opening an archive shows Archive Info until an entry is selected. On macOS, AppKit presents both Open Archive and New Archive on the startup screen. They use the same commands as the File menu.

## macOS 26

- Start ArcForge without an archive. The Files pane, drop target, AppKit startup buttons, and empty Inspector are visible. [01 — Empty workspace](macos-26/01-empty-workspace.png)
- Click Open Archive. The system Open panel attaches to the archive window. [02 — Open panel](macos-26/02-open-panel.png)
- Press Escape, focus the workspace, then use Tab. AppKit draws the keyboard focus ring on the button. Space opens the panel. [03 — Keyboard focus](macos-26/03-keyboard-focus.png)
- Click New Archive or press Command-N. Both open the native creation sheet. Escape returns to the empty workspace. [05 — New Archive](macos-26/05-new-archive-sheet.png)
- Choose the fixture ZIP. The drop target and both startup buttons give way to the archive table, and the Inspector shows Archive Info. [04 — Archive Info](macos-26/04-archive-info.png)

The probe used macOS 26.7.2 (25G332) ARM64 in light appearance at 1×. The 1024 × 718 desktop captures include the real toolbar and part of the Dock. At this compact width the table's trailing columns are offscreen. Application code was `3197a89`. The hosted checkout `a4b1b5bc127f6fe98fc0a90ce81b20a089f959f8` added only the probe script and workflow. It ran `cargo build --locked --target aarch64-apple-darwin -p arcforge`, generated the fixture with `python3 scripts/generate_ui_fixture.py Startup.zip --images`, and verified that opening the fixture did not change it. [Hosted run](https://github.com/stokaro/arcforge/actions/runs/47099200866), [probe](https://github.com/stokaro/arcforge/blob/a4b1b5bc127f6fe98fc0a90ce81b20a089f959f8/scripts/check_macos_startup_create.swift), [input and Accessibility results](macos-26/appkit-startup-create.json)

The probe verified AppKit accessibility discovery, keyboard focus for Open Archive, and the New Archive button and shortcut. VoiceOver speech remains unverified.

## Ubuntu X11

The light 1280 × 800 client capture at 1× shows the workspace after closing the synthetic archive in the normal GUI scenario. Both Open and New Archive remain visible, and the Inspector shows only the empty-state hint. [01 — Empty workspace](ubuntu-x64/01-empty-workspace.png)

Ubuntu 24.04 x64 ran the production Glow backend with Xvfb X11, Openbox, Mesa software OpenGL, and a GTK portal. The clean merge checkout was `d0b612d34bd2703dbc4eb5e8a07b45a44e3adb84` with application head `accd132927cfba15877c91bda1fa1044f733304c`. The later Accessibility adjustment touches only the macOS adapter. The client frame excludes the window manager's title bar. [CI run](https://github.com/stokaro/arcforge/actions/runs/47085571137), [capture runner](../../scripts/run_linux_gui_capture.sh)

## Windows x64

The light 962 × 672 native-window capture at 96 DPI shows the workspace after closing the synthetic archive in the normal GUI scenario. The integrated title bar, command toolbar, Open and New Archive, and the empty Inspector hint are visible. [01 — Empty workspace](windows-x64/01-empty-workspace.png)

Windows Server 2025 x64 (build 26100.33828) ran the production Glow backend with the CI-only Mesa 26.3.1 software WGL driver. The clean merge checkout and application head match the Linux scene. The capture includes the actual window chrome and verified caption-button bounds. [Windows x64 CI job](https://github.com/stokaro/arcforge/actions/runs/47085571137/job/144180870074), [capture helper](../../scripts/capture_windows_workspace.ps1)
