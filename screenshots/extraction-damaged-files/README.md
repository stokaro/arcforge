# An extraction from a damaged archive

A damaged file no longer stops an extraction. It is left out, the other files
are extracted, and the report names the damaged one with the reason. When the
archive ends too early, the report says where.

## Reproduce the scene

Copy [method1.arj](../../tests/fixtures/arj/method1.arj) as `Field notes.arj`,
change one byte in the data of its second file, `noise.bin`, and cut off the last
45 bytes. Open it and extract all of it into a new folder. One file is written.
The archive contains test data only.

## Source and capture

[Run 51783680320](https://github.com/stokaro/arcforge/actions/runs/51783680320)
recorded scene 168 at `1b340c103`. The
[capture procedure](../../docs/native-captures.md) uses the pinned toolchain
and a debug build of the desktop application. All three PNGs are the original
files, in light appearance at 1×. The long path is a folder of the CI run.

I checked the heading, the counts, the name of the damaged file, the reason, the
note about the end of the archive and the default button in each image. Only
Windows has a warning icon. macOS shows the icon of the application in such
alerts, and GNOME shows none.

## macOS 26, Apple silicon

`aarch64-apple-darwin`, 260 × 406. The AppKit alert.

![The report on macOS 26](aarch64-apple-darwin/01-damaged-files.png)

## Windows Server 2025, x64

`x86_64-pc-windows-msvc`, 360 × 284. The Win32 task dialog with its native frame.

![The report on Windows Server 2025](x86_64-pc-windows-msvc/01-damaged-files.png)

## Ubuntu 24.04, x64

`x86_64-unknown-linux-gnu`, 390 × 364. The GTK dialog on Xvfb with Openbox. The image excludes the title bar and frame of the window manager.

![The report on Ubuntu 24.04](x86_64-unknown-linux-gnu/01-damaged-files.png)
