# The warning before a change of an app's archive

`app.asar` holds the program of an Electron app. The app or the system can
compare the archive with a checksum or signature that is stored elsewhere, and
ArcForge cannot update those. The first save over such an archive asks (#1039).

## Reproduce the scene

Copy [app.asar](../../tests/fixtures/asar/app.asar), which belongs to no app,
to a folder of its own. Open it, delete `main.js` and choose Save. The fixture
contains test data only.

## Source and capture

[Run 51736157831](https://github.com/stokaro/arcforge/actions/runs/51736157831) recorded scene 164 at `d8dc723ce`. The
[capture procedure](../../docs/native-captures.md) uses the pinned toolchain
and a debug build of the desktop application. All three PNGs are the original
files, in light appearance at 1×.

I checked the text, the three buttons and that Cancel is the default on macOS
and Windows. On Linux, Save has the color of a destructive action.

## macOS 26, Apple silicon

`aarch64-apple-darwin`, 260 × 368. The AppKit alert.

![The warning on macOS 26](aarch64-apple-darwin/01-app-archive-change.png)

## Windows Server 2025, x64

`x86_64-pc-windows-msvc`, 352 × 194. The Win32 task dialog with its native frame.

![The warning on Windows Server 2025](x86_64-pc-windows-msvc/01-app-archive-change.png)

## Ubuntu 24.04, x64

`x86_64-unknown-linux-gnu`, 382 × 245. The GTK dialog on Xvfb with Openbox. The image excludes the title bar and frame of the window manager.

![The warning on Ubuntu 24.04](x86_64-unknown-linux-gnu/01-app-archive-change.png)
