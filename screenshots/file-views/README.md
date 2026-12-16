# File previews in installers and archives

Open the input, expand the folders in **Outline** and select the entry
shown below. Leave **File** selected in the inspector. Wait for the
preview to match the row before recording it. The scene numbers refer
to the [capture procedure](../../docs/native-captures.md).

| Scene and file name | Entry | Visible result |
| --- | --- | --- |
| 135 · [Gallery.dll](../../tests/fixtures/object-views/bitmap.bin) | `Converted/BITMAP/103/1033.bmp` | The inspector displays a blue square. The original bitmap resource remains in **Resources**. |
| 136 · [Paper Setup.exe](../../tests/fixtures/nsis/solid-lzma.bin) | `Read me.txt` | “These are original test files.” appears next to the original instruction offset. |
| 137 · [Journal Setup.exe](../../tests/fixtures/inno/solid-zip.bin) | `Notes.txt` | “Original test material.” appears with the modification time and verification result. |
| 138 · [Swatches.aar](../../tests/fixtures/apple-archive/linked.aar) | `Documents/Notes.txt` | “Blue color” appears and **Shortcut** is listed as a symbolic link. |
| 139 · [Swatches.pkg](../../tests/fixtures/apple-archive/example.pkg) | `Example/Documents/Notes.txt` | The same text appears below **Example**, separately from **Package Data**. |
| 140 · [Records.fv](../../tests/fixtures/firmware/nested.fv) | `Files/001/Sections/001/Decoded/001/Data.bin` | The preview reads “One record.” The selected row shows **Data.bin** and its sibling **Section.bin** is still visible. |
| 141 · [Addresses.hex](../../tests/fixtures/firmware/sparse.ihex) | `Data/0xFFFFFE00.bin` | “offset two” appears. The two ranges have separate entries despite the gap between them. |

## Inputs and recording

All files use original test data. Recreate them with the
[LLVM resource generator](../../research/object-fixtures/generate.py),
[NSIS](../../research/installer-fixtures/nsis.py) and
[Inno Setup](../../research/installer-fixtures/inno.py) fixture scripts,
[Apple Archive generator](../../research/apple-fixtures/generate.py) and
[firmware generator](../../research/firmware-fixtures/generate.py).
The [installer notes](../../docs/installer-files.md) explain how the
scripts retain the payload and replace the executable stub.
Opening a file in ArcForge does not launch an installer.

[Run 49847944376](https://github.com/stokaro/arcforge/actions/runs/49847944376)
recorded `cc937fbfa2f7989867789f0e6e4c53e4d0b4a0ee`. The temporary
workflow was the only change from application commit
`b63d8c4713d7262d4d53847ac383478e436a4435`. The jobs used Rust 1.100.1
and the debug build of the desktop application. Use
`cargo build --locked --target "$TARGET" -p arcforge --features native-capture`
and `cargo xtask gui-capture --target "$TARGET" --directory "$OUTPUT"`
in a desktop session. On Windows, prepare the capture driver and run
`scripts/run_windows_native_desktop.ps1 -Check Capture -Output "$env:OUTPUT"`.
On Linux, use `bash scripts/run_linux_gui_capture.sh --target "$TARGET" --directory "$OUTPUT"`.

All 21 PNGs come directly from the run, with light appearance, 1× scale and
100% UI zoom. The readiness records identify the format, selected path and
preview image size or exact text. Two more frames render before capture.
The list of temporary files and its scroll position can vary.

## Visual review

The first compact capture left only a dot in the selected UEFI row on
Windows and part of the name on Linux. Limiting the indent of the entire
tree makes **Data.bin** readable without moving the disclosure buttons
when the user scrolls. In the Apple Archive and package scenes,
**Modified** reserved a full timestamp even for archives with no dates.
Automatic sizing now measures the dates when it can check every row.
Larger lists still reserve space for dates outside the sample.

The toolbar, selection and inspector line up on all three platforms.
The selected filenames and **Ratio** heading fit at the recorded widths.
Long checksums, paths and secondary details can end in an ellipsis.
The inspector shows the selected name and preview independently.
These captures exercise the light theme at 1× only.

## macOS 26, Apple silicon

AppKit window with the native toolbar and title bar. Metal at 1280 × 800.

![Converted bitmap on macOS 26](aarch64-apple-darwin/01-resource-bitmap.png)

![NSIS file on macOS 26](aarch64-apple-darwin/02-nsis-file.png)

![Inno Setup file on macOS 26](aarch64-apple-darwin/03-inno-file.png)

![Apple Archive member on macOS 26](aarch64-apple-darwin/04-apple-archive-file.png)

![macOS package member on macOS 26](aarch64-apple-darwin/05-apple-package-file.png)

![UEFI section on macOS 26](aarch64-apple-darwin/06-uefi-section.png)

![Intel HEX address range on macOS 26](aarch64-apple-darwin/07-hex-address-range.png)

## Windows Server 2025, x64

Native window at 962 × 641, including the frame around a 960 × 640 client. Glow with the CI software OpenGL driver.

![Converted bitmap on Windows Server 2025](x86_64-pc-windows-msvc/01-resource-bitmap.png)

![NSIS file on Windows Server 2025](x86_64-pc-windows-msvc/02-nsis-file.png)

![Inno Setup file on Windows Server 2025](x86_64-pc-windows-msvc/03-inno-file.png)

![Apple Archive member on Windows Server 2025](x86_64-pc-windows-msvc/04-apple-archive-file.png)

![macOS package member on Windows Server 2025](x86_64-pc-windows-msvc/05-apple-package-file.png)

![UEFI section on Windows Server 2025](x86_64-pc-windows-msvc/06-uefi-section.png)

![Intel HEX address range on Windows Server 2025](x86_64-pc-windows-msvc/07-hex-address-range.png)

## Ubuntu 24.04, x64

Glow with Mesa software rendering in an Xvfb session running Openbox. These 1280 × 800 client frames exclude the window manager's title bar and frame.

![Converted bitmap on Ubuntu 24.04](x86_64-unknown-linux-gnu/01-resource-bitmap.png)

![NSIS file on Ubuntu 24.04](x86_64-unknown-linux-gnu/02-nsis-file.png)

![Inno Setup file on Ubuntu 24.04](x86_64-unknown-linux-gnu/03-inno-file.png)

![Apple Archive member on Ubuntu 24.04](x86_64-unknown-linux-gnu/04-apple-archive-file.png)

![macOS package member on Ubuntu 24.04](x86_64-unknown-linux-gnu/05-apple-package-file.png)

![UEFI section on Ubuntu 24.04](x86_64-unknown-linux-gnu/06-uefi-section.png)

![Intel HEX address range on Ubuntu 24.04](x86_64-unknown-linux-gnu/07-hex-address-range.png)
