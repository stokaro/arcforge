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

## Mutter 46 on Wayland

Ubuntu 24.04 x64 with nested Mutter `46.2-1ubuntu0.24.04.18`, a 1440 × 900
Wayland output at 1×, and an outer 1600 × 1000 Xvfb screen. The original
composed frames include the window decorations. ArcForge uses light appearance
and no archive. The fresh portable home contains no personal files or settings.
The executable comes from the checked Linux x64 package built at
`2c3b6b0bd7e595735983fb8837d63929f2ec91a6`. [Source workflow](https://github.com/stokaro/arcforge/actions/runs/46908925223)

| Scene | Actual input and result |
| --- | --- |
| [Startup toolbar Settings](mutter-wayland/01-default-height-before.png) | Click View → Customize toolbar on the empty workspace. Mutter configures a 500 × 500 toplevel. The reorder and restore controls are clipped at its lower edge. |
| [Customized after restart](mutter-wayland/02-restarted-before.png) | Maximize Settings to reach the action row. Select Open and Move up, clear Show beside Files, and select Text only. Close Settings with Escape and restart ArcForge. The new process opens with Open first and the Files button hidden. |
| [Defaults restored](mutter-wayland/03-restored-before.png) | Open Toolbar Settings again, maximize and click Restore defaults. The default order, all nine visible commands and Automatic labels are saved. The Files pane stays open. |
| [Minimum size before the fix](mutter-wayland/04-minimum-height-before.png) | Drag the lower-right corner from `(548, 547)` toward `(316, 239)`. Mutter clamps the toplevel to 368 × 332, including decorations, leaving a 360 × 300 client. The action row is below the visible list. |

The after scenes use source `84aa7c3d0f920ba62fa1d3d35deee3b466512bdd`,
built on Ubuntu 24.04 x64 with Rust 1.100.1 and
`CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge` outside GitHub CI.

| Scene | Actual input and result |
| --- | --- |
| [Default size after the fix](mutter-wayland/05-default-height-after.png) | The same View command opens Settings at its default size with all three action buttons visible. |
| [Customized at minimum size](mutter-wayland/06-minimum-custom-after.png) | Repeat the resize. Pick Open and use Move up, Move down and Move up again. The saved first command changes to Open, Files and Open in that order. Clear Show beside Files and choose Text only. |
| [Customized after restart](mutter-wayland/07-restarted-after.png) | Close Settings with Escape, close ArcForge through Mutter and start a different process with the same portable home. Its toolbar opens with Open first, Files hidden and text labels. |
| [Scrolled at minimum size](mutter-wayland/08-minimum-scrolled-after.png) | Reopen Toolbar Settings and shrink it again. Drag the command-list scrollbar to its bottom. The last rows scroll into view and the footer stays visible. |
| [Defaults restored at minimum size](mutter-wayland/09-minimum-restored-after.png) | Click Restore defaults while the list is scrolled. The preferences contain Automatic labels and all nine commands visible in default order. |

XTEST input targeted the nested Mutter window. ArcForge had no X11 display
and the client recorded the Wayland Settings toplevel. This environment ran
Mutter without GNOME Shell. The minimum-size test covers reorder, hide,
labels, restart and restore at 360 × 300 points. The fixed viewport still
needs native verification on Windows, full GNOME Shell and KDE Plasma.

## Other desktops

The Windows x64 all-targets Clippy check and macOS ARM64 `cargo xtask check` passed at the implementation commit. The tests drive the Settings controls, read the saved configuration into a new workspace, render its toolbar, and exercise reset and closing search when Search is hidden. Native Windows Settings and native macOS customization captures remain open in [#149](https://github.com/stokaro/arcforge/issues/149). The [desktop workspace gallery](../desktop-workspace/README.md) records the existing Windows and macOS controls separately.
