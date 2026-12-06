# ZIP write limits

Scenes 01–05 predate PR #488, when Standard was the default profile. Since
that PR a ZIP write has no limits until the user picks a profile;
[scenes 08 and 09](#no-limits-by-default) show that default on macOS 26,
Windows and Linux.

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

## No Limits by default

Since PR #488 a ZIP save and a ZIP create run with no entry, size, read or
time limit unless the user picks Standard or Large Archives in ZIP Write
Limits or passes `--zip-write-limits`; an explicit earlier choice is kept.
The disk keeps its free-space reserve, and Stop ends the write. The
[contract](../../docs/zip-browser.md#zip-write-limits) lists the budgets.
Scenes 64 and 48 of the native capture sequence show the default with the
capture's fresh settings.

Scene 64: with the original `workspace-demo.zip` outline open, ZIP Write
Limits… presents the system dialog. Its readiness record holds the text and
the two actions, Use Standard and Use Large Archives, and the harness answers
Cancel. Scene 48: the harness passes a synthetic `Agenda.txt` to the
production drop handler, waits for the disk scan and captures the owned Add
and Replace review, which still reports No Limits after the canceled dialog.
The harness cancels it, and scene 49 checks that the outline and the staged
changes are unchanged. The driver verifies the ZIP bytes throughout.
`workspace-demo.zip` comes from `scripts/generate_ui_fixture.py --images`
(SHA-256 `eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`).

All three platforms come from one CI run, 47432192990, on PR merge snapshot
`88a279419088650331df1a1ff7c5f8e48a6a61bc` at head `85169a5`, with no local
changes, built with the pinned Rust 1.100.1 toolchain, locked dependencies and
the `native-capture` debug build. That head differs from the PR #488 head
`32a3831` only in a Windows CI script and in the text of the alert for private
folders that a crashed session left, which no scene here shows. Both scenes
are in the light appearance at 1×. The PNGs are the unaltered artifact files.

macOS 26.7.2 (25G332) on Apple Silicon, GitHub image macos-26-arm64
20261130.0538.1, with the runner desktop set to 1600 × 1200. Both PNGs are
the visible screen region of the AppKit sheet, which CoreGraphics identified
with its owner window.
[macOS 26 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15894986203)

| Scene | What to verify |
| --- | --- |
| [08 No Limits](aarch64-apple-darwin/08-no-limits.png) | The 260 × 420 sheet is titled ZIP Write Limits. It reads Active · No Limits · no entry, size, read or time limit. The disk keeps its free-space reserve, and Stop ends the write., then Standard · 1 GiB per entry, 4 GiB total, 8 GiB read, 5 minutes, up to 100,000 entries., Large Archives · 16 GiB per entry, 64 GiB total, 160 GiB read, 30 minutes, any number of entries. and Applies to New Archive, Add and Replace, and Save. Use Standard is the default with the accent fill, followed by Use Large Archives and Cancel. All text fits. |
| [09 Add review](aarch64-apple-darwin/09-add-review.png) | The 492 × 338 sheet is titled Add and Replace and reads Archive folder · Archive root, 1 added, 0 replaced, 0 kept, 0 removed, 0 skipped., ZIP write limits · No Limits and Save writes the staged changes to the archive., then the metadata note. The read-only list shows Add · Agenda.txt · Modification time 1970-01-01 00:16:40 UTC only · Disk mode 1644 · ZIP mode 0644. Stage Changes is the default, followed by Cancel. |

Windows Server 2025 build 26100.33828, GitHub image win25-vs2026
20261129.326.1, 96 DPI at 1× scale, with Mesa 26.3.1 llvmpipe software
OpenGL. Both PNGs are desktop copies (`CopyFromScreen`) of the foreground
TaskDialog with its native frame; UI Automation read each button's label and
ID, and the observer pressed the verified Cancel button.
[Windows x86-64 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15895578754)

| Scene | What to verify |
| --- | --- |
| [08 No Limits](x86_64-pc-windows-msvc/08-no-limits.png) | The 368 × 284 TaskDialog has no icon, the main instruction ZIP Write Limits and the same text. Use Standard (default), Use Large Archives and Cancel share one row. |
| [09 Add review](x86_64-pc-windows-msvc/09-add-review.png) | The 385 × 284 TaskDialog shows the same summary with ZIP write limits · No Limits. The entry line ends Disk read-only flag is set · ZIP mode 0444, as Windows reports the harness's input. Stage Changes (default) and Cancel follow. |

Ubuntu 24.04 x86-64, GitHub image ubuntu24 20261129.29.1, with Xvfb, Openbox
3.6.1, an isolated D-Bus, Mesa software OpenGL and the libadwaita 1.5 dialogs
of `arcforge-alert-gtk`. Both PNGs are X11 captures of the dialog window
without an Openbox frame, since libadwaita draws its own decorations. The
observer checked that each dialog was transient for the ArcForge window and
closed it with `WM_DELETE_WINDOW`, which ArcForge reads as Cancel.
[Linux x86-64 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15895190646)

| Scene | What to verify |
| --- | --- |
| [08 No Limits](x86_64-unknown-linux-gnu/08-no-limits.png) | The 528 × 306 dialog has the heading ZIP Write Limits over the centered text. Cancel, Use Large Archives and Use Standard read from left to right, the last in the suggested style. |
| [09 Add review](x86_64-unknown-linux-gnu/09-add-review.png) | The 382 × 357 dialog has the heading Add and Replace over the centered summary, the metadata note and the entry line, which wraps over three lines. Cancel and Stage Changes (suggested) follow. |

The Windows 11 ARM64 dialogs were not in the foreground and were rendered with
`PrintWindow`; the Linux ARM64 dialogs are pixel-identical to x64. Neither is
committed.

Review: each platform uses its own dialog and button order, and every text
fits at 1×. The review names the active profile, so the user can see that the
write has no limits before staging. The default button of the ZIP Write
Limits dialog is Use Standard, so Return adds limits; Cancel keeps No Limits.
The entry count is grouped, 100,000, like the other numbers ArcForge shows.
Known gaps: the AppKit sheets show no icon. Windows covers Windows Server 2025
at 96 DPI only, and Linux covers Openbox on X11 only.

## Pending recapture for #502

On Windows the dialog's title and buttons are now in sentence case, as New
Archive's dialogs and the rest of the Windows File menu: ZIP write limits,
Use standard, Use large archives and Remove limits, and the File menu item
ZIP write limits…. The Windows 08 No Limits image above still shows the
title case, until the next Windows CI capture of scene 64 replaces it. macOS
and Linux keep title case and are unchanged.
