# A double-click on an archive that another app opens

An `.xapk` or `.apk` file is an archive, and other programs open it too. A
double-click on one inside an archive asks what to do (#1057).

## Reproduce the scene

Put `Weather.xapk`, any ZIP with this name, and a text file in a ZIP. Open the
ZIP and double-click `Weather.xapk`. The question comes when an application for
`.xapk` files is installed. The runners have none, so the scene names one, App
Player, that opens nothing.

## Source and capture

[Run 51736157831](https://github.com/stokaro/arcforge/actions/runs/51736157831) recorded scene 167 at `d8dc723ce`. The
[capture procedure](../../docs/native-captures.md) uses the pinned toolchain
and a debug build of the desktop application. All three PNGs are the original
files, in light appearance at 1×.

I checked the names of the file and of the application, the text for both
choices, and that **Open as Archive** is the default.

## macOS 26, Apple silicon

`aarch64-apple-darwin`, 260 × 340. The AppKit alert.

![The question on macOS 26](aarch64-apple-darwin/01-open-choice.png)

## Windows Server 2025, x64

`x86_64-pc-windows-msvc`, 404 × 179. The Win32 task dialog with its native frame.

![The question on Windows Server 2025](x86_64-pc-windows-msvc/01-open-choice.png)

## Ubuntu 24.04, x64

`x86_64-unknown-linux-gnu`, 531 × 299. The GTK dialog on Xvfb with Openbox. The image excludes the title bar and frame of the window manager.

![The question on Ubuntu 24.04](x86_64-unknown-linux-gnu/01-open-choice.png)
