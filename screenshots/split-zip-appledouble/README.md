# Split ZIP and AppleDouble

The native capture harness uses the originals from
[`split-zip-sets.hex`](../../tests/fixtures/split-zip-sets.hex) and
[`bsdtar-3.5.3-macos-appledouble.hex`](../../tests/fixtures/bsdtar-3.5.3-macos-appledouble.hex).
It makes two split ZIP variants by omitting the second volume or swapping
the first two volumes. The TAR goes to a new, empty test destination.

| Scene | Expected state |
| --- | --- |
| 95, Split ZIP Info | Open the complete set from `Field.z01`. Info lists all three volumes, one to a line with each size in the form of the combined size, then their combined size, which file was opened, and, once, why saving is unavailable. |
| 96, Missing volume | The native alert names `Field.z02` and offers Choose File…. The observer cancels at the alert. |
| 97, Damaged set | The native alert refuses the out-of-order volumes and offers to locate the file in the system file manager. The observer cancels. |
| 98, AppleDouble review | The native review summarizes which metadata will be applied and which will be left out. The driver checks the destination is empty. The observer confirms Extract with Metadata. |
| 99, AppleDouble report | The completed extraction reports three files. On macOS, four members supply metadata and one is left out. On Windows and Linux all five are left out. The driver checks each file's contents, the absence of extra output files, and the source inputs. |

The expected files are documented under [Native GUI capture](../../docs/native-captures.md).
## macOS 26 ARM64

The hosted replay ran on macOS 26.7.2 (25G332) with the pinned Rust 1.100.1
toolchain. The build used clean source
`e1cc5096ab4557ae5ce87fa7b75706ad6e6e088d`, light appearance, 1× app zoom,
and 1× display scale. The originals match the hashes in the
[capture manifest](https://github.com/stokaro/arcforge/actions/runs/47556961846/artifacts/15948890211).

| Capture | Size | What to verify |
| --- | --- | --- |
| [01 Split ZIP Info](aarch64-apple-darwin/01-split-zip-info.png) | 1280 × 800 | Native window and toolbar. The outline shows Field Notes. Info identifies the three volumes and marks Save copy unavailable. The Volume files row ends in an ellipsis and the read-only explanation appears twice. Both are fixed after this capture's source; scene 95 needs a new run. |
| [02 Missing volume](aarch64-apple-darwin/02-missing-volume.png) | 1280 × 800 | AppKit sheet over the empty workspace. The message names Field.z02 and the Choose File action is the default. |
| [03 Damaged set](aarch64-apple-darwin/03-damaged-set.png) | 1280 × 800 | AppKit sheet over the empty workspace. The message explains the swapped volumes and offers Show in Finder and Cancel. |
| [04 AppleDouble review](aarch64-apple-darwin/04-appledouble-review.png) | 492 × 647 | The sheet region shows all four metadata rows and identifies the existing destination as keeping its metadata. |
| [05 AppleDouble report](aarch64-apple-darwin/05-appledouble-report.png) | 1280 × 800 | Native window with the extraction report visible. It counts four modification times and four permission settings restored, and three payload files. |

## Windows and Linux

The original Windows and Linux screenshots for these five scenes are pending
an integrated native run. Their report checks expect four restored times on
both platforms and four restored permissions on Linux.
