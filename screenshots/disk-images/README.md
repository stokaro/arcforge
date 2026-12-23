# Disk images and file systems

Open the named image. For scenes 143 and 144, use **Open as Archive** on
`Logical disk.img`, then on `Partition 1.img`. Select the entry in **Outline**.
Choose **Info** for the GPT partition and **File** for the seven text previews.
For scene 160, use **Open as Archive** on `Logical disk.img`, choose **Info**
and then **APFS snapshots** in the menu of its card.
The [capture procedure](../../docs/native-captures.md) lists the steps for
each scene. The [reader guide](../../docs/disk-images.md) describes the
supported variants and their limits.

| Scene and file name | Entry | Visible result |
| --- | --- | --- |
| 142 · [Field disk.img](../../tests/fixtures/disk/gpt-4096.img) | `Partition 2 - Files.img` | The table selects the second 32 KiB partition. Info shows the 4 KiB sector size. |
| 143 · [Station.qcow2](../../tests/fixtures/disk/qcow2-v3.img.gz) | `Documents/Field notes.txt` | The FAT12 file in a QCOW2 guest reads “Blue notes.” |
| 144 · [Field Notes.dmg](../../tests/fixtures/disk/udzo.dmg) | `Documents/Field notes.txt` | The FAT12 file inside the zlib-compressed DMG reads “Blue notes.” |
| 145 · [Cards.exfat](../../tests/fixtures/disk/exfat.img.gz) | `Cards/Card.txt` | The exFAT file reads “A blue card.” |
| 146 · [Field notes.ntfs](../../tests/fixtures/disk/ntfs.img.gz) | `Field notes.txt` | A resident NTFS file reads “Blue notes.” The larger **Palette.bin** has its own row. |
| 147 · [Archive.ext4](../../tests/fixtures/disk/ext4-1024.img.gz) | `Cards/Field notes.txt` | The ext4 file reads “Blue notes.” |
| 148 · [Samples.sqfs](../../tests/fixtures/disk/fragment.sqfs) | `Notes/Blue.txt` | A file sharing a SquashFS fragment reads “Blue notes.” |
| 149 · [Guides.cramfs](../../tests/fixtures/disk/big.cramfs) | `Guide.txt` | A file in a big-endian CramFS image reads “Read the field notes.” |
| 160 · [Field Kit.dmg](../../tests/fixtures/disk/apfs-snapshots.dmg) | `com.apple.TimeMachine.2026-12-23-160933.local.img` | Each of the two snapshots is a disk image with its own date. Info says that newer files and other volumes in it are hidden, not erased. |

## Inputs and recording

All images contain original test data. The [fixture scripts](../../research/disk-fixtures/)
build the partition tables, virtual disks, DMGs and file systems. Decompress
each `.gz` fixture before opening the file under the name above. The capture
driver checks that the inputs are unchanged.

[Run 49925474599](https://github.com/stokaro/arcforge/actions/runs/49925474599)
recorded `ced3fd8f24fb4b8bea89164079ead53449669107`. The temporary
workflow was the only change from application commit
`cf19a531331b74b25e5d32bed3a809754a63632b`. The jobs used Rust 1.100.1
and the debug build of the desktop application. Use
`cargo build --locked --target "$TARGET" -p arcforge --features native-capture`
and `cargo xtask gui-capture --target "$TARGET" --directory "$OUTPUT"`
in a desktop session. On Windows, prepare the capture driver and run
`scripts/run_windows_native_desktop.ps1 -Check Capture -Output "$env:OUTPUT"`.
On Linux, use `bash scripts/run_linux_gui_capture.sh --target "$TARGET" --directory "$OUTPUT"`.

[Run 51396424811](https://github.com/stokaro/arcforge/actions/runs/51396424811)
recorded scene 160 at
`4770cf766a6b21efb37be377a46c93d776fe1fb9`. The sentence “APFS snapshots does not
support saving” in these three images now reads “ArcForge does not support
saving for APFS snapshots”.

The 27 original PNGs show a light appearance at 1× and 100% UI zoom.
The readiness records specify the reader, enclosing entries, selected path
and size, inspector tab and exact text. At least two more frames render
before capture. Temporary filenames and scroll positions may vary.

## Visual review

In the [first recording](https://github.com/stokaro/arcforge/actions/runs/49919187240),
**Modified** took space from both partition names on Windows and Linux.
With automatic widths, the two names now fit on all three desktops and
the date column keeps its heading. Dated file rows still show the time.
The toolbar, outline and inspector stay aligned, with the selected file's
text above its properties. The nested examples show both enclosing entries
in the path bar. A compact inspector still shortens long values such as
the disk GUID on Windows and the validation summary on macOS.

## macOS 26, Apple silicon

AppKit window with the native toolbar and title bar. Metal at 1280 × 800.

![GPT partition details on macOS 26](aarch64-apple-darwin/01-gpt-partition.png)

![FAT12 text inside QCOW2 on macOS 26](aarch64-apple-darwin/02-qcow-inside.png)

![FAT12 text inside a compressed DMG on macOS 26](aarch64-apple-darwin/03-dmg-inside.png)

![An exFAT card on macOS 26](aarch64-apple-darwin/04-exfat-file.png)

![A resident NTFS text file on macOS 26](aarch64-apple-darwin/05-ntfs-file.png)

![An ext4 text file on macOS 26](aarch64-apple-darwin/06-ext4-file.png)

![A shared SquashFS fragment on macOS 26](aarch64-apple-darwin/07-squash-file.png)

![A big-endian CramFS text file on macOS 26](aarch64-apple-darwin/08-cram-file.png)

![The snapshots of an APFS disk image on macOS 26](aarch64-apple-darwin/09-apfs-snapshots.png)

## Windows Server 2025, x64

Native window at 962 × 641, including the frame around a 960 × 640 client. Glow with the CI software OpenGL driver.

![GPT partition details on Windows Server 2025](x86_64-pc-windows-msvc/01-gpt-partition.png)

![FAT12 text inside QCOW2 on Windows Server 2025](x86_64-pc-windows-msvc/02-qcow-inside.png)

![FAT12 text inside a compressed DMG on Windows Server 2025](x86_64-pc-windows-msvc/03-dmg-inside.png)

![An exFAT card on Windows Server 2025](x86_64-pc-windows-msvc/04-exfat-file.png)

![A resident NTFS text file on Windows Server 2025](x86_64-pc-windows-msvc/05-ntfs-file.png)

![An ext4 text file on Windows Server 2025](x86_64-pc-windows-msvc/06-ext4-file.png)

![A shared SquashFS fragment on Windows Server 2025](x86_64-pc-windows-msvc/07-squash-file.png)

![A big-endian CramFS text file on Windows Server 2025](x86_64-pc-windows-msvc/08-cram-file.png)

![The snapshots of an APFS disk image on Windows Server 2025](x86_64-pc-windows-msvc/09-apfs-snapshots.png)

## Ubuntu 24.04, x64

Glow with Mesa software rendering in an Xvfb session running Openbox. These 1280 × 800 client frames exclude the window manager's title bar and frame.

![GPT partition details on Ubuntu 24.04](x86_64-unknown-linux-gnu/01-gpt-partition.png)

![FAT12 text inside QCOW2 on Ubuntu 24.04](x86_64-unknown-linux-gnu/02-qcow-inside.png)

![FAT12 text inside a compressed DMG on Ubuntu 24.04](x86_64-unknown-linux-gnu/03-dmg-inside.png)

![An exFAT card on Ubuntu 24.04](x86_64-unknown-linux-gnu/04-exfat-file.png)

![A resident NTFS text file on Ubuntu 24.04](x86_64-unknown-linux-gnu/05-ntfs-file.png)

![An ext4 text file on Ubuntu 24.04](x86_64-unknown-linux-gnu/06-ext4-file.png)

![A shared SquashFS fragment on Ubuntu 24.04](x86_64-unknown-linux-gnu/07-squash-file.png)

![A big-endian CramFS text file on Ubuntu 24.04](x86_64-unknown-linux-gnu/08-cram-file.png)

![The snapshots of an APFS disk image on Ubuntu 24.04](x86_64-unknown-linux-gnu/09-apfs-snapshots.png)
