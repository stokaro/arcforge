# Desktop workspace controls

[PR #335](https://github.com/stokaro/arcforge/pull/335) exercises the desktop command strip, preview-first inspector, and archive file drag after the rectangle selection change. Windows 11 places the menu and title in the caption row above the command strip.

## Reproduction

Run `cargo xtask gui-capture --directory target/native-gui/desktop-workspace` in the native desktop session. On Linux, run the [Openbox and GTK portal wrapper](../../docs/native-captures.md) for the corresponding X11 evidence. The harness generates the original `workspace-demo.zip` fixture with `scripts/generate_ui_fixture.py --images`, then drives the application through the ordinary selection, rendering, and drag paths.

The fixture SHA-256 is `eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`. The [PR capture run](https://github.com/stokaro/arcforge/actions/runs/46783133769) checked out `d094ee4e2b2af0753a9674b1594ae254751e738b`. Its tree `f44612198372da71ab46ede837a85d01dcc4f0dc` matches the locally built Windows x64 revision `583ed4a3a95c23e2be2ec517befa12fc98077153`. The debug capture binary uses the shipping Glow renderer and enables the developer-only capture feature.

## macOS 26.7.2 ARM64

The hosted AppKit session ran at one pixel per point. Both images include native chrome and measure 1280 × 800 pixels in the light appearance. The capture completed all 60 scenes. Review of the selected images shows the document title, native toolbar and sidebar controls, hairline dividers, and the preview above its properties.

| Image | Scene and visible state | PNG SHA-256 |
| --- | --- | --- |
| [Text preview](macos-26/01-text-preview.png) | `01-text-preview`. Open the fixture and select `Documents/Guide.txt`. The preview renders above the file properties. | `bc0ae9cda0702450bac7ba10b1e7658cc4e01b0faa3c6d0a9bb4cae621264ccd` |
| [File drag](macos-26/02-move-drag.png) | `32-move-drag`. Drag the filename `README.txt` onto `Documents`. The folder and its visible descendants are outlined while the move is held. The next scene verifies the staged path. | `daef3f5fa16eb45c5b8d31d1c536aae5de452730bb678f9d5bbbce84680df23e` |

The file drag uses the capture driver's in-process pointer events. Full OS pointer delivery beyond the window edge remains unverified.

## Windows 11 ARM64

[Title and text preview](windows-11-arm64/01-title-and-preview-client.png) is the `01-text-preview` renderer image on Windows 11 build 26200.9974. It measures 1024 × 799 pixels at 1× in the light appearance. The File through Help headings fit on the left, the document title is centered, and the command strip retains both pane toggles. The inspector shows the selected file and its open-window action. The Segoe UI menus, table text and inspector labels are readable. The column sizing abbreviates the name of the longer Markdown file.

This image shows the client area. The composed capture failed to find a stable foreground frame with verified caption bounds. The next scene failed because the standard inner-size command added a 31-pixel caption offset to the 900-point-wide window. `9c7990a` sizes the extended client by its measured frame and makes the capture use a window that fits the hosted desktop. Native caption rendering and interaction need a successful run after that change.

PNG SHA-256 `4e8a9a0e58e8c0bd3d5e4c033cfacdcef9dc43841b828f21c74cfb4f56351780`.

## Linux X11 ARM64

The Ubuntu 24.04 runner uses Xvfb with Openbox, Mesa software rendering and the GTK file chooser portal. Both images show the 1280 × 800 client area at 1×. The complete run includes 62 scenes. A native panel or desktop theme from GNOME or KDE requires independent evidence on that desktop.

| Image | Scene and visible state | PNG SHA-256 |
| --- | --- | --- |
| [Text preview](linux-openbox-arm64/01-text-preview-client.png) | `01-text-preview`. Both side panes are open. The headings and grouped toolbar remain visible and the text preview sits above its properties. | `3024f84b46beb5c9e5ad9a07e2af31ade1c992c4b6bdf11141fc1f3ca37457ab` |
| [Dark staged changes](linux-openbox-arm64/02-dark-staged-changes-client.png) | `41-dark-staged-changes`. The staged-only outline shows moved, copied and added items. The preview, property labels, and separators remain readable in dark mode. | `9ce243761ffb1f8925805c23d62e29432b7a96ebe126c0f3341465733becf52a` |

Inspection of the compact 900-point and 2× scenes exposed abbreviated names in the center and clipped inspector tabs at 2×. The follow-up `e58aa26` covers inspector control visibility and opening the preview with a long filename in geometry tests. That follow-up requires a fresh native screenshot.
