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

## Windows and Linux

The scenes come from the labeled CI run [50180609073](https://github.com/stokaro/arcforge/actions/runs/50180609073) on `c088df0f2`: Windows Server 2025 x64 (image `windows-2025-vs2026` 20261207.648, Mesa llvmpipe OpenGL) and Ubuntu 24.04.5 x64 (image `ubuntu-24.04` 20261129.29.1, Xvfb with openbox), 100% scale, light theme, the capture fixture `workspace-demo.zip`. The frames are client-area PNGs (Windows 960 × 640, Linux 1280 × 800); the window's title bar is not part of them. The source after it changes only how the winit copy reads a drag position on Windows, which no scene here uses.

| Scene | Windows | Linux |
| --- | --- | --- |
| Markdown | [150-rendered-markdown.png](x86_64-pc-windows-msvc/150-rendered-markdown.png) | [150-rendered-markdown.png](x86_64-unknown-linux-gnu/150-rendered-markdown.png) |

`Documents/Release-notes.md` selected: Rendered comes first, beside Text (UTF-8), with the heading and the bulleted list drawn from the verified preview bytes. HTML is not captured on these systems.
