# ZIP write limits

Scenes 01–04 use application source commit `428c34927d8dc93005c5cc8bf411a69caceb412b`,
Rust 1.100.1 and the locked dependencies. Scene 05 uses `0f6227cbf7defe095e1ddc70e902ba54d81e1d20`.
Linux x86-64 ran Debian 12 with
Openbox 3.6.1, Thunar 4.18.4, GTK 4.8.3, libadwaita 1.2.2 and software
OpenGL. The unaltered 1280 × 850 X11 captures include the Openbox window
frame. The client area is 1280 × 800 at 1× in the light appearance.

| Scene | What to verify |
| --- | --- |
| [01 Standard](x86_64-unknown-linux-gnu/01-standard.png) | The 384 × 262 libadwaita dialog identifies Standard as active and shows both sets of limits. The text wraps and both actions remain visible. The archive outline, toolbar, and idle inspector stay behind it. |
| [02 Large Archives](x86_64-unknown-linux-gnu/02-large.png) | Reopening the dialog shows Large Archives as active and offers Use Standard. Escape closes the dialog and retains the saved preference. |
| [03 Review the large input](x86_64-unknown-linux-gnu/03-review.png) | Add and Replace shows the 16 GiB entry limit and the proposed Agenda entry. Both review buttons fit and the archive outline stays visible. |
| [04 After Save](x86_64-unknown-linux-gnu/04-saved.png) | The title loses its edited marker. The outline shows Agenda plus the three original rows, and the inspector counts four entries. |
| [05 Full UTC label](x86_64-unknown-linux-gnu/05-modified-utc.png) | Reopening the same saved ZIP shows the complete `1970-01-01 00:16:40 UTC` label. Scene 04 records the clipped label before the fix. The original entries still show their DOS civil times. |

## Reproduce

Build with `cargo build --locked -p arcforge -p arcforge-alert-gtk`.
Place the GTK helper beside the executable. Create this disposable fixture
and give ArcForge a fresh settings location.

```python
import os
from pathlib import Path
from zipfile import ZipFile, ZipInfo

root = Path("zip-write-limits")
inputs = root / "input"
inputs.mkdir(parents=True)
with ZipFile(root / "Meeting Pack.zip", "w") as archive:
    for name in ("Guide.txt", "Notes.txt", "Readme.txt"):
        archive.writestr(ZipInfo(name, (2020, 9, 13, 12, 26, 40)), name + "\n")
agenda = inputs / "Agenda.txt"
with agenda.open("wb") as entry:
    entry.truncate((1 << 30) + 17)
os.chmod(agenda, 0o644)
os.utime(agenda, (1000, 1000))
```

1. Open the ZIP. Wait for the three rows and open **ZIP Write Limits…** from
   the archive actions menu. Capture after the active profile and both
   buttons are visible.
2. Choose **Use Large Archives**, wait for the settings file to contain
   `"zip_write_profile": "large_archives"`, and reopen the dialog. Capture
   the active profile and press Escape. Confirm the settings file still
   has the same profile.
3. Drop Agenda.txt from Thunar into the outline. Capture the review when
   the folder, the added entry, the profile and both buttons are visible.
   Compare the ZIP to the original, click **Stage Changes**, and compare
   again once the edited title appears.
4. Press Ctrl+S. Wait for the original title and all four entries.
   Reopen using Python's `zipfile`, check that Agenda is 1 GiB + 17 bytes
   and stream it to verify the zero contents and CRC. Check the three
   original payloads individually.

## Automated coverage

On macOS ARM64, `cargo xtask check` passed 892 tests. The two opt-in
controller/worker tests passed on macOS ARM64 and Debian Linux x86-64:

```sh
cargo test --locked -p arcforge-ui-egui desktop_ -- --ignored
```

The tests return synthetic paths at the system picker boundary and stream
real inputs. They verify New Archive using the selected profile at each
step, Standard rejecting an oversized replacement, Add and Replace accepting
it with Large Archives, and a Standard Save failure leaving both the source
and the staged edit available for another Save. The Linux drag and Save
sequence additionally exercises the real application and the independent
reader. macOS and Windows screenshots for this change remain pending.
[#243](https://github.com/stokaro/arcforge/issues/243)

## UTC timestamp in the table

Open the ZIP produced by step 4 in the build for scene 05 at the same
window size. The rendered-row regression
`the_modified_column_fits_an_exact_utc_time_in_a_real_archive_row` measures
the label against the actual clipping rectangle. It reproduces the
previous clipping on macOS ARM64 and passes on macOS ARM64 and Debian Linux
x86-64 with the fix. The final macOS `cargo xtask check` passed 893 tests.

The cross-platform [type-capture run](https://github.com/stokaro/arcforge/actions/runs/46503367265)
used source `bd26ef82f6b282cb0c50f5605df3e5ab432c3ffd`. Reproduce with
`cargo xtask type-capture --directory target/utc-table-review` on the native
desktop. The harness builds the application with locked dependencies and
generates `type-demo.zip` with `scripts/generate_ui_fixture.py --utc-only`.
It starts both themes, waits for the real `README.txt` row, and records the
painted timestamp and clipping rectangle before capturing the frame. The
fixture's local and central DOS date fields are zero. Only its UTC extra
field carries the modification time.

| Desktop | Light client area | Dark client area | Font and scale |
| --- | --- | --- | --- |
| macOS 26.7.2 ARM64 | [1280 × 832](aarch64-apple-darwin/06-utc-table-light.png) | [1280 × 832](aarch64-apple-darwin/07-utc-table-dark.png) | System Font at 1× |
| Windows 10.0.26100.33828 x86-64 | [1024 × 768](x86_64-pc-windows-msvc/06-utc-table-light.png) | [1024 × 768](x86_64-pc-windows-msvc/07-utc-table-dark.png) | Segoe UI at 1× |
| Ubuntu 24.04 x86-64, Openbox/X11 | [1280 × 800](x86_64-unknown-linux-gnu/06-utc-table-light.png) | [1800 × 1000](x86_64-unknown-linux-gnu/07-utc-table-dark.png) | Open Sans at 1× and 2× |

The full `1970-01-01 00:16:40 UTC` text fits in each frame. At the smallest
captured widths, the Windows Kind values and the Linux 2× Kind column use
the horizontally scrollable part of the list. AppKit chrome is outside the
client capture. The unselected inspector shows archive information and leaves
checksum and preview inactive. The light and dark clipping checks passed at
1× on all three platforms and at 2× on Linux. These scenes verify the date
in the outline. The Linux write-limit scenes above have separate coverage.

[#245](https://github.com/stokaro/arcforge/issues/245)
