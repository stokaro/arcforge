# Customize the desktop toolbar

These are captures of the actual ArcForge workspace and Settings window. Each desktop section records the build and scope of its replay.

## Windows 11 ARM64 and Windows Server 2025 x64

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47216327448)
used verified Windows packages from
`5a3b6b365af8184ee7182e9a671bf16663bcc7b6`. The hosted desktops ran Windows 11
build 26200 on ARM64 and Windows Server 2025 build 26100 on x64, at 96 DPI with
light appearance and software OpenGL. The frames include the real DWM captions.
The [replay source](https://github.com/stokaro/arcforge/blob/8d136b4661c6f147e696e0e3d414edc26179409b/scripts/check_windows_toolbar_settings.ps1)
uses a fresh portable home and an empty workspace. It sends system pointer and
keyboard events, checks which window owns focus, and reads the saved settings
after each change. The workflow logs restoration of the original input desktop.

| Scene and observed state | Windows 11 ARM64 | Windows Server 2025 x64 |
| --- | --- | --- |
| Fresh startup. Files and Open are visible and the disabled Add files and Extract labels fit. | [Startup](windows-11-arm64/01-default-toolbar.png) | [Startup](windows-server-2025-x64/01-default-toolbar.png) |
| Ctrl+, opens a separate Settings window. Click Toolbar to see the command list and reorder controls at 500 × 500 client pixels. | [Toolbar page](windows-11-arm64/02-toolbar-settings.png) | [Toolbar page](windows-server-2025-x64/02-toolbar-settings.png) |
| Select Open and click Move up. Clear Show beside Files and choose Text only. | [Custom Settings](windows-11-arm64/03-customized-settings.png) | [Custom Settings](windows-server-2025-x64/03-customized-settings.png) |
| Escape restores workspace focus. The strip starts with Open and omits the Files button. The Files pane stays open. | [Updated toolbar](windows-11-arm64/04-customized-live.png) | [Updated toolbar](windows-server-2025-x64/04-customized-live.png) |
| Close ArcForge, add an unrecognized command ID to its saved settings, and launch a new process. The visible toolbar retains the chosen order, hidden Files button, and text labels. | [Restart](windows-11-arm64/05-persisted-after-restart.png) | [Restart](windows-server-2025-x64/05-persisted-after-restart.png) |
| Reopen Toolbar Settings and set the client to its 360 × 300 minimum. Restore defaults remains visible below the scrolling list. | [Minimum size](windows-11-arm64/06-compact-settings.png) | [Minimum size](windows-server-2025-x64/06-compact-settings.png) |
| Click Restore defaults. The workspace returns to Automatic labels and the nine standard commands in default order. The unrecognized ID remains in settings for newer builds. | [Restored toolbar](windows-11-arm64/07-restored-toolbar.png) | [Restored toolbar](windows-server-2025-x64/07-restored-toolbar.png) |

The final replay restored defaults on the first click on both architectures.
Two earlier ARM64 replays did not observe a reset after the first click at
minimum size. [Earlier replay](https://github.com/stokaro/arcforge/actions/runs/47214959110)

The compact footer, mode labels, checkboxes, and disabled command labels are
legible. The Settings frame is 502 × 532 pixels including the caption at the
default size and 362 × 332 at the minimum. The workspace grew from 922 × 642
to 922 × 673 pixels after restart on both targets. The replay covers the
empty workspace at one display scale. Selection and previews are exercised
in the [desktop workspace gallery](../desktop-workspace/README.md).

UI Automation could locate controls in the workspace but reported zero
descendants for the ArcForge Settings window on both targets, despite the
visible Toolbar page. The Settings clicks use positions measured in the
composed frames. This establishes pointer interaction. Settings control
exposure and Narrator behavior remain open in [#41](https://github.com/stokaro/arcforge/issues/41).

[ARM64 replay results](windows-11-arm64/replay.json) ·
[x64 replay results](windows-server-2025-x64/replay.json)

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
needs native verification on Windows and full GNOME Shell.

## Plasma 6.3 on Wayland

Debian 13 ARM64 ran Plasma Shell 6.3.6 and KWin Wayland
`4:6.3.6-1+deb13u1` with Breeze light. It used the
[QPainter and Weston setup](../plasma-wayland/README.md#reproduction-boundaries)
at 1×. The five 1600 × 1000 PNGs preserve the composed outer desktop and
KWin decorations. ArcForge was a Wayland client with `DISPLAY` unset.

Start with an empty workspace and a fresh portable home. Build
[`b6a5b0c`](https://github.com/stokaro/arcforge/commit/b6a5b0ce6dcbbae1728bb980d16d3d26cc2e57d2)
with Rust 1.100.1 and `CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge`.
The final two settings captures use the
[clipboard-enabled build](../plasma-wayland/README.md#detached-preview-and-system-clipboard)
in the same session.

| Scene | Actual input and result |
| --- | --- |
| [01 · Default Settings](plasma-wayland/01-default.png) | View → Customize toolbar opens a separate 500 × 500 client. All nine commands and the three action buttons are visible. |
| [02 · Customized at the minimum](plasma-wayland/02-minimum-customized.png) | Drag the bottom-right KWin resize border until the client reaches 360 × 300. Select Open and click Move up. Clear Show beside Files and choose Text only. The footer stays visible and the saved settings put Open first. |
| [03 · After restart](plasma-wayland/03-restarted.png) | Close Settings with Escape, close ArcForge through KWin and launch a new process with the same portable home and `outline-demo.zip`. The workspace shows the text toolbar with Open first. The Files button is hidden and the Files pane stays open. |
| [04 · Scroll at the minimum](plasma-wayland/04-minimum-scrolled.png) | Reopen Toolbar Settings, shrink it to 360 × 300 and scroll the list with the wheel. The list moves under the stationary action row. |
| [05 · Restored defaults](plasma-wayland/05-restored.png) | Click Restore defaults while scrolled. The app saves Automatic labels and all nine visible commands in default order. The workspace shows the Files button first and retains the selected archive row. |

## macOS

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47465059481/job/145499675356)
used the unchanged [release package](https://github.com/stokaro/arcforge/actions/runs/47454346159/artifacts/15904937330)
from source `0afbfb12ec3cdc7bbc573e77acbd1ff152655fd4`. Its
[build record](macos/BUILD-INFO.json) confirms a clean ARM64 source tree.
The hosted macOS 26.7.2 session (build 25G332) used a 1600 × 1200 display
at 1× and the light appearance. The original, unscaled 1280 × 800 PNGs
contain the composed application window, title bar, and AppKit palette.
See the [display report](macos/display.json) and
[Apple's AppKit toolbar guide](https://developer.apple.com/documentation/appkit/integrating-a-toolbar-and-touch-bar-into-your-app).

| Scene | Actual input and result |
| --- | --- |
| [01 · Default](macos/01-default.png) | Search is present and the native View menu marks [Icons Only](macos/01-default-mode.json). |
| [02 · Customize](macos/02-palette.png) | View > Customize Toolbar opens the AppKit palette. The [accessibility tree](macos/02-palette.json) exposes the sheet, Show pop-up, and draggable default set. |
| [03 · Customized](macos/03-customized.png) | Drag Search out of the toolbar, choose Text Only from Show, and click Done. View marks [Text Only](macos/03-customized-mode.json). |
| [04 · Relaunched](macos/04-restarted.png) | Quit normally and relaunch with the same settings. The visible toolbar has no Search field and View still marks [Text Only](macos/04-restarted-mode.json). |
| [05 · Reset palette](macos/05-reset-palette.png) | Open Customize Toolbar again and drag the default set into the toolbar. Set Show to Icon Only. |
| [06 · Reset](macos/06-restored.png) | Click Done. Search returns and View marks [Icons Only](macos/06-restored-mode.json). |
| [07 · Relaunched after reset](macos/07-reset-relaunched.png) | A third process starts with Search and the native [Icons Only](macos/07-reset-relaunched-mode.json) mark. |

The [Swift driver](macos/replay.swift) uses real Quartz input and AppKit
accessibility from an isolated GitHub-hosted desktop. Prepare
`workspace-demo.zip` with `scripts/generate_ui_fixture.py --images`, then pass
the packaged `arcforge` executable, the fixture path, and the empty output
directory to the compiled driver. The
[workflow](https://github.com/stokaro/arcforge/blob/4521a3d1a02b181e852db6de28f9649ea12b337b/.github/workflows/macos-toolbar-autosave-149.yml)
shows package verification, the display setup, and the exact command.
The startup archive remained byte-for-byte unchanged. These scenes verify
native customization and relaunch at 1× for [#149](https://github.com/stokaro/arcforge/issues/149)
and [#474](https://github.com/stokaro/arcforge/issues/474). The separate
[toolbar visibility replay](../toolbar-visibility/README.md) covers hiding
and restoring the entire toolbar from View.

## Relaunch and workspace Settings on the desktop parity package

The clean packaged ARM64 checkout `34d194ba02156b473b0352a270383fc1ab89eacd`
ran on hosted macOS 26.7.2 (25G332). The 1× run used a 1600 × 1200 display
and Light. The Dark run used a separate virtual Retina display at a measured
2×. The workspace was 1280 × 800 points. Its original composed screenshots
measure 1280 × 800 or 2560 × 1600 pixels. The Settings captures include the
native panel and its attached sheet.

1. Open the generated `workspace-demo.zip` with images. Turn on **Folders First**
   from View. In the native customization palette, remove Search and select
   **Text Only**. Quit and reopen the same archive with the same profile.
2. Check that View still marks **Folders First** and **Text Only**, and Search is
   absent. Drag the default set back and select **Icons Only**. Quit and reopen.
   Search and **Icons Only** return, and **Folders First** stays selected.
3. Press Command-comma and choose **Reset Workspace Settings**. Escape dismisses
   the sheet and retains the saved choice. Confirm a second time. Escape leaves
   Settings and returns keyboard focus to the unchanged archive. View clears the
   **Folders First** mark, and the portable profile retains its unrecognized key.

| Appearance | Customized after relaunch | Defaults after relaunch | Native Reset | Restored workspace | Evidence |
| --- | --- | --- | --- | --- | --- |
| Light, 1× | [PNG](macos-delivery/1x-light/04-restarted.png) | [PNG](macos-delivery/1x-light/07-reset-relaunched.png) | [PNG](macos-delivery/1x-light/09-reset-sheet.png) | [PNG](macos-delivery/1x-light/10-reset-restored-workspace.png) | [Replay](macos-delivery/1x-light/replay.json) · [Build](macos-delivery/1x-light/BUILD-INFO.json) · [Display](macos-delivery/1x-light/display.json) |
| Dark, 2× | [PNG](macos-delivery/2x-dark/04-restarted.png) | [PNG](macos-delivery/2x-dark/07-reset-relaunched.png) | [PNG](macos-delivery/2x-dark/09-reset-sheet.png) | [PNG](macos-delivery/2x-dark/10-reset-restored-workspace.png) | [Replay](macos-delivery/2x-dark/replay.json) · [Build](macos-delivery/2x-dark/BUILD-INFO.json) · [Display](macos-delivery/2x-dark/display.json) |

The 2× functional replay also exposed a visual defect on this checkout.
With Dark selected in ArcForge, a median sRGB luma sample was 0.28 in the
archive workspace, 1.00 in [Settings](macos-delivery/2x-dark/08-native-settings.png),
and 0.96 in the Reset sheet. In Light, all three surfaces were in the range
0.96–1.00. The same sampler classified all three Light surfaces and the Dark
workspace correctly and rejected the Dark Settings surfaces.
[Light color samples](macos-delivery/1x-light/appearance.json) ·
[Dark color samples](macos-delivery/2x-dark/appearance.json)
[Replay and workflow](https://github.com/stokaro/arcforge/actions/runs/48027933905)

### Settings and Reset follow the archive window

A clean macOS 26.7.2 ARM64 package at `67cb3452` repeated the Settings path
on a hosted 2× display. Its application sources, dependency inputs, and
packaging code match the change at `4eaf222c`. Open the archive in Dark,
press Command-comma, then choose **Reset Workspace Settings**. Both the
Settings panel and the Reset sheet now follow the archive's appearance.
The median sRGB luma was 0.16 in Settings and 0.10 in the sheet. Cancel keeps
the preference. After confirming Reset, the archive and reopened Settings
both follow the runner's light system appearance. The ZIP remains byte-identical.

[Dark Settings](macos-delivery/2x-appearance-fixed/08-native-settings.png) ·
[Dark Reset sheet](macos-delivery/2x-appearance-fixed/09-reset-sheet.png) ·
[Settings after Reset](macos-delivery/2x-appearance-fixed/11-settings-after-reset.png) ·
[Replay](macos-delivery/2x-appearance-fixed/replay.json) ·
[Build](macos-delivery/2x-appearance-fixed/BUILD-INFO.json) ·
[Display](macos-delivery/2x-appearance-fixed/display.json) ·
[Native run](https://github.com/stokaro/arcforge/actions/runs/48032399631)
