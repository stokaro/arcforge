# Classic Mac files

A BinHex file holds one file with its name, resource fork, type and creator.
ArcForge opens it and shows the file inside. The `._` item beside it holds
the Mac metadata.

## Reproduce the scene

Copy [binhex.hqx](../../tests/fixtures/mac-files/binhex.hqx) as `Resume.hqx`
and open it. Select `Résumé 1.txt` and choose **Info**. The list has two rows:

| Item | Size | Kind |
| --- | --- | --- |
| `._Résumé 1.txt` | 467 B | AppleDouble file |
| `Résumé 1.txt` | 406 B | Plain text |

Info names the envelope, BinHex 4.0, and says that ArcForge does not save
this format. The fixture contains test text only. The
[reader guide](../../docs/mac-files.md) describes all four formats.

## Source and capture

[Run 51419972198](https://github.com/stokaro/arcforge/actions/runs/51419972198)
recorded scene 161 at `ab7acbe64`. Later commits of the pull request change
file name rules and error texts, not this view. The
[capture procedure](../../docs/native-captures.md) uses the pinned toolchain
and a debug build of the desktop application. All three PNGs are the original
files, in light appearance at 1×. The folders in the Files list belong to the
capture and can vary.

I checked the two rows, the accented name, the selection, the path bar and
the Info rows in each image. The **Checks** value is longer than its row and
ends with an ellipsis on all three systems.

## macOS 26, Apple silicon

`aarch64-apple-darwin`, 1280 × 800. The window capture includes the AppKit toolbar and title bar.

![A BinHex file on macOS 26](aarch64-apple-darwin/01-binhex.png)

## Windows Server 2025, x64

`x86_64-pc-windows-msvc`, 962 × 641. The native window frame surrounds a 960 × 640 client area.

![A BinHex file on Windows Server 2025](x86_64-pc-windows-msvc/01-binhex.png)

## Ubuntu 24.04, x64

`x86_64-unknown-linux-gnu`, 1280 × 800 client area on Xvfb with Openbox and Mesa. The framebuffer excludes the window manager's title bar and frame.

![A BinHex file on Ubuntu 24.04](x86_64-unknown-linux-gnu/01-binhex.png)
