# Wayland keyboard archive workflow

The hosted replays unpacked and checked the Linux x64 package built
from clean main source `21f07ccd3055e8aa7760a85e784909efd897761b`.
They used a nested Wayland desktop at 1× and light appearance.
The workspace was configured at 1040 × 700 points and both original
composed frames are 1600 × 1000 pixels.
[Package artifact](https://github.com/stokaro/arcforge/actions/runs/48113558128/artifacts/16192134721)

Both replays used XTEST keyboard input through the compositor.
The fixture is a synthetic ZIP with `Guide.txt` and `Notes.txt`.
The driver opened the native file chooser, navigated the archive
with the arrow keys, searched and cleared the search, and staged
deletion of `Notes.txt`. It canceled Save As once, confirmed that
the original bytes and the staged removal remained, then saved a
copy. It reopened the saved copy in the same workspace and checked
the remaining entry name, checksum, and bytes.

| Desktop | Original saved state | Exact replay |
| --- | --- | --- |
| GNOME Shell 46, Ubuntu 24.04 x64 | [Saved copy](gnome-save-copy.png) | [Keyboard trace and full frames](https://github.com/stokaro/arcforge/actions/runs/48127741572/artifacts/16197597467) |
| KDE Plasma 6.6.7, Ubuntu 26.04 x64 | [Saved copy](plasma-save-copy.png) | [Keyboard trace and full frames](https://github.com/stokaro/arcforge/actions/runs/48125903102/artifacts/16197925787) |

GNOME reached the extraction form after choosing the destination
from GTK's file list. Plasma reached the native directory chooser.

## Extraction and Close

The complete GNOME Shell 46.0 replay on Ubuntu 24.04.5 used the clean
Linux x64 candidate `1daac7f25d0c65b74d42696fb8dec32b2c23ca48` with
keyboard focus scoped to the extraction form. It ran the preceding
Open, browse, selection, search, staged deletion and Cancel/Save As
sequence before extracting. Tab reached Continue, the native Extract
confirmation ran, and the GTK completion report showed one file and
36 bytes. Return dismissed the report. Ctrl+W closed the archive and
returned focus to the same empty workspace. The driver checked the exact
extracted payload and kept the source and saved ZIP bytes unchanged.
[Completion report](gnome-extraction-complete.png) ·
[Closed workspace](gnome-closed.png) · [Capture provenance](gnome-extraction-replay.json)


The same clean package completed the keyboard-only sequence under KDE
Plasma 6.6.7 on Ubuntu 26.04.1. Return activated the focused Extract action
in the owned native confirmation. The completion report showed one file
and 36 bytes, and Return dismissed it. Ctrl+W cleared the document and
returned focus to the same compositor workspace. The driver verified
the exact 36-byte payload and all archive preservation checks.
[Completion report](plasma-extraction-complete.png) ·
[Closed workspace](plasma-closed.png) · [Capture provenance](plasma-extraction-replay.json)

[GNOME trace and original frames](https://github.com/stokaro/arcforge/actions/runs/48138294939/artifacts/16200604984) ·
[Plasma trace and original frames](https://github.com/stokaro/arcforge/actions/runs/48140306715/artifacts/16205740795)

## Open shortcut during extraction

The complete keyboard-only workflow passed in GNOME Shell 46.0 on
Ubuntu 24.04.5 ARM64 and KDE Plasma 6.6.7 on Ubuntu 26.04.1 ARM64 with the
unpacked package from clean source `9b4ff3e9`. Ctrl+O while Continue
had focus in Extraction Options kept that focus, left the workspace
surface active, and opened no chooser. Return continued through the
native confirmation. Both replays verified 36 extracted bytes, preserved
the original and saved ZIPs, and closed the archive with Ctrl+W.

[GNOME frame](gnome-arm64-extraction-options.png) ·
[Plasma frame](plasma-arm64-extraction-options.png) ·
[Capture provenance and original runs](arm64-extraction-shortcut-replay.json)

The x64 package from the same clean source passed the same sequence on
GNOME Shell 46.0 and Plasma 6.6.7 Wayland at 1×. Both composed frames
show keyboard focus on Continue after Ctrl+O. Both replays verified the
extracted 36 bytes, the saved copy, and source preservation, then closed
the archive.

[GNOME x64 frame](gnome-x64-extraction-options.png) ·
[Plasma x64 frame](plasma-x64-extraction-options.png) ·
[x64 capture provenance](x64-extraction-shortcut-replay.json)
