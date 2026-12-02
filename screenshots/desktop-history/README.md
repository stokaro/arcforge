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
