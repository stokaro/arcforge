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
Extraction completion and archive closure remain pending for these
replays.
