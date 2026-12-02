# Customize the desktop toolbar

These are full native window captures from the ArcForge desktop at implementation commit `4de4fe2168a22c3c0bc4acb54624075c5e52d0d2`. The five changed production files were checked against this commit after the capture. The other changes since the streamed build are tests and documentation.

## Linux X11

Debian 12 x86-64, Openbox 3.6.1, Xvfb 1600 × 1000, 1× display and app scale, light appearance, Mesa software OpenGL, Rust 1.100.1, eframe 0.37. The test starts with an empty workspace and an isolated `ARCFORGE_PORTABLE_HOME`. It needs no personal archives or preferences. The session did not have a settings portal. GNOME and KDE Plasma appearances remain unverified.

Build with `cargo build --locked -p arcforge` and run `target/debug/arcforge` in the X11 session. Open Settings with Ctrl+, then select Toolbar. Choose Open and Move up, clear Show beside Files, and select Text only. Close Settings with Escape, close ArcForge through the window manager, and run it again with the same portable home. Reopen Settings and click Restore defaults. This run used `xdotool` to deliver the keyboard and pointer events and ImageMagick `import -window <xid> -frame` to capture the real windows. The saved JSON was checked after the custom choice and the reset.

| Image | Observed state | Dimensions | SHA-256 |
| --- | --- | --- | --- |
| [Custom Settings](linux-x11/01-custom-settings.png) | Open first, Files hidden, Text only selected. | 502 × 525 | `4854eb6a752893ea80456ec0748fdaaadf891cc8728c8ee48bed302946a9ceec` |
| [Workspace after restart](linux-x11/02-restarted-workspace.png) | The text toolbar starts with Open and omits the Files button. The Files pane is still reachable and visible. | 1282 × 825 | `16e5dae9ab54010004d125214b2605dd12a4da44bb80ad290884c0c2a5d4ccc6` |
| [Restore defaults](linux-x11/03-restored-defaults.png) | Automatic is selected, Files is first, and all commands are shown. | 502 × 525 | `29b0d362d72b347df2a820b9db9f6c68f6b76c105d1d202f3f82f844a2112ba4` |

## Other desktops

The Windows x64 all-targets Clippy check and macOS ARM64 `cargo xtask check` passed at the implementation commit. The tests drive the Settings controls, read the saved configuration into a new workspace, render its toolbar, and exercise reset and closing search when Search is hidden. Native Windows Settings and native macOS customization captures remain open in [#149](https://github.com/stokaro/arcforge/issues/149). The [desktop workspace gallery](../desktop-workspace/README.md) records the existing Windows and macOS controls separately.
