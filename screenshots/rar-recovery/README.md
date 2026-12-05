# RAR recovery records and recovery volumes

Scenes 89 to 92 of the native capture sequence show RAR recovery data (#83):
the two New Archive steps that add a recovery record and recovery volumes,
the check before Rebuild Volumes, and the result of Repair Archive. The
[contract](../../docs/zip-browser.md#rar-recovery-data-recovery-records-repair-and-recovery-volumes) describes what each command writes and
what it leaves unchanged, and the
[capture documentation](../../docs/native-captures.md#run-and-inspect) lists
each scene's readiness record and checks.

Scenes 89 and 90: New Archive plans the `Station Log` folder in front of
scene 88's TAR. The capture answers the review with Choose Destination, the
save panel with RAR archive, then RAR 5, Normal and Not Solid, then Options…,
Volumes… and 100 MB, then Options… and Recovery…, before any of those dialogs
is shown (#502: Volumes… and Recovery… are on the second page of the review's
Options…). Scene 89 is the Recovery Record step; the
observer cancels, which goes back to the review. The capture then chooses
Options…, Recovery… and 3%, and scene 90 is the Recovery Volumes step that follows for
a volume set; the observer cancels again. No RAR is written, and the driver
checks that the TAR and the folder keep their bytes.

Scene 91: from the empty window, the capture checks the set in `Volume sets`
whose first volume is `rev5.part1.rar`, as Rebuild Volumes… does. The
harness decodes the set from `tests/fixtures/rar-recovery-volumes.hex`: four
RAR 5 volumes and two recovery volumes that RAR 6.24 wrote, without the
second volume. The observer cancels, and the driver checks that every file
keeps its bytes and that `rev5.part2.rar` did not appear.

Scene 92: ArcForge opens `Volume sets/Notes.rar` and the capture chooses File
> Repair Archive…. The harness writes that file from rars's
`rar15_40/rar300/with_recovery_rar300.rar` (SHA-256
`0b42708c43ba77d729de1e9f6fd5c86a9610a8fcf95fc998f8ffb97a190b2d8f`), a RAR
3.00 archive with a recovery record, with byte 5000 XORed with 0x55. The
repaired copy goes to `Notes repaired.rar`. The observer chooses OK, and the
driver checks that the copy has the bytes of the archive before it was
damaged and that `Notes.rar` was not changed.

All three platforms come from one CI run,
[47495733209](https://github.com/stokaro/arcforge/actions/runs/47495733209),
on PR #512's merge snapshot `54f342f469a3cb3cdfc05cde8acd9bfaa860296b` at
head `3111521a`, with no local changes, built with the pinned Rust 1.100.1
toolchain, locked dependencies and the `native-capture` debug build. Every
scene is in the light appearance at 1×. The PNGs are the unaltered artifact
files; their SHA-256 values match the run's `capture-run.json`.

| Scene | Capture | File |
| --- | --- | --- |
| 89 | Recovery Record step of New Archive | `01-recovery-record.png` |
| 90 | Recovery Volumes step of New Archive | `02-recovery-volumes.png` |
| 91 | Check before rebuilding a missing volume | `03-rebuild-check.png` |
| 92 | Repair Archive result | `04-repair-result.png` |

## macOS 26

macOS 26.7.2 (25G332), GitHub image macos26 20261130.0538.1, a 1600 × 1200
display at 1×, Metal renderer. 01 and 02 are `screencapture -R` of the sheet's
own region, 260 points wide. 03 and 04 are `screencapture -o -l` of the
1280 × 800 window with its sheet, without the shadow.
[macOS capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47495733209/artifacts/15922962258)

| Scene | What to verify |
| --- | --- |
| [01 Recovery Record](aarch64-apple-darwin/01-recovery-record.png) | The bold title Recovery Record, then the text: a recovery record repairs damage of up to about its size with File > Repair Archive, as RAR repairs it; 3% is RAR's default; each volume of a set gets its own. No Recovery Record is the default with the accent fill, then 3%, 5%, 10% and Cancel, stacked full width. |
| [02 Recovery Volumes](aarch64-apple-darwin/02-recovery-volumes.png) | Recovery Volumes explains the `Archive.part01.rev` files written beside the set and File > Rebuild Volumes, with the example that 10% of 20 volumes rebuilds any 2. No Recovery Volumes is the default, then 10%, 30% and 50% of the Volumes and Cancel. |
| [03 Rebuild check](aarch64-apple-darwin/03-rebuild-check.png) | The window is titled Untitled. The sheet asks Rebuild the missing volume of “rev5.part1.rar”? and says Missing: “rev5.part2.rar”. Of 4 volumes, 1 missing; 2 of 2 recovery volumes usable, and that Rebuild writes into “Volume sets”, beside the set, and changes no file of the set. Rebuild is the default, then Rebuild into Folder… and Cancel. Files shows the capture folder with Volume sets. |
| [04 Repair result](aarch64-apple-darwin/04-repair-result.png) | The window shows Notes.rar with bigtext_64k.bin (64.0 KiB, 14%) and Archive info: 1 entry, 64.0 KiB, 9.5 KiB compressed. The sheet reports Repaired “Notes.rar”.: the repaired copy checks out against its recovery record, the copy is “Notes repaired.rar” in “Volume sets”, and “Notes.rar” was not changed. OK is the default, then Open Repaired Archive and Show in Finder. |

## Windows Server 2025 x64

Build 26100.33828, GitHub image win25-vs2026 20261129.326.1, 96 DPI at 1×
scale. Each PNG is a desktop copy (`CopyFromScreen`) of the foreground
TaskDialog with its native frame, at the bounds DWM reports. UI Automation
read each button's label and ID, and the observer pressed the verified
button.
[Windows capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47495733209/artifacts/15922997606)

| Scene | What to verify |
| --- | --- |
| [01 Recovery Record](x86_64-pc-windows-msvc/01-recovery-record.png) | The caption reads ArcForge, the main instruction Recovery Record. The text names File > Repair archive in Windows sentence case. No Recovery Record (default outline), 3%, 5%, 10% and Cancel share one row. |
| [02 Recovery Volumes](x86_64-pc-windows-msvc/02-recovery-volumes.png) | Recovery Volumes, with File > Rebuild volumes in the text. No Recovery Volumes (default outline), the three percentages of the volumes and Cancel share one 744-pixel row. |
| [03 Rebuild check](x86_64-pc-windows-msvc/03-rebuild-check.png) | The same question and text as on macOS. A collapsed See details holds the volumes and their condition. Rebuild (default outline), Rebuild into folder… and Cancel. |
| [04 Repair result](x86_64-pc-windows-msvc/04-repair-result.png) | Repaired “Notes.rar”. with the same text, a collapsed See details with the copy's path, and Open repaired archive, Open file location and OK (default outline). |

The buttons and titles of 01 and 02 are in title case, which Windows does not
use for buttons; 03 and 04 are in sentence case. Every step of New Archive is
in title case on Windows (Not Solid, Encrypt Files and Names…), and the two
recovery steps follow it. #502 replaces the chain of New Archive dialogs, and
its design has to bring them into sentence case on Windows.

## Linux

Ubuntu 24.04 x86-64, GitHub image ubuntu24 20261129.29.1, with Xvfb, Openbox,
an isolated D-Bus, Mesa software OpenGL and the libadwaita dialogs of
`arcforge-alert-gtk`. Each PNG is an X11 capture of the dialog window, 310
pixels wide. libadwaita draws its own decorations, so it has no Openbox frame.
The observer checked that the dialog was transient for the ArcForge window
and closed it with `WM_DELETE_WINDOW`, which ArcForge reads as Cancel, or
pressed OK in 04.
[Linux capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47495733209/artifacts/15923246247)

| Scene | What to verify |
| --- | --- |
| [01 Recovery Record](x86_64-unknown-linux-gnu/01-recovery-record.png) | The heading Recovery Record and the centered text, then No Recovery Record in the suggested style, 3%, 5%, 10% and Cancel, one per row. |
| [02 Recovery Volumes](x86_64-unknown-linux-gnu/02-recovery-volumes.png) | Recovery Volumes, the same text as on macOS, No Recovery Volumes suggested, the three percentages of the volumes and Cancel. |
| [03 Rebuild check](x86_64-unknown-linux-gnu/03-rebuild-check.png) | The question over three lines, the centered text, a collapsed Details expander, then Rebuild (suggested), Rebuild into Folder… and Cancel. |
| [04 Repair result](x86_64-unknown-linux-gnu/04-repair-result.png) | Repaired “Notes.rar”. over two lines, the text and a collapsed Details expander, then Open Repaired Archive, Show in Folder and OK. |

```sh
scripts/run_linux_gui_capture.sh --gui-capture \
  --target x86_64-unknown-linux-gnu --directory /tmp/arcforge-rar-recovery
```

Use a new output directory. On macOS and Windows, reproduce in an interactive
desktop with `cargo xtask gui-capture --target <target>`.

## Review against the design quality bar

Dialogs: each platform uses its own alert: an AppKit sheet, a TaskDialog and
a libadwaita message dialog. The safe choice (no recovery data, or OK after a
repair) is the default or suggested action, and Cancel is present wherever
the step can be left. Long answer lists stack on macOS and Linux and share a
row on Windows, as each platform lays them out.

Typography: macOS draws the System Font, Windows Segoe UI and Linux the
libadwaita dialog font, all crisp at 1×. The text names the menu commands in
each platform's capitalization.

Window behind the dialog: in 03 and 04 on macOS, the dimmed window keeps its
toolbar, Files and the Inspector at the sizes of the other scenes.

Known deviation: the title case of the New Archive steps on Windows, above.
