# Desktop workspace controls

[PR #335](https://github.com/stokaro/arcforge/pull/335) exercises the desktop command strip, preview-first inspector, and archive file drag after the rectangle selection change. Windows 11 places the menu and title in the caption row above the command strip.

The [native rectangle selection captures](../desktop-marquee/README.md) exercise X11 pointer input, selection across multiple viewports, and release outside the window.

The [GNOME and Plasma Wayland layout replay](wayland-layout.md) records empty startup, the image inspector, and compact column coverage.
The [Windows 11 ARM64 layout replay](windows-11-layout.md) records the same states in both appearances with the native window frame.

The [compact GNOME footer replay](compact-footer.md) records the Files controls and status strip at default and 2.4× app zoom.

## Reproduction

Run `cargo xtask gui-capture --directory target/native-gui/desktop-workspace` in the native desktop session. On Linux, run the [Openbox and GTK portal wrapper](../../docs/native-captures.md) for the corresponding X11 evidence. The harness generates the original `workspace-demo.zip` fixture with `scripts/generate_ui_fixture.py --images`, then drives the application through the ordinary selection, rendering, and drag paths.

The fixture SHA-256 is `eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`. The [PR capture run](https://github.com/stokaro/arcforge/actions/runs/46783133769) checked out `d094ee4e2b2af0753a9674b1594ae254751e738b`. Its tree `f44612198372da71ab46ede837a85d01dcc4f0dc` matches the locally built Windows x64 revision `583ed4a3a95c23e2be2ec517befa12fc98077153`. The debug capture binary uses the shipping Glow renderer and enables the developer-only capture feature.

## README gallery

Generate the original fixture with
`python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`.
In the light appearance, open the archive in Outline with Files and Inspector
visible. Expand Photos and select `Color-study.png`. Wait for the 960 × 640
color study to render above its PNG properties. Keep the pointer outside the
window when capturing. All three PNGs contain the rendered application and its
native window frame.

| Original capture | Environment and source |
| --- | --- |
| [macOS](macos-26-layout/light-1280-archive/02-image-inspector.png) | macOS 26.7.2 ARM64 build 25G332 at 1×. The 1280 × 780 PNG shows the AppKit toolbar and image inspector from the verified release-profile package linked with SDK 26.2. [Original captures and replay](macos-26-layout/README.md) |
| [Windows](windows-server-2025-gallery/01-image-preview.png) | Windows Server 2025 x64 build 26100.33828 at 96 DPI, with an integrated caption. The 1282 × 821 PNG contains the full native window and all five columns. [Original capture](https://github.com/stokaro/arcforge/actions/runs/47329206312/artifacts/15839416912) · [Capture report](windows-server-2025-gallery/capture.json) |
| [Linux](plasma-wayland-gallery/01-image-preview.png) | Debian 13.8 ARM64, Plasma and KWin 6.3.6 with Breeze, nested Wayland at 1×. The 1282 × 808 PNG shows the 1280 × 780 client and native window decoration. [Verified development bundle](https://github.com/stokaro/arcforge/actions/runs/47309180129/artifacts/15827449616) · [Capture report](plasma-wayland-gallery/capture.json) |

The macOS probe places a neutral AppKit window behind ArcForge on an isolated
1600 × 1200 desktop. `screencapture -x -R` samples the composed display pixels,
including the rounded window corners and sidebar materials. The [earlier
development capture](macos-26-gallery/01-image-preview.png) has its own
[provenance](macos-26-gallery/capture.json).

The Windows probe uses the Glow desktop build from
[`2370450e`](https://github.com/stokaro/arcforge/tree/2370450e635fd494c794d3b49779a12cde08dd1c).
Its capture-only viewport requests 1280 × 820 after Windows switches to a
supported 1600 × 1200 display mode. The image scene ran first with a clean
archive and passed the native caption and PNG checks. The reordered probe
stopped at the later staged-delete scene and restored the original display mode.

For the Plasma capture, install the development bundle's desktop entry and icon
in the disposable session's XDG data directory. Use a 1440 × 900 KWin output,
center the window, and capture the screen region occupied by the native frame.
This run used Weston under Xvfb as the outer display. The Wayland trace
confirmed KWin's server-side decoration and 1280 × 780 client size. The caption
buttons, five column headers, selected row, image preview, and properties are
visible in the PNG.

## Earlier composed macOS and XFCE windows

The original frames use the ArcForge packages from [main at `030f83e`](https://github.com/stokaro/arcforge/actions/runs/47233128158).
Generate `workspace-demo.zip` with `python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`.
Open the archive in Outline with fresh portable preferences and both side panes visible.
Expand Documents, select `Guide.txt`, and wait for the text preview and verified CRC32.

| Original frame | Native session and visible state |
| --- | --- |
| [macOS](macos-26-composed/01-text-preview.png) | macOS 26.7.2 ARM64, light appearance at 1× with Reduce Transparency off. The 1280 × 780 display region shows AppKit chrome and the rendered pane backgrounds. [Capture artifact](https://github.com/stokaro/arcforge/actions/runs/47238561750/artifacts/15789669270) |
| [Linux](linux-xfce-x64/01-text-preview.png) | Ubuntu 24.04.5 x64 on X11 with XFCE 4.18 and Greybird, light appearance at 96 DPI. The 1290 × 814 frame contains the 1280 × 780 client, native caption, and window buttons. [Capture artifact](https://github.com/stokaro/arcforge/actions/runs/47236592874/artifacts/15789735319) |

The macOS replay captured the visible display region with `screencapture -x -R`
using the normal material settings on the disposable desktop. The Linux replay
captured the rendered X11 window and its frame with ImageMagick. The replay and
a separate inspection of the original frames confirmed the selected row and
the guide text on both platforms.

## macOS 26.7.2 ARM64

The [packaged Retina replay](macos-retina-main/README.md) records the light and
dark workspace at 900, 960, and 1280 points, including a selected PNG and
compact horizontal scrolling.

The hosted AppKit session ran at one pixel per point. Both images include native chrome and measure 1280 × 800 pixels in the light appearance. The capture completed all 60 scenes. Review of the selected images shows the document title, native toolbar and sidebar controls, hairline dividers, and the preview above its properties.

| Image | Scene and visible state | PNG SHA-256 |
| --- | --- | --- |
| [Text preview](macos-26/01-text-preview.png) | `01-text-preview`. Open the fixture and select `Documents/Guide.txt`. The preview renders above the file properties. | `bc0ae9cda0702450bac7ba10b1e7658cc4e01b0faa3c6d0a9bb4cae621264ccd` |
| [File drag](macos-26/02-move-drag.png) | `32-move-drag`. Drag the filename `README.txt` onto `Documents`. The folder and its visible descendants are outlined while the move is held. The next scene verifies the staged path. | `daef3f5fa16eb45c5b8d31d1c536aae5de452730bb678f9d5bbbce84680df23e` |

The file drag uses the capture driver's in-process pointer events. Full OS pointer delivery beyond the window edge remains unverified.

## Windows 11 ARM64

[Title and text preview](windows-11-arm64/01-title-and-preview-client.png) is the `01-text-preview` renderer image on Windows 11 build 26200.9974. It measures 1024 × 799 pixels at 1× in the light appearance. The File through Help headings fit on the left, the document title is centered, and the command strip retains both pane toggles. The inspector shows the selected file and its open-window action. The Segoe UI menus, table text and inspector labels are readable. The column sizing abbreviates the name of the longer Markdown file.

This earlier image shows the client area. Its composed capture failed to find a stable foreground frame with verified caption bounds. The subsequent [Windows 11 layout replay](windows-11-layout.md) shows the whole frame at normal and compact widths in both appearances.

PNG SHA-256 `4e8a9a0e58e8c0bd3d5e4c033cfacdcef9dc43841b828f21c74cfb4f56351780`.

## Windows x64 native title bar

The [x64 capture run for `09067fb`](https://github.com/stokaro/arcforge/actions/runs/46790485785) rendered 61 scenes on Windows build 26100.33828 at 96 DPI, using the native Glow window. The CI merge commit is `2e4d696bf07925366f230801e11ce671c9e0db16` and its source tree `823fb24a40dff117774f6d002ad1e375d1a35696` matches `09067fb`. Both images are composed native windows at 962 × 672 pixels. The three caption glyphs are visible and Windows reports `HTMINBUTTON`, `HTMAXBUTTON`, and `HTCLOSE` at their centers. At this revision the system background behind the buttons has a different shade than the rest of the caption in dark mode.

| Image | Scene and visible state | PNG SHA-256 |
| --- | --- | --- |
| [Startup window](windows-x64/01-startup-native-window.png) | `03-empty-window`. Menu on the left, title centered, and Windows controls on the right, with the command strip below. | `97a7da6ede208ced0e269180aebf453a7b6b2c91001eddf3a48dd84f3b152ea5` |
| [Dark window](windows-x64/02-dark-native-window.png) | `41-dark-staged-changes`. The staged archive shows the same caption arrangement and light native glyphs. | `4739966d47502c521344b694b6b90bbd697e3b6dbea0c1e49e2896395f9c7358` |

The [compact outline](windows-x64/03-compact-outline-native-window.png) shows `61-compact-toolbar` with both panes open and `Documents/Guide.txt` selected. `Documents`, `Guide.txt`, and `README.txt` fit in Name. Longer names can still clip, and the trailing metadata remains horizontally scrollable. The light, 902 × 672 native frame is from the [x64 capture run for `716d10a`](https://github.com/stokaro/arcforge/actions/runs/46803840253), using merge commit `b9102bfd973d29569179c9fd160c026fae784423` with the same source tree. It ran on Windows build 26100.33828 at 96 DPI with the `workspace-demo.zip` fixture above. PNG SHA-256 `6ed39c56740dc2edaa68233df3415f3dce445024268fcb66a8363e6c8559bf77`.

## Windows x64 Files pane at startup

The [native pointer run](https://github.com/stokaro/arcforge/actions/runs/46875453704) launches ArcForge with no archive argument and a fresh portable settings directory. The capture uses Windows Server 2025 x64 build 26100 at 96 DPI, a 902 × 572 window, and light appearance. It includes the system caption buttons and the real View popup. The runner verified the x64 bundle from `b81fa90bc651cede78e69fa760d271ec1bf52bfc`, which has the same source tree as main `ebe4ae3106ba18976e2de0f4a99bc0b5cc1009c3`. The [pointer harness](https://github.com/stokaro/arcforge/blob/72f1e55d080d6656d59be6f4d4c759a28f8f1def/scripts/check_windows_marquee.ps1) ran from a separate revision. See the [complete run artifact](https://github.com/stokaro/arcforge/actions/runs/46875453704/artifacts/15600817065) and the [startup trace](windows-x64-startup/pane-widths.json) for both identities.

1. Open ArcForge with the default command strip and both panes visible. Wait until the center says “Drop an archive here to open.”
2. Click **Files** in the command strip to hide it. From the caption menu, click **View → Files pane** to bring it back, then use the same menu to hide it again.
3. Click **Files** in the command strip to bring it back. The restored frame is byte-identical to the initial frame.

UI Automation locates each visible control and confirms the empty-workspace prompt after each click. Windows receives the mouse input through `SendInput`. The probe waits for the dividers to settle in composed desktop pixels. Files alternates between 162 and 0 pixels. Inspector stays at 297 pixels. This run covers the integrated caption on Windows Server 2025 in the light appearance at 96 DPI. The fallback menu bar, consumer Windows 11 x64, Windows ARM64, and other display scales still need startup checks.

| Composed frame | Visible state | PNG SHA-256 |
| --- | --- | --- |
| [Fresh startup](windows-x64-startup/01-fresh-start.png) | Both panes are open. Archive-dependent commands are disabled, and Open archive and New Archive are available. | `51989a43a4dac2bee2ce9f622a33399a8e8fea0211e01e5934bf6c8422ca7f5d` |
| [Files hidden](windows-x64-startup/02-toolbar-hidden.png) | The empty workspace fills the space vacated by Files, with Inspector still open. | `702114f180659e7c81924115be3dd7ac46abab1987c27dff47a48acd71515339` |
| [View menu](windows-x64-startup/03-view-menu.png) | The native popup offers Files pane while the archive-dependent commands remain disabled. | `a2aaf15e66c2ad311af7f3b7e39ca0e4e854265ba7c02c8bc5726c0e84f0c01f` |

## Linux X11 ARM64

The Ubuntu 24.04 runner uses Xvfb with Openbox, Mesa software rendering and the GTK file chooser portal. Both images show the 1280 × 800 client area at 1×. The complete run includes 62 scenes. A native panel or desktop theme from GNOME or KDE requires independent evidence on that desktop.

| Image | Scene and visible state | PNG SHA-256 |
| --- | --- | --- |
| [Text preview](linux-openbox-arm64/01-text-preview-client.png) | `01-text-preview`. Both side panes are open. The headings and grouped toolbar remain visible and the text preview sits above its properties. | `3024f84b46beb5c9e5ad9a07e2af31ade1c992c4b6bdf11141fc1f3ca37457ab` |
| [Dark staged changes](linux-openbox-arm64/02-dark-staged-changes-client.png) | `41-dark-staged-changes`. The staged-only outline shows moved, copied and added items. The preview, property labels, and separators remain readable in dark mode. | `9ce243761ffb1f8925805c23d62e29432b7a96ebe126c0f3341465733becf52a` |

Inspection of the compact 900-point and 2× scenes exposed abbreviated names in the center and clipped inspector tabs at 2×. The [updated 2× inspector](linux-openbox-arm64/03-inspector-at-2x-client.png) shows all three tabs and the detached preview action. At this width Hex wraps onto a second row and filenames remain abbreviated. This `62-zoomed-workspace` frame is 900 × 800 pixels, light appearance, 2× app zoom on the 1× X11 display. Its SHA-256 is `e20a6309b18975fe5161ab61893dd43c4867f94c23195b22ef35eeb8c0116910`.

This newer frame came from the completed 62-scene [run for `da3369c`](https://github.com/stokaro/arcforge/actions/runs/46786357496), using CI merge commit `dfa39b76c3c015abc54ca9243dd5641ded9978c9`. The same test tree completed all 60 macOS 26 native scenes.

## Standard archive columns on Linux X11 x64

The composed frames below show the normal Glow application built with `cargo
build --locked -p arcforge` at `905dce0a653380d9a6ffbcdc0376ebc01b132e55`.
The isolated Debian 12.15 x64 session uses Openbox 3.6.1, Mesa software rendering,
and a 1440 × 960 Xvfb desktop at 96 DPI. Both panes are open in the light
appearance at 1×. The frames include the Openbox caption and window borders.

Use a fresh portable settings directory and create `outline-demo.zip` with
Python's `zipfile`. Give both entries the DOS timestamp 2026-01-15 10:30:00.
Store `entry-064.txt` with the bytes `Outline example\n` and Deflate
`Notes.txt` with `Notes from the Outline sample.\n` repeated 200 times.
Open the archive in Outline with Auto Size Columns and the default columns.

| Original frame | Steps and readable state |
| --- | --- |
| [Standard columns](linux-x11-default-columns/01-default-columns.png) | Set the client size to 1280 × 840. Wait for both files to appear. All five headings and their values, including Ratio and 100%, fit across the Outline. |
| [Narrow Outline](linux-x11-default-columns/02-narrow-outline.png) | Resize the same window to a 900 × 680 client. Both filenames remain visible. The metadata continues to the right of the viewport. |
| [Metadata after horizontal scrolling](linux-x11-default-columns/03-narrow-horizontal-scroll.png) | While over the Outline, send a horizontal mouse-wheel event toward the right. Size, Kind, Ratio, and both ratio values are legible. |

The caption, command strip, pane borders and Archive Info inspector remain
visible in all three views. These scenes use the unselected archive state.
The chosen example exercises file-table legibility with both panes open.

## Standard archive columns in GNOME Shell 46

These full-desktop screenshots show the [verified Linux x64 development bundle](https://github.com/stokaro/arcforge/actions/runs/46910891606/artifacts/15623895727)
from `b6960bf4b2ef0c320281f7fc703bc81b4e1b67ac`. GNOME Shell 46.0 and Mutter 46.2
ran on Ubuntu 24.04 x64 with Mesa software rendering in a 1600 × 1000 Xvfb
session at 96 DPI. Both panes are open in the light appearance at 1×. The
archive is the two-entry `outline-demo.zip` fixture described above.

| Original frame | Steps and readable state |
| --- | --- |
| [1280 × 840 standard columns](gnome-x11-default-columns/01-default-columns.png) | Set the client size to 1280 × 840 in GNOME. In Outline, check Name, Modified, Size, Kind, Ratio, and the 100% value with Files and Inspector open. |
| [900 × 680 narrow Outline](gnome-x11-default-columns/02-narrow-outline.png) | Resize the same window to a 900 × 680 client. Both names remain readable and the date starts at the right edge. |
| [Metadata after horizontal scrolling](gnome-x11-default-columns/03-narrow-horizontal-scroll.png) | Move the pointer into the Outline and send six rightward X11 wheel events with `xdotool click --repeat 6 7`. Size, Kind, Ratio, and both ratio values are readable. |

The Files pane and Archive Info inspector remain visible throughout the
resize and scroll. These captures cover the GNOME X11 session. Wayland and
KDE Plasma column fit still need a native capture.

## Standard archive columns on macOS 26 ARM64

The [hosted run](https://github.com/stokaro/arcforge/actions/runs/46910891606)
completed 60 scenes with the native AppKit shell and the Glow backend. The
merge checkout `b6960bf4b2ef0c320281f7fc703bc81b4e1b67ac` has the same tree
as `89151b1f1fd74cf239c462f5356c0497fa86b1fc`. The macOS 26.7.2 (25G332)
session ran the `workspace-demo.zip` fixture above in the light appearance
at 1×. Both originals include the AppKit toolbar and caption controls.

| Original frame | Review |
| --- | --- |
| [1280 × 800 text preview](macos-26-default-columns/01-text-preview.png) | `01-text-preview`. Both side panes are open, all standard headings and values fit, and Guide.txt has a blue highlight and a readable preview above its properties. |
| [900 × 800 compact Outline](macos-26-default-columns/02-compact-outline.png) | `61-compact-toolbar`. Short names and the command overflow remain visible. Guide.txt has an icon in the selected row and an open preview, but its label and selection fill are invisible in the central table. |

Both PNGs match the corresponding [before-fix artifact](https://github.com/stokaro/arcforge/actions/runs/46901419936/artifacts/15615629366)
byte for byte. The row identity in the capture report was `Documents/Guide.txt`
in both scenes.

In the newer [900 × 800 compact Outline](macos-26-default-columns/03-compact-selection-visible.png),
the `Guide.txt` label and blue selection fill are visible, and the Inspector
shows its CRC32-verified preview. The [native artifact](https://github.com/stokaro/arcforge/actions/runs/47128083306/artifacts/15734832159)
used the macOS 26.7.2 (25G332) ARM64 session, 1× light appearance and the same
fixture and scene. The capture source was merge checkout
`238990c41151bf1adea5ac28f2bbc1a4d6fa8c95`, with the same tree as
`a4220db06f441a96d059a5865a3c76a64aabb7c3`. This verifies the selected row at
the tested width. The trailing metadata still needs horizontal scrolling.

## Standard archive columns on Windows Server 2025 x64

The [Windows native artifact](https://github.com/stokaro/arcforge/actions/runs/46910891606/artifacts/15623846062)
completed 61 scenes from the same merge checkout and workspace fixture on
build 26100.33828 at 96 DPI, light appearance. The actual client is 960 × 671
or 900 × 671 because of the runner's desktop size. Both originals include
the Windows caption controls, menu headings, and the ArcForge command strip.

| Original frame | Review |
| --- | --- |
| [960 × 671 text preview](windows-x64-default-columns/01-text-preview.png) | `01-text-preview`. Both side panes are open. Ratio values begin to appear at the viewport edge. The earlier capture with the same fixture and width showed no Ratio column. |
| [900 × 671 compact Outline](windows-x64-default-columns/02-compact-outline.png) | `61-compact-toolbar`. Name and the Kind heading are readable. Guide.txt stays selected and its preview remains above its properties. Ratio lies to the right of the viewport. |

The [real pointer input run](https://github.com/stokaro/arcforge/actions/runs/46910891606/artifacts/15623855760)
shows the Ratio heading and full values during the Inspector collapse as
the Outline gains space. [Before-fix Windows artifact](https://github.com/stokaro/arcforge/actions/runs/46901419936/artifacts/15618175845)

## Standard archive columns at 1280 points on Windows Server 2022 x64

The [wide native capture](https://github.com/stokaro/arcforge/actions/runs/46915650590/artifacts/15626000620)
completed 61 scenes with the same `workspace-demo.zip` fixture on
build 20348.5870 at 96 DPI, light appearance. The [probe source](https://github.com/stokaro/arcforge/tree/17c7aff1e913c77fa14ceb449ee33dd7fb07445e)
adds desktop and window sizing to the capture tools from `89151b1`.
Windows reported a supported 1600 × 1200 display mode before ArcForge launched
and restored the initial mode afterward. This runner uses the standard
Windows caption and menu bar above the command strip.

| Original frame | Review |
| --- | --- |
| [1280 × 800 client](windows-server-2022-default-columns/01-wide-outline.png) | `01-text-preview`. Both side panes are open. All five headings and their values, including Ratio, are legible. The composed PNG measures 1282 × 852 pixels. |
| [900 × 800 client](windows-server-2022-default-columns/02-compact-outline.png) | `61-compact-toolbar`. Short names and the beginning of Modified fit. Guide.txt remains selected and its text preview is readable. Longer filenames can truncate. The composed PNG measures 902 × 852 pixels. |

## Windows 11 at 125 percent

The [Windows 11 ARM64 layout replay at 120 DPI](windows-11-layout-125/README.md)
shows startup, the selected image, and horizontal access to Ratio in both
appearances. The replay measured the DPI of each ArcForge window.
