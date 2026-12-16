# Compound streams and Windows Installer files

ArcForge shows the logical installer paths, table views, and raw streams
side by side. These real windows use the regular read-only file inspector.
Selecting a file with missing media explains how to locate it. The user can
still browse the rest of the installer.

## Reproduce the three scenes

The inputs are in [the fixture directory](../../tests/fixtures/compound/).
The [CFB generator](../../research/compound-fixtures/src/main.rs) uses
`cfb` 0.14.0. The [installer generator](../../research/compound-fixtures/generate_installers.py)
uses msitools. The fixtures contain test text only.

1. Open `storage-v3.cfb` as `Notebook.cfb`. Expand **First** and select
   **plain**. The inspector previews the six bytes `first\n`, identifies
   the CFB directory entry, and shows its original name bytes.
2. Open `embedded.msi` as `Field Notes.msi`. Expand **Files → Field Notes → Docs**
   and select **Guide.txt**. The preview reads “The second file.” and
   the inspector identifies the row as `File.Guide`. **Raw storage** and
   **Tables** remain separate.
3. Open `external.msi` as `Separate media.msi` in a folder without
   `notes.cab`. Select the same path. The message names the missing cabinet
   and suggests Preview. The old text is gone and the file panel stays closed.
   The images stop before a user requests Preview.

## Source and capture

[Native run 49769249985](https://github.com/stokaro/arcforge/actions/runs/49769249985)
used a clean checkout of `4dcaf7f5bb2f3fa6a41e67ce7c97520113bdc3e3`.
Only its temporary workflow differs from the application at
`39e1ae3db33158bc243f15625e7b58203ce9b6e5`. The [capture procedure](../../docs/native-captures.md)
uses the pinned toolchain and a debug build of the actual egui/Glow
desktop window. Build with
`cargo build --locked --target "$TARGET" -p arcforge --features native-capture`,
adding `-p arcforge-alert-gtk` on Linux. Run
`cargo xtask gui-capture --target "$TARGET" --directory "$OUTPUT"`
in the corresponding native desktop session. The Windows job prepares its
software OpenGL driver first. Linux uses the isolated X11 capture script.

All nine PNGs are the original files from the run, in light appearance
at 1×. The temporary file list and its scroll position can vary. The
first Linux capture truncated the list of table names following the
File key. The inspector now shows the key alone. I checked the selection,
key, preview, side panel boundaries, and missing cabinet message in each
new set. The longer instruction wraps in the narrower inspector. The
byte comparisons and source checks have separate automated tests.

## macOS 26, Apple silicon

`aarch64-apple-darwin`, 1280 × 800. The window capture includes the AppKit toolbar and title bar.

![Compound stream on macOS 26](aarch64-apple-darwin/01-compound-stream.png)

![Embedded file on macOS 26](aarch64-apple-darwin/02-installer-file.png)

![Missing cabinet on macOS 26](aarch64-apple-darwin/03-installer-media.png)

## Windows Server 2025, x64

`x86_64-pc-windows-msvc`, 962 × 641. The native window frame surrounds a 960 × 640 client area.

![Compound stream on Windows Server 2025](x86_64-pc-windows-msvc/01-compound-stream.png)

![Embedded file on Windows Server 2025](x86_64-pc-windows-msvc/02-installer-file.png)

![Missing cabinet on Windows Server 2025](x86_64-pc-windows-msvc/03-installer-media.png)

## Ubuntu 24.04, x64

`x86_64-unknown-linux-gnu`, 1280 × 800 client area on Xvfb with Openbox and Mesa. The framebuffer excludes the window manager's title bar and frame.

![Compound stream on Ubuntu 24.04](x86_64-unknown-linux-gnu/01-compound-stream.png)

![Embedded file on Ubuntu 24.04](x86_64-unknown-linux-gnu/02-installer-file.png)

![Missing cabinet on Ubuntu 24.04](x86_64-unknown-linux-gnu/03-installer-media.png)
