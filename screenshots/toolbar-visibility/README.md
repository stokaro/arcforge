# Hide and show the desktop toolbar

[Issue #334](https://github.com/stokaro/arcforge/issues/334) tracks desktop parity.
These captures exercise the command strip visibility choice in View. The
application menu provides both actions, including when no archive is open.
The search row works independently of the strip.

## Linux X11

These unaltered 1280 × 900 screenshots include the application window and
Openbox 3.6.1 decorations. The 1060 × 756 client area was rendered on Debian
12.15 x86-64, light appearance, Xvfb at 96 DPI, and Mesa software OpenGL.
The desktop application was built from
[`c8f69d8`](https://github.com/stokaro/arcforge/commit/c8f69d8e4b6aaddddc31ab443266b044b42e42d2)
with Rust 1.100.1 and `CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge`.
The [replay report](linux-x64/replay.json) records the display and source.

Start with a fresh `ARCFORGE_PORTABLE_HOME` and launch ArcForge with no
arguments. Open View with Alt+V and click Hide toolbar. Use Alt+V again to
check the Show toolbar item. Dismiss the menu and quit normally. Create
`toolbar-demo.zip` with two Stored entries, `marker.txt` with the text
`ArcForge synthetic search marker.\n` and `other-file.txt` with the text
`ArcForge synthetic secondary entry.\n`. Reopen with this archive and the same
profile. Press Ctrl+F and enter `marker`, then choose View > Show toolbar.
The replay drove the desktop through XTEST and checked button text and visible
rows in composed frames, the saved visibility key, and the original ZIP bytes.

| Scene | Outcome |
| --- | --- |
| [01 · Visible at startup](linux-x64/01-visible-at-startup.png) | File, Edit, View, Go, and Help appear above the command strip. Open, Add files, and Extract fit. |
| [02 · Hidden at startup](linux-x64/02-hidden-at-startup.png) | The command strip gives its height to the workspace. Both side panes and the empty-workspace actions stay available. |
| [03 · Restore command](linux-x64/03-show-toolbar-menu.png) | Alt+V reveals Show toolbar in the application menu. |
| [04 · Hidden after restart](linux-x64/04-hidden-after-restart.png) | The command strip stays hidden when the next process opens an archive. Both entries and Archive info are visible. |
| [05 · Search with the strip hidden](linux-x64/05-search-with-toolbar-hidden.png) | Ctrl+F opens the search row. Typing `marker` leaves only `marker.txt` in the archive list. |
| [06 · Restored with search](linux-x64/06-restored-with-search.png) | Show toolbar restores the commands and preserves the query and filtered result. |

With the GTK companion next to ArcForge, Ctrl+O also displayed an Open archive
window with the workspace as its X11 transient parent. Escape restored focus
and left the command strip hidden. The capture taken at map time preceded the
picker's first painted frame, so the picker observation is recorded in the
replay report only.

## Plasma Wayland

The [Linux ARM64 bundle](https://github.com/stokaro/arcforge/actions/runs/47157320129/artifacts/15752806968)
at `e473964` hid the command strip, remembered the setting across a clean
restart, and preserved the search query when restoring the strip. After
pressing Alt+V and clicking **Show toolbar**, the next letter reached the
workspace but did not change the query. The [baseline frame after typing
x](plasma-wayland/00-baseline-search-lost-focus.png) still shows `marker`
and its one result.

The fixed binary at `9e260125526a6ef6ea29b80c5adedf0e6d066198` was built
with Rust 1.100.1 and `CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge`.
The original 1600 × 1000 desktop frames include the 1280 × 780 client and
KWin window chrome. Debian 13.8 ARM64 ran Plasma and KWin 6.3.6 at 1×,
with Breeze light and Weston 14.0.2 as the outer compositor. See the
[replay report](plasma-wayland/replay.json) and
[package versions](plasma-wayland/versions.txt).

Start empty with fresh portable settings. Press Alt+V and click **Hide
toolbar**. Close the window using its KWin caption button. Start a new
process with the same profile and a Stored ZIP named `toolbar-demo.zip`.
It contains `marker.txt` and `other-file.txt`, with the text
`ArcForge toolbar fixture: <entry name>\n` in each entry. Press Ctrl+F
and type `marker`. Press Alt+V, click **Show toolbar**, then type `x`
without clicking in Search. The replay used XTEST keyboard and mouse events
through the nested compositor and checked the visible rows, saved setting,
clean process exits, and original archive bytes.

| Scene | Observed result |
| --- | --- |
| [Visible at empty startup](plasma-wayland/01-visible-at-startup.png) | The application menu, command strip, drop target, and both side panes are visible. |
| [Hidden at empty startup](plasma-wayland/03-hidden-at-startup.png) | The application menu and empty-workspace actions remain available. |
| [Hidden after restart](plasma-wayland/04-hidden-after-restart.png) | The second process reads the saved setting. Both entries appear in the archive. |
| [Search while hidden](plasma-wayland/05-search-with-toolbar-hidden.png) | Ctrl+F opens Search and `marker` filters the list to one row. |
| [Restored with search](plasma-wayland/07-restored-with-search.png) | The toolbar returns. The query and the matching entry stay visible. |
| [Typing after the menu closes](plasma-wayland/08-search-focus-restored.png) | The next letter changes the query to `markerx` and the table shows **No matching entries**. |

Nondefault display scales remain unverified for this scenario.

## GNOME Shell Wayland

The same toolbar and Search sequence ran on Ubuntu 24.04.5 ARM64, GNOME
Shell 46.0 and Mutter 46.2 in a nested 1440 × 900 Wayland session. The
original 1600 × 1000 desktop frames include the 1280 × 780 client and
window chrome at 1×. Both runs use light appearance. See the [package
versions](gnome-wayland/versions.txt) and [comparison report](gnome-wayland/replay.json).

Use the same [fixture and steps](#plasma-wayland) as in Plasma. In GNOME,
close each application window with Alt+F4. The control used the checked
Linux ARM64 bundle at `e473964`. The fixed `9e26012` binary was built on
Ubuntu ARM64 with Rust 1.100.1 and
`CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge`.
The Wayland client trace recorded the next key in both runs. The baseline
kept `marker` and one visible row. The fixed build showed `markerx` and
zero matching rows. Both windows closed normally and the fixture stayed
byte-identical.

- [Baseline after typing x](gnome-wayland/00-baseline-search-lost-focus.png)
- [Toolbar stays hidden after restart](gnome-wayland/01-hidden-after-restart.png)
- [Show toolbar with the filter active](gnome-wayland/02-show-toolbar-menu.png)
- [Typing after the menu closes](gnome-wayland/03-search-focus-restored.png)

## Windows x64

The [Windows native replay](https://github.com/stokaro/arcforge/actions/runs/47111475020)
built the same source with Rust 1.100.1, then started the application on
Windows Server 2025 Datacenter x64, build 26100, in light appearance. The
902 × 572 captures include the DWM window and native View popup at 96 DPI.
The [replay report](windows-x64/replay.json) records the source, click path,
and unchanged 162-point Files and 297-point Inspector widths. Click View in
the title band and use Hide toolbar and Show toolbar with no archive open.
The test located both actions through Windows UI Automation and sent actual
pointer input to the owned popup.

| Scene | Outcome |
| --- | --- |
| [01 · Visible at startup](windows-x64/01-visible-at-startup.png) | The title band and the command strip are visible. |
| [02 · Hide toolbar action](windows-x64/02-hide-toolbar-menu.png) | The owned View menu offers Hide toolbar. |
| [03 · Hidden at startup](windows-x64/03-hidden-at-startup.png) | The caption, main menu, and both panes stay visible when the strip disappears. |
| [04 · Show toolbar action](windows-x64/04-show-toolbar-menu.png) | The same View menu offers Show toolbar. |
| [05 · Restored at startup](windows-x64/05-restored-at-startup.png) | The command strip returns above the workspace. |

This replay covers the integrated caption on Windows Server. The consumer
Windows 11 desktop, Windows ARM64, and nondefault DPI remain unverified for
this feature.

## macOS regression

The [AppKit replay](https://github.com/stokaro/arcforge/actions/runs/47111748750)
built the same source with Rust 1.100.1 and used the native View menu on macOS
26.7.2 ARM64 (build 25G332). These light-appearance window captures are
1024 × 674 pixels at 1×. The harness pressed the owned AppKit menu items
through Accessibility and verified the expected label after each action.
See the [replay report](macos-arm64/replay.json).

[Visible](macos-arm64/01-appkit-toolbar-visible.png) ·
[Hidden](macos-arm64/02-appkit-toolbar-hidden.png) ·
[Restored](macos-arm64/03-appkit-toolbar-restored.png)
