# Split ZIP and AppleDouble

The native capture harness uses the originals from
[`split-zip-sets.hex`](../../tests/fixtures/split-zip-sets.hex) and
[`bsdtar-3.5.3-macos-appledouble.hex`](../../tests/fixtures/bsdtar-3.5.3-macos-appledouble.hex).
It makes two split ZIP variants by omitting the second volume or swapping
the first two volumes. The TAR goes to a new, empty test destination.

| Scene | Expected state |
| --- | --- |
| 95, Split ZIP Info | Open the complete set from `Field.z01`. Info lists each volume and its size on its own line, shows the combined size and the file that was opened, and gives the reason saving is unavailable once. |
| 96, Missing volume | The native alert names `Field.z02` and offers Choose File…. The observer cancels at the alert. |
| 97, Damaged set | The native alert refuses the out-of-order volumes and offers to locate the file in the system file manager. The observer cancels. |
| 98, AppleDouble review | The native review shows the active AppleDouble choice and which metadata will be restored. The driver checks that the destination is empty. The observer confirms Extract with Metadata. |
| 99, AppleDouble report | The extraction reports three payload files and four restored modification times on each platform. macOS and Linux also restore four permission settings. With the default AppleDouble choice, macOS applies four members and leaves one out. Windows and Linux leave all five out. The driver checks the payload contents, output paths, and source archive bytes. |

The expected files are documented under [Native GUI capture](../../docs/native-captures.md).
The [current macOS metadata gallery](../macos-archive-metadata/README.md)
shows the macOS Metadata in Archives command and the updated scenes 98 and 99.

## Native replays

The focused native replay built clean source `34ba69dc731ddf3084dfd0cf9ca46c25266db692` with Rust 1.100.1.
The original PNGs match the hashes in the capture manifests. These scenes use
the light appearance, 1× app zoom, and 1× display scale.
[CI run](https://github.com/stokaro/arcforge/actions/runs/47568322442)

### macOS 26 ARM64

The hosted macOS 26.7.2 (25G332) replay shows the native window and toolbar
in the workspace scenes. [Originals and manifest](https://github.com/stokaro/arcforge/actions/runs/47568322442/artifacts/15953337706)

| Capture | Size | What to verify |
| --- | --- | --- |
| [01 Split ZIP Info](aarch64-apple-darwin/01-split-zip-info.png) | 1280 × 800 | The outline shows Field Notes. Info lists all three volume files in full and explains once why Save copy is unavailable. |
| [02 Missing volume](aarch64-apple-darwin/02-missing-volume.png) | 1280 × 800 | AppKit sheet over the empty workspace. The message names Field.z02 and the Choose File action is the default. |
| [03 Damaged set](aarch64-apple-darwin/03-damaged-set.png) | 1280 × 800 | AppKit sheet over the empty workspace. The message explains the swapped volumes and offers Show in Finder and Cancel. |
| [04 AppleDouble review](aarch64-apple-darwin/04-appledouble-review.png) | 492 × 663 | The AppKit sheet shows Apply to Files, the four metadata rows, and the existing destination that keeps its metadata. |
| [05 AppleDouble report](aarch64-apple-darwin/05-appledouble-report.png) | 1280 × 800 | Native window with the extraction report visible. It counts four modification times and four permission settings restored, and three payload files. |

### Windows x64

The hosted Windows Server 2025 replay used build 10.0.26100.33828 at 96 DPI.
The workspace captures include the system caption and window controls. The
other scenes show the native TaskDialogs.
[Originals and manifest](https://github.com/stokaro/arcforge/actions/runs/47568322442/artifacts/15953521701)

| Capture | Size | What to verify |
| --- | --- | --- |
| [01 Split ZIP Info](x86_64-pc-windows-msvc/01-split-zip-info.png) | 962 × 641 | All three volume names and sizes fit. The caption and its system buttons are visible. |
| [02 Missing volume](x86_64-pc-windows-msvc/02-missing-volume.png) | 453 × 204 | The alert names Field.z02. Choose file is the default action. |
| [03 Damaged set](x86_64-pc-windows-msvc/03-damaged-set.png) | 352 × 204 | The alert describes the swapped volumes and offers Open file location. |
| [04 AppleDouble review](x86_64-pc-windows-msvc/04-appledouble-review.png) | 560 × 569 | Leave out is active. The review shows four restorable times and flags POSIX permissions as unsupported. |
| [05 AppleDouble report](x86_64-pc-windows-msvc/05-appledouble-report.png) | 962 × 641 | The report shows three payload files, four restored times, zero permission settings applied, and five AppleDouble members left out. |

### Linux x64

The hosted Ubuntu 24.04 replay used Xvfb X11, Openbox, GTK/libadwaita dialogs,
and Mesa software OpenGL. The workspace images show the application client
area. The dialogs were captured from their native windows.
[Originals and manifest](https://github.com/stokaro/arcforge/actions/runs/47568322442/artifacts/15953312483)

| Capture | Size | What to verify |
| --- | --- | --- |
| [01 Split ZIP Info](x86_64-unknown-linux-gnu/01-split-zip-info.png) | 1280 × 800 | All three volume names and sizes fit in the inspector. |
| [02 Missing volume](x86_64-unknown-linux-gnu/02-missing-volume.png) | 429 × 272 | The GTK alert names Field.z02. Choose File is the default action. |
| [03 Damaged set](x86_64-unknown-linux-gnu/03-damaged-set.png) | 376 × 248 | The swapped volumes are described and Show in Folder is available. |
| [04 AppleDouble review](x86_64-unknown-linux-gnu/04-appledouble-review.png) | 399 × 731 | Leave Out is active. The review shows four modification times and four permission settings. |
| [05 AppleDouble report](x86_64-unknown-linux-gnu/05-appledouble-report.png) | 1280 × 800 | The report shows three payload files, four restored times, four restored permission settings, and five AppleDouble members left out. |
