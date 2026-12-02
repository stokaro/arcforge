# Archive table and Files sidebar on macOS


- [macOS 26, text preview](macos-26/01-text-preview-native-window.png)
- [macOS 26, image preview](macos-26/02-image-preview-native-window.png)
- [Windows x64, text preview](windows-x64/01-text-preview.png)
- [Windows x64, image preview](windows-x64/02-image-preview.png)
- [Windows x64, dark appearance with staged changes](windows-x64/41-dark-staged-changes.png)
- [Linux x64, text preview](linux-x64/01-text-preview.png)
- [Linux x64, image preview](linux-x64/02-image-preview.png)
- [Linux x64, dark appearance with staged changes](linux-x64/41-dark-staged-changes.png)

These captures use ArcForge's production Glow renderer and the original
`workspace-demo.zip` fixture from `scripts/generate_ui_fixture.py --images`.
The [CI run](https://github.com/stokaro/arcforge/actions/runs/46761031412)
built source `71bb2fad683ca0954d487cbb895d52ac960f9c29` with the same tree
(`086e37ff34b7317a3b1449f9de9143d36591a23f`) as PR head `5965ae7`.
Run `cargo xtask gui-capture --directory target/native-gui/local-review` to
replay the scenes on a native desktop. Open
`Documents/Guide.txt` for the text preview. In the image scene, the replay
has staged a rename to `Handbook.txt` and selected `Photos/Color-study.png`.
Wait for CRC32 verification in both scenes.

The macOS 26.7.2 ARM64 runner recorded the AppKit window at 1280 × 800 pt
and 1× in light appearance. The original WindowServer PNGs include the
native toolbar, the Files search and refresh controls, the path bar, and the
Inspector backing. The run timed out at the filename-conflict scene after
saving the two preview windows. [macOS capture artifact](https://github.com/stokaro/arcforge/actions/runs/46761031412/artifacts/15546973627)

The Windows Server 2025 x64 runner (build 26100.33828) recorded opaque 1024 × 768 client
pixels at 1× and completed its capture sequence. These frames exclude OS
window chrome. At this width, the Kind column clips, Ratio starts outside the
visible table, and the final Files footer control wraps. Text and image
previews and the dark Inspector remain readable.
[Windows capture artifact](https://github.com/stokaro/arcforge/actions/runs/46761031412/artifacts/15549496655)

The Ubuntu 24.04 x64 runner recorded opaque 1280 × 800 client pixels at 1×
and completed its capture sequence. These frames exclude OS window chrome.
The right edge of the Ratio column is clipped at this width with both panes
open. The text, image, and dark preview appear against their rendered
Inspector backgrounds. The dark scene on both platforms shows the staged-changes filter.
[Linux capture artifact](https://github.com/stokaro/arcforge/actions/runs/46761031412/artifacts/15549240064)

Earlier macOS 27.2.1 diagnostic PNGs omitted the AppKit backing and made the
Inspector transparent. Their scene descriptions remain below for replay.
Light and dark full-window captures of those exact macOS 27 scenes remain
unverified.

During interactive macOS testing before the divider and Files changes,
clicking **Size** twice showed descending sizes and preserved the folder
outline. Right-clicking a heading opened the native column menu. **View >
Large List Icons** enlarged the list icons and rows. The AppKit path control
showed a selected file's nested path. Files pagination was tested against
temporary directories. The test exceeded the first 512-entry page and checked
that the earlier results stayed visible while the next scan ran.

## Files footer

Commit `50b8599` places the native search field and refresh button in a
reserved Files footer row. A macOS regression verifies the row, the initial
disabled refresh action, query isolation from archive search, clearing, and
removal of the row after collapse. The packaged app opened a 1280 × 800 point
window on the same macOS host. The macOS 26 text and image captures above show the AppKit footer controls.

## Folders First, manual widths, and Information

For the manual-width scene, create `table-demo.zip` with
`python3 scripts/generate_ui_fixture.py table-demo.zip --utc-only --file-types`
and open it in Outline. Enable **Folders First** and drag the **Name** divider to a width
of 140 pt. Select `README.txt` and open **Information** once the preview
verifies the file. The temporary capture runner loaded saved manual widths,
selected the row, and waited for its verified preview. **Source** is above
**Image.png**, the shorter Name column leaves the remaining space after
Ratio, and CRC32 appears beneath Archive metadata.

The macOS `cargo xtask check` passed. Tests cover both sort directions,
the trailing movement in the divider release frame, reapplying manual
widths, deselection through Files and modifier-click, the checksum in
Information, and synthesized Back and Forward inputs. The native path
action compiles against the AppKit SDK. The manual-width replay used synthesized input. Physical mouse and AppKit
path clicks were outside that replay.

## Files footer spacing and context menu

Open the `table-demo.zip` fixture and leave the Files pane open to reproduce
the footer layout. Pin a synthetic folder to replay the context menu. The
macOS pane inset and footer margins put the bottom toolbar 8 pt closer to
the window edge. A capture of the Files context menu remains pending. The
macOS check covers right-click on
both Files row types, preserving selection when opening the menu, choosing
**Show Archive Info**, and the Launch Services application list. A focused
AppKit probe recorded the physical mouse's separate horizontal swipe events.

## Selected row during a compact resize

The [original AppKit evidence](https://github.com/stokaro/arcforge/actions/runs/46920886404/artifacts/15627063147)
comes from macOS 26.7.2 (25G332) ARM64, light appearance, on a 1× display.
The Glow application was built by `cargo xtask gui-capture --target
aarch64-apple-darwin` from clean checkout `6ee07b1e679476acf1ab0b57d212668e72a12020`.
Its tree is identical to `7a963f5c4dfac20347f92a030aa0ee3f4c82d74c`.
The native window screenshots include the actual AppKit title band and controls.

Create the fixture with `python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`.
Open it, expand `Documents`, and select `Guide.txt` in the active Outline window. Wait
for the verified text preview with both side panes open.

| Original frame | Steps and readable state |
| --- | --- |
| [1280 × 800 at 1×](compact-selection/01-wide.png) | Check the selected file and all five default headings before resizing. |
| [900 × 800 at 1×](compact-selection/02-compact.png) | Narrow the same window and keep the selection. The blue highlight spans the visible row and the white filename remains readable. |
| [900 × 800 at 2× app zoom](compact-selection/03-compact-zoom.png) | Increase application zoom and check the same row and Inspector title. The Inspector controls wrap within the narrow pane. |

Before the fix, the narrow window retained the file icon and Inspector preview
while the highlight and filename disappeared from the table. The hosted A/B
recorded the same selection and viewport with both fill geometries.
[Before and after capture run](https://github.com/stokaro/arcforge/actions/runs/46917323076)

The same clean checkout exercised the selected `Guide.txt` row on Windows
and Linux in the light appearance at 1×. Files and Inspector are open in both
frames. The highlight ends at the Outline viewport and the preview remains
readable above its file properties.

| Original frame | Environment |
| --- | --- |
| [Linux x64 compact client](compact-selection/04-linux-x64-client.png) | 900 × 800 client pixels on Ubuntu 24.04 with Xvfb, Openbox, and Mesa software OpenGL. The frame excludes window decorations. [Capture artifact](https://github.com/stokaro/arcforge/actions/runs/46920886404/artifacts/15631146125) |
| [Windows Server 2025 x64 compact window](compact-selection/05-windows-x64-native-window.png) | 902 × 672 composed pixels at 96 DPI, build 26100.33828. The frame includes the native caption buttons and menu. [Capture artifact](https://github.com/stokaro/arcforge/actions/runs/46920886404/artifacts/15629277541) |
