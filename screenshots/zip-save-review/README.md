# ZIP Save review expiration

## Linux in-place Save and retry

These are unaltered 1280 × 850 X11 display captures of ArcForge on Debian 12
x86-64 with Openbox 3.6.1, GTK 4.8.3, libadwaita 1.2.2, and software OpenGL.
The archive client area is 1280 × 800 at 1× in the light appearance. The
captures include the window frame. The application and its adjacent GTK
helper were built with Rust 1.100.1 and the locked dependencies from
`ba9a1b05760d9dd69080f804735f5c01ab5eafd8`. The capture build capped the
worker's Save review deadline at eight seconds. The production write profile
and its deadline remain unchanged.

| Scene | Observed result |
| --- | --- |
| [01 Save review](x86_64-unknown-linux-gnu/01-save-review.png) | The 330 × 300 native dialog names the destination and lists field `0x7075` in both ZIP headers. The complete buttons and text fit the window. The parent toolbar dims, and the staged row, striped outline, and archive inspector are visible. X11 reported that the dialog was transient for the archive window. |
| [02 Expired review](x86_64-unknown-linux-gnu/02-expired.png) | The same archive window regains keyboard focus, its titlebar and toolbar are active, and the selected rename remains staged. The status and error lines say the review expired and the edits are retained. The original file matches its pre-review copy byte for byte. |
| [03 After a fresh Save](x86_64-unknown-linux-gnu/03-saved-on-retry.png) | The fresh review accepted Save. The archive has a clean title, the saved row lacks the staged marker, and the status reports one rename. Python confirmed the filename, original payload, and valid CRC, and checked that both headers omit the old Unicode Path field. |

### Reproduce

Build with `cargo build --locked -p arcforge -p arcforge-alert-gtk` and keep
the helper beside the application. Use a fresh directory and synthesize one
entry with the original Unicode Path field.

```python
from pathlib import Path
import struct
import zipfile
import zlib

path = Path("Save Review.zip")
name = b"Guide.txt"
entry = zipfile.ZipInfo(name.decode(), (2020, 9, 13, 12, 26, 40))
entry.extra = struct.pack("<HHBI", 0x7075, len(name) + 5, 1, zlib.crc32(name)) + name
with zipfile.ZipFile(path, "w") as archive:
    archive.writestr(entry, b"Synthetic guide\n")
Path("original.zip").write_bytes(path.read_bytes())
```

1. Open **Save Review.zip**, select **Guide.txt**, and stage a rename to
   **Revised.txt**. Choose **Save**. Wait for the native confirmation to take
   focus before capturing it.
2. Let the review expire without answering. The Standard profile uses a
   five-minute write budget. For a shorter capture, cap the deadline in
   `save_review::request` with
   `let deadline = deadline.min(Instant::now() + Duration::from_secs(8));`
   in a disposable source copy. Wait for the old dialog to disappear and
   the archive window to regain keyboard focus. Compare both files with
   `cmp 'Save Review.zip' original.zip`.
3. Once the toolbar is active, choose **Save** again and confirm it in the
   new native dialog. Wait for the title to lose its staged marker. Check
   the output with Python's `zipfile` and inspect both raw headers.

The focused test uses the native Linux application and its GTK helper. The
first attempt used a process signal to close the helper. The test environment
denied signals to the test's own helper processes, so the corrected run uses
the helper's documented input pipe to choose Cancel. The automated case below exercises a separate Save As target.
[#255](https://github.com/stokaro/arcforge/issues/255)

## Automated desktop expiration case

The [native capture driver](../../docs/native-captures.md) also stages a rename
in `workspace-demo.zip` and sends an existing synthetic target through the
normal Save As worker. In scenes 50–51 it captures the owned native review,
lets the review deadline lapse, and waits for the workspace to recover
with the rename still staged. The fixture caps the review at
18 seconds after the worker prepares the verified write. The driver checks
the bytes of both ZIPs. This case covers the worker and review, starting
with a selected destination supplied by the driver.

### macOS 26

Apple Silicon, macOS 26.7.2 (25G332), light appearance at 1×. These
unaltered PNGs come from clean CI merge snapshot
`0e4403bbba4e8feb7bcebfcaa69be00b6d9bba17` at head
`5f04f211b58ac6361d64cd4a61ad8d201525d7e1`.
[Native macOS 26 capture](https://github.com/stokaro/arcforge/actions/runs/46465749685/artifacts/15401516270)

| Scene | Observed result |
| --- | --- |
| [01 Save As review](aarch64-apple-darwin/01-save-as-review.png) | The 492 × 285 visible AppKit sheet fits its destination, read-only entry details, and both native buttons. The path belongs to the synthetic fixture on the hosted runner. The private stage exists while the sheet is open. |
| [02 Expired review](aarch64-apple-darwin/02-expired.png) | The 1280 × 884 native window has keyboard focus, with the edited title, original outline layout, staged Revised.txt row, and idle inspector visible. The error and status text fit above the bottom edge. The driver confirms that the two distinct ZIPs retain their original bytes and the private stage is gone. |

### Linux Save As

Ubuntu 24.04 x86-64 with Xvfb, Openbox, and the shipped GTK review helper.
The images come from the same clean CI merge snapshot as the macOS frames.
The GTK dialog shows the synthetic runner path. The client image uses
the production Glow renderer at 1280 × 800 and 1× scale in light appearance.
[Native Linux capture](https://github.com/stokaro/arcforge/actions/runs/46465749685/artifacts/15402245315)

| Scene | Observed result |
| --- | --- |
| [04 Save As review](x86_64-unknown-linux-gnu/04-save-as-review.png) | The 381 × 323 native dialog fits the wrapped destination, proposal, and both actions. The X11 observer records closure of the owned window without sending a button response. |
| [05 Expired review](x86_64-unknown-linux-gnu/05-save-as-expired.png) | The light outline, idle inspector, and staged rename are visible in the client image. The status and retry instruction fit. The driver verifies focus, deletion of the private stage, and identical bytes at the two original paths. |

### Windows 11

Windows x86-64 build 26100.33828 at 96 DPI and 1× scale. The window
shown below is the production 1024 × 768 client area in light appearance,
from the same clean merge snapshot as the macOS and Linux captures.
[Native Windows x86-64 capture](https://github.com/stokaro/arcforge/actions/runs/46465749685/artifacts/15401825541)

The [expired review](x86_64-pc-windows-msvc/02-expired.png) restores focus
with the original outline, staged Revised.txt, and the retry message visible.
The observer records closure of the owned TaskDialog without issuing a
button response. Both ZIP byte streams match their separate originals and
the private stage is gone. The initial Windows capture showed a shortened
destination in the open TaskDialog. [#264](https://github.com/stokaro/arcforge/issues/264)
