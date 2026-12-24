# An extraction with files that could not be read

A file of an archive can be missing, or its data can have a method that
ArcForge does not read. The other files are extracted, and the report says
that some were not, how many, and why.

## Reproduce the scene

Copy `v1_dir.vpk` and `v1_000.vpk` from
[the test archives of the Valve format](../../research/game-archives/fixtures)
as `Field kit_dir.vpk` and `Field kit_000.vpk`, and leave out `v1_001.vpk`.
Open `Field kit_dir.vpk` and extract all of it into a new folder. Two files
are written. The two others have their data in the missing file. The archives
contain test data only.

## Source and capture

[Run 51585523684](https://github.com/stokaro/arcforge/actions/runs/51585523684)
recorded scene 163 at `dd7f56ef1`. The
[capture procedure](../../docs/native-captures.md) uses the pinned toolchain
and a debug build of the desktop application. All three PNGs are the original
files, in light appearance at 1×. The long path is a folder of the CI run.

I checked the heading, the counts, the name of the missing file and the
default button in each image. Only Windows has a warning icon. macOS shows the
icon of the application in such alerts, and GNOME shows none.

## macOS 26, Apple silicon

`aarch64-apple-darwin`, 260 × 380. The AppKit alert.

![The report on macOS 26](aarch64-apple-darwin/01-unread-files.png)

## Windows Server 2025, x64

`x86_64-pc-windows-msvc`, 360 × 269. The Win32 task dialog with its native frame.

![The report on Windows Server 2025](x86_64-pc-windows-msvc/01-unread-files.png)

## Ubuntu 24.04, x64

`x86_64-unknown-linux-gnu`, 381 × 347. The GTK dialog on Xvfb with Openbox. The image excludes the title bar and frame of the window manager.

![The report on Ubuntu 24.04](x86_64-unknown-linux-gnu/01-unread-files.png)
