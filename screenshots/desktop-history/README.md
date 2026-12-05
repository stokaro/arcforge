# Archive history shortcuts

The Go menu, navigation buttons, and keyboard shortcuts use the same archive history. Open the synthetic `Navigation.zip` and double-click Alpha, then Beta. Each folder contains a uniquely named marker so a real change of location can be distinguished from an expanded outline row. The focused case types `marker` in Archive Search before sending the Back shortcut again. The query and Beta location remain visible.

## Linux X11 x64

[Hosted input run](https://github.com/stokaro/arcforge/actions/runs/46888688237/job/143486571972). Ubuntu 24.04 x64 with Openbox on X11, software OpenGL, light appearance at 1×. The composed frame includes the native window manager decorations and measures 946 × 645 px on a 1600 × 1000 virtual display.

The job built the ordinary application with `cargo build --locked --target x86_64-unknown-linux-gnu -p arcforge` from `3c38d852cac7495ec8a2b0d9fffec10fd34a6fbd`, tree `63cc9f243a1691952d767eb3933e01cb2cac9e24`. It generated the three-file fixture and delivered real XTEST input with a separate [pinned probe](https://github.com/stokaro/arcforge/blob/885b596e06b93e0c8aeb42189cc88a4a92807b72/scripts/check_native_history_shortcuts.py). Observers used the names in the composed window as readiness markers. The fixture hash matched before and after the probe.

| Original frame | State |
| --- | --- |
| [01 Go menu at the history tip](linux-x11-x64/01-go-at-history-tip.png) | Go lists **Alt+Left** and **Alt+Right**. Forward is disabled at the tip. |
| [02 Keyboard Back](linux-x11-x64/02-keyboard-back.png) | Alt+Left returns to Alpha, showing `AlphaMarker.txt`. |
| [03 Keyboard Forward](linux-x11-x64/03-keyboard-forward.png) | Alt+Right returns to Beta, showing `BetaMarker.txt`. |
| [04 Back through the menu](linux-x11-x64/04-menu-back.png) | Clicking Go > Back reaches Alpha. Go > Forward then returns to Beta. |
| [05 Focused Search](linux-x11-x64/05-focused-search.png) | With `marker` in the focused search box, Alt+Left keeps Beta open. |

[Native input trace](linux-x11-x64/history.json) · [Application provenance](linux-x11-x64/application.json)

The header labels, controls, pane boundaries, selection, and archive summary are readable in these frames. At this compact width the table scrolls horizontally and only part of the Size header is visible. This scenario establishes X11 behavior in the named desktop session.

## macOS 26 ARM64

[Hosted AppKit run](https://github.com/stokaro/arcforge/actions/runs/46887982410). macOS 26, build `25G332`, ARM64. Original 980 × 360 px light-mode screen regions at 1× include the AppKit menu bar and the top of the ArcForge window. The macOS scene enters Alpha from the root, so it remains at the tip of its two-location history. The lower window and part of the Inspector fall outside this capture region.

The job used the [development bundle](https://github.com/stokaro/arcforge/actions/runs/46887343131) at build commit `110ab42320aa7789368d286488eefb5417127b4b` with the same product tree `63cc9f243a1691952d767eb3933e01cb2cac9e24` and the same three-file fixture. The [pinned probe](https://github.com/stokaro/arcforge/blob/1069a3868a3a544ffbba0b9e6ad363ab2455c9a1/scripts/check_macos_go_history.swift) opened the AppKit menu through Accessibility and measured its enabled state and key equivalents. Quartz sent Option+Left, Command+[, and Command+]. It verified the Alpha, root, and Alpha contents respectively and checked that the fixture bytes survived. Both menu items and their native shortcut labels are legible. The forward capture includes the path tooltip where the pointer remained over the outline.

| Original frame | State |
| --- | --- |
| [01 AppKit Go](macos-26-arm64/01-appkit-go.png) | Back shows **⌘[** and is enabled. Forward shows **⌘]** and is disabled. |
| [02 AppKit Forward](macos-26-arm64/02-appkit-forward.png) | After Command+[ returned to root, Command+] reopened Alpha. |

[AppKit trace](macos-26-arm64/history.json) · [Package and fixture provenance](macos-26-arm64/provenance.json)

## Windows Server 2025 x64

[Keyboard and caption captures](https://github.com/stokaro/arcforge/actions/runs/46889530462/job/143489529843) and [completed menu and focus run](https://github.com/stokaro/arcforge/actions/runs/46890269872/job/143492162931). Windows Server 2025, build `26100`, x64 at 96 DPI, light appearance. The 946 × 652 composed frames include the DWM caption and native Go popup. The runner built the ordinary MSVC application from `3c38d852cac7495ec8a2b0d9fffec10fd34a6fbd`, tree `63cc9f243a1691952d767eb3933e01cb2cac9e24`. Glow used the pinned Mesa llvmpipe capture driver. The [pinned probe](https://github.com/stokaro/arcforge/blob/ab2b16938056e2a8bc7d72d58f922ecaa72728a8/scripts/check_native_history_shortcuts.py) sent Win32 keyboard and pointer events and read their location from the composed archive breadcrumb and uniquely named entries. Frames 01–03 use the earlier run because its captured rows had finished loading. Frames 04–06 come from the completed run and use the same fixture bytes and product tree.

| Original frame | State |
| --- | --- |
| [01 Go menu at the history tip](windows-server-2025-x64/01-go-at-history-tip.png) | The integrated Go heading opens a native popup. The shortcuts align beside the enabled Back and disabled Forward. |
| [02 Keyboard Back](windows-server-2025-x64/02-keyboard-back.png) | Alt+Left shows the Alpha breadcrumb and row. |
| [03 Keyboard Forward](windows-server-2025-x64/03-keyboard-forward.png) | Alt+Right shows the Alpha/Beta breadcrumb and the Beta marker. |
| [04 Back through the popup](windows-server-2025-x64/04-menu-back.png) | Clicking the native Back item reaches Alpha. |
| [05 Focused Search](windows-server-2025-x64/05-focused-search.png) | Alt+Left with Search focused retains the `marker` query and stays in Beta. |
| [06 Go mnemonic with Search focused](windows-server-2025-x64/06-windows-mnemonic.png) | Alt+G reopens Go and also inserts `g` into the search field. The latter is a focus defect in the caption mnemonic path. |

[Keyboard capture trace](windows-server-2025-x64/keyboard-trace.json) · [Completed input trace](windows-server-2025-x64/history.json) · [Application provenance](windows-server-2025-x64/application.json)

The keyboard capture run stopped at the second pointer open of Go. The completed run proved selecting the initial native popup with the mouse and reopening by mnemonic. Its focus assertion occurs before the mnemonic path, which explains the distinct query in frame 06. The attached menu-bar fallback, Windows 11 consumer edition, ARM64, and other scale settings require their own runs.

## Windows Back and Forward mouse buttons

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47309228785)
ran on Windows Server 2025 Datacenter x64 (build 26100) and Windows 11
Enterprise ARM64 (build 26200). ArcForge used fresh portable settings,
light appearance, and 96 DPI. The unchanged 922 × 611 px frames include
the actual Windows caption, menu headings, Files pane, and Inspector.
At this width the last archive column is partially visible. The pointer
remained over the archive table, so some captures include its path tooltip.

Both runners used the
[development bundles](https://github.com/stokaro/arcforge/actions/runs/47300879574#artifacts)
from clean build commit `3744ed44ba6e87b4fab0075efe4c2fccf1ecaee1`,
product tree `15ecc6f17b2592cc34a221e8aa0e3eba0b7af623`. The replay
checked each native package digest and target. The generated
`HistoryDemo.zip` contains a unique marker at the root, in Alpha, and
in Alpha/Beta. Its bytes were unchanged after the replay on both runners.

The replay double-clicked Alpha and Beta to build the history, then sent
Win32 `MOUSEEVENTF_XDOWN` and `MOUSEEVENTF_XUP` for XBUTTON1 (Back) and
XBUTTON2 (Forward). It checked that the ArcForge window held pointer
capture and that UI Automation could still see the starting marker for at
least 600 ms. After release it checked that exactly the expected marker
appeared and remained visible for at least 350 ms.

| State | Windows Server 2025 x64 | Windows 11 ARM64 |
| --- | --- | --- |
| Starting location is Alpha/Beta and the visible row is Beta-Marker.txt. | [01](windows-mouse-server-2025-x64/01-beta-start.png) | [01](windows-mouse-11-arm64/01-beta-start.png) |
| Back moves from Alpha/Beta to Alpha. | [02](windows-mouse-server-2025-x64/02-back-to-alpha.png) | [02](windows-mouse-11-arm64/02-back-to-alpha.png) |
| Back moves from Alpha to the archive root. | [03](windows-mouse-server-2025-x64/03-back-to-root.png) | [03](windows-mouse-11-arm64/03-back-to-root.png) |
| Forward moves from the root to Alpha. | [04](windows-mouse-server-2025-x64/04-forward-to-alpha.png) | [04](windows-mouse-11-arm64/04-forward-to-alpha.png) |
| Forward moves from Alpha to Alpha/Beta. | [05](windows-mouse-server-2025-x64/05-forward-to-beta.png) | [05](windows-mouse-11-arm64/05-forward-to-beta.png) |

[Server x64 input trace](windows-mouse-server-2025-x64/replay.json) ·
[Windows 11 ARM64 input trace](windows-mouse-11-arm64/replay.json)

To reproduce on a disposable Windows runner, dispatch the
[pinned workflow](https://github.com/stokaro/arcforge/blob/d6983cdae0194f6d65b8866b5f72c86031b5ae9e/.github/workflows/windows-history-mouse-probe.yml)
with the linked package run, source commit, and product tree. It runs the
[pointer replay](https://github.com/stokaro/arcforge/blob/d6983cdae0194f6d65b8866b5f72c86031b5ae9e/scripts/check_windows_history_mouse.ps1)
on a [temporary interactive desktop](https://github.com/stokaro/arcforge/blob/d6983cdae0194f6d65b8866b5f72c86031b5ae9e/scripts/probe_windows_history_mouse_desktop.ps1)
and restores the original desktop afterward. This covers the Win32
input and application route at 100% scaling. Mouse hardware and driver
mappings, Windows 11 x64, other display scales, and other pointer
contexts remain unverified.

## GNOME Shell and Plasma Wayland ARM64

Both sessions ran the ordinary Linux ARM64 development bundle from
`845efd8e240ecf54c4c6b4f03dd963b98a180554`. Its build record marked the
source clean, and the downloaded archive matched its SHA-256 sidecar.
[CI package and evidence](https://github.com/stokaro/arcforge/actions/runs/47098059289#artifacts)

Ubuntu 24.04 ran GNOME Shell 46.0 and Mutter 46.2 in a nested Wayland
session with a 1440 × 900 logical output. Debian 13.8 ran Plasma 6.3.6
and KWin Wayland 6.3.6 inside Weston 14.0.2 with a 1440 × 900 KWin
output. Both sessions used light appearance, software rendering, and
scale 1 over a 1600 × 1000 Xvfb desktop at 96 DPI. The original captures
include both the desktop and actual window chrome.

| Action | GNOME Shell | Plasma |
| --- | --- | --- |
| Release the side Back and Forward buttons | Unverified. See the input limits below. | XTEST button 8 arrived as Wayland 275 and button 9 as 276. Pressing either kept the open folder. Releasing it moved exactly one step. [Back](plasma-wayland-arm64/01-mouse-back.png) · [Forward](plasma-wayland-arm64/02-mouse-forward.png) |
| Open Go with Alt+G at the history tip | Back is enabled and Forward is disabled. [Menu](gnome-wayland-arm64/03-go-menu.png) | Back is enabled and Forward is disabled. [Menu](plasma-wayland-arm64/03-go-menu.png) |
| Choose Back from Go | Alpha replaces Beta. [Alpha](gnome-wayland-arm64/04-go-back.png) | Alpha replaces Beta. [Alpha](plasma-wayland-arm64/04-go-back.png) |
| Use Alt+Left and Alt+Right | Both shortcuts move between the expected folders. [Beta](gnome-wayland-arm64/05-keyboard-forward.png) | Both shortcuts move between the expected folders. [Beta](plasma-wayland-arm64/05-keyboard-forward.png) |
| Search for `marker`, try Alt+Left, then open and dismiss Go | Beta and the focused query survive Escape. [Search restored](gnome-wayland-arm64/06-focused-search.png) | Beta and the focused query survive Escape. [Search restored](plasma-wayland-arm64/06-focused-search.png) |

The replay sent XTEST input to the nested desktop. ArcForge ran with
`DISPLAY` unset. Wayland input was observed on the application connection.
AT-SPI identified the table rows and focused search field. The composed
frames show the current breadcrumb and the same marker rows. All runs
preserved the source ZIP byte for byte.

[GNOME replay results](gnome-wayland-arm64/history.json) · [Plasma replay results](plasma-wayland-arm64/history.json)

Replay in a disposable nested session with a fresh output directory and
the bundled ARM64 application. Enable AT-SPI in the desktop session.
The probe uses Python with `pyatspi`, XTEST through libXtst and xdotool,
ImageMagick, and Tesseract. Use the outer session's `DISPLAY` and the
inner session's `WAYLAND_DISPLAY`. The probe removes `DISPLAY` before
launching ArcForge.

```sh
python3 scripts/check_wayland_history.py /path/to/arcforge /path/to/plasma-capture
python3 scripts/check_wayland_history.py /path/to/arcforge /path/to/gnome-capture --keys-only
```

Nested Mutter forwarded outer X11 button 8 as code 283 in the Wayland
trace. [Recorded button code](gnome-wayland-arm64/nested-side-button.json)
The newer GNOME replay uses Mutter's native virtual pointer. Plasma
evidence above covers the compositor and application route from XTEST.

## GNOME Wayland mouse Back and Forward

Ubuntu 24.04.5 ARM64 ran GNOME Shell 46.0 and Mutter 46.2 on a native
1440 × 900 virtual monitor at 1× and 60 Hz. The ArcForge window used a
1280 × 780-point client. The original PipeWire captures include the GNOME
panel and the real light and dark window captions. The runner built clean
main `4a6142b5` with `cargo build --locked -p arcforge`.

The fixture adds a fourth marker in Gamma. Open Alpha, Beta, and Gamma,
then go back to Beta so there is an extra location beyond each mouse
destination. While each button is held for at least 600 ms, the current
folder stays open. Releasing Back opens Alpha. Releasing Forward opens
Beta. Both destinations stay stable for at least another 600 ms. A second
step would reach the root or Gamma. The Wayland trace checks one press and
one release by serial and timestamp. Each event appeared on two
`wl_pointer` objects in the same client.

| Virtual pointer inputs | Light appearance | Dark appearance |
| --- | --- | --- |
| `BTN_SIDE` 275 and `BTN_EXTRA` 276 | [Back](gnome-native-wayland-arm64/light/01-mutter-side-extra-back.png) · [Forward](gnome-native-wayland-arm64/light/02-mutter-side-extra-forward.png) | Both passed |
| `BTN_BACK` 278 and `BTN_FORWARD` 277 | Both passed | [Back](gnome-native-wayland-arm64/dark/01-mutter-back-forward-back.png) · [Forward](gnome-native-wayland-arm64/dark/02-mutter-back-forward-forward.png) |

The four codes reached ArcForge unchanged. The Go menu and keyboard
controls still traversed the same history. With `betamarker` focused in
Search, Alt+Left kept Beta open and Escape from Go restored text focus.
The two source ZIPs stayed byte-identical. Physical mouse models and
vendor driver mappings remain separate qualification targets.
[Measured results](gnome-native-wayland-arm64/history.json) ·
[Hosted replay](https://github.com/stokaro/arcforge/actions/runs/47535149555/job/145720794895) ·
[Pinned driver](https://github.com/stokaro/arcforge/blob/d4f1072323d53b308f0f6248c43216a4e2326c62/scripts/check_wayland_history.py) ·
[Mutter pointer interface](https://raw.githubusercontent.com/GNOME/mutter/46.2/data/dbus-interfaces/org.gnome.Mutter.RemoteDesktop.xml)
