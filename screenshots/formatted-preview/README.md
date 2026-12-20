# Rendered HTML and Markdown previews

[Issue #330](https://github.com/stokaro/arcforge/issues/330) shows HTML and Markdown entries rendered in the inspector, with a Text choice for the source ([decision](../../docs/decisions/formatted-preview.md)).

## macOS 26

The full, ad hoc signed ARM64 `ArcForge.app` from `cargo xtask package --release` at `dacdaee7d` ran from /Applications in a disposable Tart VM with macOS 26.6.2 (25G83), light appearance. The frames are unedited 1920 × 1080 desktop PNGs at 1×, with the native menu bar, window and alerts. The script made `~/Samples/Field.zip` with `arcforge-cli create` from `README.md`, `Schedule.html` and `notes.txt`, opened it with `open -a`, and drove the app through System Events: arrow keys in the list, and the File and Edit menus of the menu bar.

| Scene | Observed behavior |
| --- | --- |
| [Markdown](macos-26-arm64/01-markdown-rendered.png) | `README.md` selected: Rendered comes first, beside Text (UTF-8). Headings, bold, italic, inline code, a numbered list, a link (not opened), a table, a quote and a code block are drawn from the verified preview bytes. |
| [HTML](macos-26-arm64/02-html-rendered.png) | `Schedule.html`: heading, paragraph, list and table. The `<style>`, `<script>` and `<iframe>` are dropped, and the remote image is a text placeholder with its description; nothing is fetched. |

The first run of this script showed "*battery* and" as "batteryand": egui's slanted italics covered the space after them. `a349c2fb7` adds an italic correction; these frames are from after it.

## macOS 15

The same script and package (`dacdaee7d`) in a disposable Tart VM with macOS 15.7.7 (24G720), light appearance; unedited 1920 × 1080 desktop PNGs at 1×. The scenes behave as on macOS 26; the alerts have macOS 15's centered layout with the app icon.

| Scene | Frame |
| --- | --- |
| Markdown | [01-markdown-rendered.png](macos-15-arm64/01-markdown-rendered.png) |
| HTML | [02-html-rendered.png](macos-15-arm64/02-html-rendered.png) |

## Markdown on Windows and Linux

The scenes come from the labeled CI run [50180609073](https://github.com/stokaro/arcforge/actions/runs/50180609073) on `c088df0f2`: Windows Server 2025 x64 (image `windows-2025-vs2026` 20261207.648, Mesa llvmpipe OpenGL) and Ubuntu 24.04.5 x64 (image `ubuntu-24.04` 20261129.29.1, Xvfb with openbox), 100% scale, light theme, the capture fixture `workspace-demo.zip`. The frames are client-area PNGs (Windows 960 × 640, Linux 1280 × 800); the window's title bar is not part of them. The source after it changes only how the winit copy reads a drag position on Windows, which no scene here uses.

| Scene | Windows | Linux |
| --- | --- | --- |
| Markdown | [150-rendered-markdown.png](x86_64-pc-windows-msvc/150-rendered-markdown.png) | [150-rendered-markdown.png](x86_64-unknown-linux-gnu/150-rendered-markdown.png) |

`Documents/Release-notes.md` selected: Rendered comes first, beside Text (UTF-8), with the heading and the bulleted list drawn from the verified preview bytes.

## HTML on Windows 11 and Linux

The December 20 follow-up uses the same survey schedule as the Mac examples. The [fixture script](field.py) rebuilds the visible content in a new 580-byte UTF-8 page. The image is a local reference with no image file in the ZIP. The Mac fixture above also tested active elements.

| Desktop | First selection | Source | After returning to Rendered and scrolling |
| --- | --- | --- | --- |
| Windows 11 | [Rendered](windows-11-arm64/01-html-rendered.png) | [Text](windows-11-arm64/02-html-text.png) | [Table](windows-11-arm64/03-html-table.png) |
| GNOME | [Rendered](linux-gnome/01-html-rendered.png) | [Text](linux-gnome/02-html-text.png) | [Table](linux-gnome/03-html-table.png) |
| Plasma | [Rendered](linux-kde/01-html-rendered.png) | [Text](linux-kde/02-html-text.png) | [Table](linux-kde/03-html-table.png) |

Run `python3 screenshots/formatted-preview/field.py Survey.zip` from the repository root. The script refuses to overwrite an existing ZIP. Open it and select `Schedule.html` in the File tab. The heading, bold time, link and three list items appear above an image description. Select Text (UTF-8) to see the markup, including the style rule. Return to Rendered and scroll inside the preview to see the Mon/A and Wed/B rows. The metadata stays outside that scroll area.

The Linux captures show the entire guest desktop, including the native window frame. Both Ubuntu 26.10 ARM64 sessions used nested Wayland at 1× in the light appearance. GNOME Shell 51 used 1500 × 900 pixels and Plasma with KWin 6.7.5 used 1600 × 1000 pixels. The window was 1280 × 755 with a 345-point Inspector. The build was `cargo build --locked -p arcforge -p arcforge-cli` at `457f8d1e9`.

On both Linux desktops, the same 315 × 240 pixels of preview content matched before switching to Text and after returning to Rendered. The comparison starts at (1057, 321) on GNOME and (1107, 328) on Plasma. The source view differed in both cases. Both archive copies matched the input after the check.

The Windows frames come from the [installed ARM64 package](https://github.com/stokaro/arcforge/actions/runs/50640841638) at `7ff2c2b50` on Windows 11 Enterprise 25H2, build 26200.10251. The [desktop replay](https://github.com/stokaro/arcforge/actions/runs/50645700330) used the light appearance at 1024 × 768 and 96 dpi. The 323 × 270 area at (690, 158) matched pixel for pixel after returning to Rendered and differed in Text. The scrolled preview shows both table rows. The archive was unchanged.
