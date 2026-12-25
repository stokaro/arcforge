# Messages exported from a damaged Outlook file

**Archive > Export as EML…** writes the messages of an Outlook file as files for
other mail programs. When a part of the file is damaged, the messages are still
written, and the report names what is not in them (#1043).

## Reproduce the scene

Copy [export.pst](../../tests/fixtures/outlook/export.pst) as `Field mail.pst`
and invert one byte of the picture `image2.png`, as the capture harness does.
Open it, select the folder Inbox and choose **Export as EML…**. The fixture has
invented messages only.

## Source and capture

[Run 51736157831](https://github.com/stokaro/arcforge/actions/runs/51736157831) recorded scene 165 at `d8dc723ce`. The
[capture procedure](../../docs/native-captures.md) uses the pinned toolchain
and a debug build of the desktop application. All three PNGs are the original
files, in light appearance at 1×.
The macOS image shows the whole window, because the alert is a sheet.

I checked the count, the name of the message and of the picture, and the reason
in each image. The other sheets of macOS show the icon of the application, and
Windows shows a warning icon.

## macOS 26, Apple silicon

`aarch64-apple-darwin`, 1280 × 800. An AppKit sheet over the archive window.

![The report on macOS 26](aarch64-apple-darwin/01-message-export-report.png)

## Windows Server 2025, x64

`x86_64-pc-windows-msvc`, 352 × 200. The Win32 task dialog with its native frame.

![The report on Windows Server 2025](x86_64-pc-windows-msvc/01-message-export-report.png)

## Ubuntu 24.04, x64

`x86_64-unknown-linux-gnu`, 359 × 252. The GTK dialog on Xvfb with Openbox. The image excludes the title bar and frame of the window manager.

![The report on Ubuntu 24.04](x86_64-unknown-linux-gnu/01-message-export-report.png)
