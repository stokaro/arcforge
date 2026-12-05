# Split ZIP and AppleDouble

The native capture harness uses the originals from
[`split-zip-sets.hex`](../../tests/fixtures/split-zip-sets.hex) and
[`bsdtar-3.5.3-macos-appledouble.hex`](../../tests/fixtures/bsdtar-3.5.3-macos-appledouble.hex).
It makes two split ZIP variants by omitting the second volume or swapping
the first two volumes. The TAR goes to a new, empty test destination.

| Scene | Expected state |
| --- | --- |
| 95, Split ZIP Info | Open the complete set from `Field.z01`. Info lists all three volumes, their combined size, which file was opened, and why saving is unavailable. |
| 96, Missing volume | The native alert names `Field.z02` and offers Choose File…. The observer cancels at the alert. |
| 97, Damaged set | The native alert refuses the out-of-order volumes and offers to locate the file in the system file manager. The observer cancels. |
| 98, AppleDouble review | The native review summarizes which metadata will be applied and which will be left out. The driver checks the destination is empty. The observer confirms Extract with Metadata. |
| 99, AppleDouble report | The completed extraction reports three files. On macOS, four members supply metadata and one is left out. On Windows and Linux all five are left out. The driver checks each file's contents, the absence of extra output files, and the source inputs. |

The expected files are documented under [Native GUI capture](../../docs/native-captures.md).
Scenes 95 and 99 capture the application client area. Scenes 96–98 capture
native dialogs. The macOS, Windows, and Linux PNGs and their source
revision, OS details, scale, and dimensions are pending a complete native
capture run.
