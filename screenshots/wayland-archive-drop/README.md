# Archive drag-out on Wayland

These are original whole-output captures from the [native Wayland replay](https://github.com/stokaro/arcforge/actions/runs/49084025024/artifacts/16663463625). ArcForge source `e3918e89fbd786af75e9b929fa42c88a73d19c7c` built with the locked Winit source `c06173c27ee171c6ddfc52f8c2ae7616432acf11` on Ubuntu 24.04 x64. Sway 1.9 hosted the two Wayland clients inside an isolated virtual display. The Wayland output was 1024 × 768 at 1×. The workspace and apps used their light appearance.

The [replay script](../../probe/check-arcforge-wayland-drop.sh) generates the fixture ZIP from synthetic text and folder names. It checks the original archive, the negotiated Copy action, exact output paths and bytes, and the lack of new staging or destination output after cancellation. A separate editor scenario checks actual Mousepad save and recovery against an independent ZIP reader.

| Frame | What to inspect |
| --- | --- |
| [Second copy to Nautilus](01-copy-to-nautilus.png) | Nautilus shows only the copied `Project café` folder and `Release notes.txt` file. The same selection remains in ArcForge after the canceled gesture and second successful drop. |
| [Recover the edited copy](02-recover-an-editor-save.png) | The GTK recovery alert offers **Update in Archive** for the file saved in Mousepad after ArcForge quit. |

The captures verify the drop and recovery states under Sway and Nautilus. Desktop appearance or drag behavior under other compositors is outside this run.
