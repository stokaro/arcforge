# ArcForge Unpacker Free

The captures show the name the app had until December 27, 2026, ArcForge
Unpacker Free. It is ArcForge Unpacker now.

The ad hoc signed development package ran on a GitHub-hosted Apple silicon
Mac with macOS 15.8.3 (24H241) at 1024 × 768 points and 1×. GitHub checked out
`87c50b27` for PR head `ebd8bb50`. The workspace captures include the system
title bar. The menu, preview, and alert captures are screen regions. The
original PNGs retain their captured pixels.

The [capture script](../../scripts/capture_macos_settings_activity.swift)
generates the ZIP and TAR fixtures, copies the repository's RAR fixture, and
opens the packaged application through Launch Services. In both appearances
it selected a destination through the macOS panel and extracted all four ZIP
entries. The script reported identical source archive digests before and after
the replay.

| Scene | Light | Dark |
| --- | --- | --- |
| Launch the app with no archive. The window offers Open Archive. | [Light](macos-15/light/01-empty-window.png) | [Dark](macos-15/dark/01-empty-window.png) |
| Open Trip Photos.zip through Launch Services and select Captions.txt. The Inspector shows its verified text. | [Light](macos-15/light/02-zip-archive.png) | [Dark](macos-15/dark/02-zip-archive.png) |
| Open File with the ZIP loaded. Both extraction commands are available. | [Light](macos-15/light/04-menu-file.png) | [Dark](macos-15/dark/04-menu-file.png) |
| Open Edit with the file selected. The menu exposes text editing, selection, and search. | [Light](macos-15/light/05-menu-edit.png) | [Dark](macos-15/dark/05-menu-edit.png) |
| Select Captions.txt and press Space. The separate preview window offers text and hex. | [Light](macos-15/light/09-preview.png) | [Dark](macos-15/dark/09-preview.png) |
| Open Settings and select Formats. The ZIP and TAR rows report extraction. | [Light](macos-15/light/11-settings-formats.png) | [Dark](macos-15/dark/11-settings-formats.png) |
| Choose About ArcForge Unpacker Free. The panel shows the edition and its icon. | [Light](macos-15/light/13-about.png) | [Dark](macos-15/dark/13-about.png) |
| Open Field Notes.tar.gz. The list shows the TAR contents inside the gzip stream. | [Light](macos-15/light/14-tar-gz-archive.png) | [Dark](macos-15/dark/14-tar-gz-archive.png) |
| Open Field Data.rar. The alert names the format and offers to hand off the file. | [Light](macos-15/light/15-rar-refused.png) | [Dark](macos-15/dark/15-rar-refused.png) |
| Open Sealed Letters.zip. The alert reports encryption and offers Show in Finder. | [Light](macos-15/light/16-encrypted-zip-refused.png) | [Dark](macos-15/dark/16-encrypted-zip-refused.png) |

The [capture artifact](https://github.com/stokaro/arcforge/actions/runs/49050981740/artifacts/16649837687)
records one observation failure in each appearance. The original observer
counted the system's AutoFill > Passwords… entry among the archive commands.
The source captures and all other replay stages completed.

## Format recognition through Launch Services

The [development package run](https://github.com/stokaro/arcforge/actions/runs/49478107778)
produced the ad hoc signed Unpacker Free bundle from source `0f1bc442`.
The [native replay](https://github.com/stokaro/arcforge/actions/runs/49483476612)
at driver commit `41c21450` verified the bundle checksum and signature,
then opened each fixture through Launch Services on macOS 15.8.3 (24H241)
at 1024 × 768 points and 1×. The report records 70 observations and identical
before and after digests for all 11 fixtures. It also reran the original
light and dark scenes with the updated menu observer, with no failures.
The three workspace captures include the system title bar. The four alerts
are screen regions of the native dialog over the workspace.

| Fixture | Observed result | Capture |
| --- | --- | --- |
| Trip Photos.dat | Opened as ZIP and listed Captions.txt | [Workspace](macos-15/light/17-renamed-zip-light.png) |
| Station Notes.tgz | Opened as gzip-wrapped TAR and listed Route.txt | [Workspace](macos-15/light/18-tgz-archive-light.png) |
| Route Plan.zip | Opened as gzip-wrapped TAR and listed Route.txt | [Workspace](macos-15/light/19-renamed-tar-gz-light.png) |
| Plain Notes.tar.gz | Refused and identified the uncompressed TAR | [Alert](macos-15/light/20-raw-tar-refused-light.png) |
| Compressed Note.tgz | Refused the gzip stream because it holds no TAR | [Alert](macos-15/light/21-gzip-stream-refused-light.png) |
| Packed Notes.tar.bz2 | Refused and identified the bzip2 stream | [Alert](macos-15/light/22-bzip2-tar-refused-light.png) |
| Packed Data.zip | Refused and identified the 7-Zip content | [Alert](macos-15/light/23-seven-zip-refused-light.png) |

## First open and source attributes

The [updated light and dark replay](https://github.com/stokaro/arcforge/actions/runs/49548782852/artifacts/16883654101)
used package source `7fd3fd2460f5`, the CI merge of PR head `c203dedcf`, on
macOS 15.8.3 (24H241) at 1×. It opened the synthetic ZIP through Launch
Services, previewed `Captions.txt` in a separate window, and extracted four
entries in both appearances. The archive digests matched before and after
the replay, and opening a clean ZIP added no quarantine attribute. The artifact includes
the new light and dark preview captures and the attribute observations.

## Selected TAR extraction

The [native replay](https://github.com/stokaro/arcforge/actions/runs/49584586333/artifacts/16900074867)
at driver commit `20fecb4b8` exercised the ad hoc development package from
source `7fd3fd2460f5` on macOS 15.8.3 (24H241) ARM64. The original
1024 × 681 captures show the owned sheet over the window, including the
system title bar. The display was 1024 × 768 points at 1×.

Open the synthetic `Field Notes.tar.gz`, right-click `Route.txt`, and choose
**Extract Selected…**. Select an empty folder in the macOS picker. In the
options sheet, keep the selected scope and direct placement, then continue
and confirm. The destination stayed empty until confirmation and received
only `Route.txt`, with exactly the original 22 bytes. The two files under
`Notes` stayed in the archive. The same run verified all four files and their
byte contents after **Extract All** on `Trip Photos.zip`. All 11 fixture
archives retained their original bytes in both appearances.

| Scene | Light | Dark |
| --- | --- | --- |
| Native extraction options for one selected file | [Light](macos-15/light/24-tar-selection-options-light.png) | [Dark](macos-15/dark/24-tar-selection-options-dark.png) |
| Native completion sheet reports one file written | [Light](macos-15/light/25-tar-selection-complete-light.png) | [Dark](macos-15/dark/25-tar-selection-complete-dark.png) |

## Inside an unencrypted ZIP

After the [shared navigation steps](../mac-app-store-access/README.md#preview-and-navigate-nested-archives),
the `nested-unpacker` scene checks how ArcForge Unpacker Free handles
three requests in the same `Fieldwork.zip` window.

1. Open `Sealed.zip` with Command-Down. The [workspace](macos-15/light/26-nested-encrypted-light.png)
   reports encryption and keeps the entry selected. No password field appears.
2. Open `No Archive.zip`, a plain gzip stream. The [native sheet](macos-15/light/27-nested-plain-gzip-light.png)
   explains that it contains no TAR archive. Cancel returns to the selected
   entry without opening another window.
3. Right-click `Sealed.zip` and choose **Extract Selected…**. The chosen
   folder stays empty until confirmation. It then contains just that file,
   byte for byte identical to the encrypted ZIP fixture. This copies the
   inner archive without interpreting its contents.

The [Intel report](https://github.com/stokaro/arcforge/actions/runs/49666705107/artifacts/16938772818)
used universal development package `3fe946241d6c` and observer
`24b65eb3d` on macOS 15.8.3 (24H241), 1920 × 1080 at 1×, light appearance.
The first capture includes the system title bar. The second covers the
window and attached sheet. The same checks passed on Apple silicon on
[macOS 15](https://github.com/stokaro/arcforge/actions/runs/49666705107/artifacts/16938929065)
and [macOS 26](https://github.com/stokaro/arcforge/actions/runs/49666705107/artifacts/16939563039).
