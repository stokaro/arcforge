# Archive path bar

The path bar shows the archive, the parent folders, and the selected filename.
Click a parent once to open it. Click the archive name once to return to the root.

## macOS

[Selected file in the native window](macos-26-arm64/01-selected-file.png)
shows `workspace-demo.zip › Documents › Guide.txt` in the AppKit path bar.
The toolbar, outline selection, and text preview are visible together.

The capture was produced by `cargo xtask gui-capture --target aarch64-apple-darwin`
on macOS 26 ARM64. GitHub used merge commit
`fd779cd780a35f5afa8181725e262f6e1f868e96`, whose tree matches the tested
source `b9c4c84446d879d3b35711581f6fa97ea35634c0`. The 1280 × 800 light PNG
is the original `01-text-preview-native-window.png`, with AppKit chrome
and 1× app and display scale. [macOS workflow](https://github.com/stokaro/arcforge/actions/runs/47204726448)

## Windows and Linux

Both desktop replays checked out `b9c4c84446d879d3b35711581f6fa97ea35634c0` and built ArcForge with
`cargo build --locked --target "$TARGET" -p arcforge`. Its
[driver](https://github.com/stokaro/arcforge/blob/844464c1bec6b38aa4acd65b61992bae8f7d184a/scripts/check_native_archive_path.py)
creates `ArchiveCrumb.zip` with `RootMarker.txt`, `CrumbParent/ParentMarker.txt`,
and `CrumbParent/CrumbBranch/LeafMarker.txt`. It opens the two folders,
selects the leaf, clicks `CrumbParent` once, and clicks `ArchiveCrumb.zip`
once. The driver requires the expected row and path text at each stop and
checks that the source ZIP bytes stay unchanged. [Openbox replay](https://github.com/stokaro/arcforge/actions/runs/47204819985) · [Windows replay](https://github.com/stokaro/arcforge/actions/runs/47205811706)

| State | Visible result | Windows | Openbox X11 |
| --- | --- | --- | --- |
| Nested file selected | The path shows both parents and `LeafMarker.txt`. The Inspector shows the text preview. | [Capture](windows-x64/01-selected-nested-file.png) | [Capture](linux-x64-openbox/01-selected-nested-file.png) |
| One click on `CrumbParent` | The table shows `ParentMarker.txt` and `CrumbBranch`. The path ends at `CrumbParent` and the Inspector shows Archive info. | [Capture](windows-x64/02-after-one-parent-click.png) | [Capture](linux-x64-openbox/02-after-one-parent-click.png) |
| One click on the archive name | The table shows `RootMarker.txt` and `CrumbParent`. The path shows the archive name. | [Capture](windows-x64/03-after-one-root-click.png) | [Capture](linux-x64-openbox/03-after-one-root-click.png) |

Windows Server 2025 x64 ran at 96 DPI with Mesa software OpenGL. The 946 × 652
light captures include the DWM title bar. The first frame comes from the
earlier replay of the same source, where the preview had finished loading.
At this width the Ratio heading is partly clipped. [Earlier Windows capture](https://github.com/stokaro/arcforge/actions/runs/47204819985)

Linux ran on Ubuntu 24.04 x64 with Openbox on Xvfb at 96 DPI and Mesa software
OpenGL. The 944 × 620 light captures show the X11 client area. At this compact
width the header path and the rightmost columns shorten while the selected
path fits in the bar. The path replay here covers Openbox X11.
