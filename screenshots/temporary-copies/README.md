# Temporary copies changed in another app

Scenes 83 and 84 of the native capture sequence show the two questions ArcForge
asks about the temporary copies it hands to other applications (#39). Scene 83
asks when ArcForge quits with a copy that another app changed. Scene 84 is the
offer at startup of copies that a session which ended unexpectedly left
behind. The [contract](../../docs/zip-browser.md#temporary-copies-and-recovery)
describes the recovery root, the session folders and both questions.

Scene 83: the window still holds the two copies of `Documents/Handbook.txt`
from `workspace-demo.zip` that scene 10 handed to the default app; closing the
archives did not release them. The window shows `Field Notes SFX.exe`, which
scene 80 opened. The capture appends a line to the second copy, as an editor
saving it would, and asks to quit the way closing the window does. The
unchanged copy is removed at once. The readiness record requires one copy
asked about, quitting in progress and no other copy held. The driver checks
that the recovery root holds only the changed copy and that it ends with the
appended line. The observer cancels, which cancels quitting with the status
Quitting was canceled. The temporary copies are kept. The capture then
restores the copy's bytes and modification time, so the copy is removed when
the capture quits.

Scene 84: with `Field Notes SFX.exe` still open, the capture starts a second
session in the same recovery root, copies `Field Notes/Data/readings.csv` into
it, appends a line to the copy and ends that session without a decision. Its
lock is released and its folder stays, as a crashed process leaves them. It
then runs the scan the desktop runs when it starts. The readiness record names
the ended session's folder, and the driver checks that the folder holds the
changed copy next to scene 83's copy, which is unchanged again. The observer
cancels, and the status says the files are kept and offered again at the next
start. The capture then deletes the session through the same discard that
Discard runs. After the run, on every platform, `capture-run.json` records
two copies observed, none left after the desktop process exited with status
0, and an unrelated neighboring folder unchanged.

`Field Notes SFX.exe` is a synthetic 4,096-byte program stub followed by
`Field Notes.rar` (SHA-256
`635fdbc05ff960bf33b81c2a392584b0f64854c9c3b4f727253d2aa33c5d1dce`);
`workspace-demo.zip` comes from `scripts/generate_ui_fixture.py --images`
(SHA-256 `eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`).
The [capture documentation](../../docs/native-captures.md#run-and-inspect)
lists the readiness record of each scene.

Windows and Linux come from CI run 47432192990, on PR merge snapshot
`88a279419088650331df1a1ff7c5f8e48a6a61bc` at head `85169a5`, with no local
changes, built with the pinned Rust 1.100.1 toolchain, locked dependencies and
the `native-capture` debug build. That head differs from the PR #488 head
`32a3831` only in a Windows CI script and in the text of the alert for private
folders that a crashed session left; scene 84's session left a changed copy
and no such folder, so its text is the same. Every scene is in the light
appearance at 1×. The macOS captures come from CI run
[47506754874](https://github.com/stokaro/arcforge/actions/runs/47506754874),
on PR #516's merge snapshot `0b8fb98f1b998025e7c933385a3711543155c560` at head
`585eb860`, after the AppKit sheets gained the destructive button style (#503);
the text of both scenes is the same as in the earlier run. The PNGs are the
unaltered artifact files; their SHA-256 values match each run's
`capture-run.json`.

| Scene | Capture | File |
| --- | --- | --- |
| 83 | Quitting with a changed copy | `01-changed-copy-question.png` |
| 84 | Copies left by an ended session | `02-recovery-alert.png` |

## macOS 26

Apple Silicon with macOS 26.7.2 (25G332), GitHub image macos-26-arm64
20261130.0538.1. The helper set the runner desktop to 1600 × 1200 for the
session. Both PNGs are 1280 × 800 captures of the native window by its
CoreGraphics window ID, with the window frame, the AppKit toolbar and the
attached sheet (260 × 286 and 260 × 372), without the shadow. CoreGraphics
identified each sheet and its owner window.
[macOS 26 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47506754874/artifacts/15927596655)

| Scene | What to verify |
| --- | --- |
| [01 Changed copy](aarch64-apple-darwin/01-changed-copy-question.png) | The sheet on the Field Notes SFX.exe window asks Do you want to keep the changes made to “Handbook.txt”? The detail reads It was opened from “workspace-demo.zip” and changed in another app. ArcForge deletes its temporary copies when it quits. Keep moves the file to a place you choose; the archive is not changed. Keep… is the default with the accent fill, followed by Delete in the destructive red style and Cancel, stacked. All text fits. |
| [02 Recovery](aarch64-apple-darwin/02-recovery-alert.png) | The sheet asks Do you want to recover 1 file from a session that ended unexpectedly? The detail explains that ArcForge ended before it could remove these temporary copies, which were changed in another app or are the only copy left, lists “readings.csv” from “Field Notes SFX.exe” on its own line, and says Recover moves them to a folder you choose. Discard deletes them. Recover… is the default, followed by Discard in the destructive red style, and Cancel. All text fits. |

The window has no status bar in either scene: on macOS it appears only for an
error, unsaved changes or running work. The statuses these cancels set are in
the readiness records.

Reproduce in an interactive macOS desktop with `cargo xtask gui-capture --target aarch64-apple-darwin`.

## Windows Server 2025 x64

Build 26100.33828, GitHub image win25-vs2026 20261129.326.1, 96 DPI at 1×
scale, with Mesa 26.3.1 llvmpipe software OpenGL. The PNGs are desktop copies
(`CopyFromScreen`) of the foreground TaskDialogs with their native frame,
352 × 215 and 352 × 275. UI Automation read each button's label and ID, and
the observer pressed the verified Cancel button.
[Windows x86-64 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15895578754)

| Scene | What to verify |
| --- | --- |
| [01 Changed copy](x86_64-pc-windows-msvc/01-changed-copy-question.png) | The caption reads ArcForge. The warning icon sits beside the main instruction Do you want to keep the changes made to “Handbook.txt”? and the same detail. Keep… (with the default outline), Delete and Cancel share one row. |
| [02 Recovery](x86_64-pc-windows-msvc/02-recovery-alert.png) | The warning icon, the main instruction Do you want to recover 1 file from a session that ended unexpectedly? and the detail with the file on its own line. Recover… (default), Discard and Cancel share one row. |

Reproduce in an interactive Windows CI desktop with `cargo xtask gui-capture --target x86_64-pc-windows-msvc`.

## Linux x64

Ubuntu 24.04 x86-64, GitHub image ubuntu24 20261129.29.1, with Xvfb, Openbox
3.6.1, an isolated D-Bus, Mesa software OpenGL and the libadwaita 1.5 dialogs
of `arcforge-alert-gtk` (GTK 4.14). The PNGs are X11 captures of the dialog
windows, 385 × 269 and 363 × 320. libadwaita draws its own decorations, so
they have no Openbox frame. The observer checked that each dialog was
transient for the ArcForge window and closed it with `WM_DELETE_WINDOW`, which
ArcForge reads as Cancel.
[Linux x86-64 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15895190646)

| Scene | What to verify |
| --- | --- |
| [01 Changed copy](x86_64-unknown-linux-gnu/01-changed-copy-question.png) | The heading wraps over three lines above the centered detail. Cancel, Delete in the destructive red style and Keep… in the suggested style read from left to right. |
| [02 Recovery](x86_64-unknown-linux-gnu/02-recovery-alert.png) | The heading wraps over three lines above the detail. Cancel, Discard in the destructive style and Recover… in the suggested style read from left to right. |

```sh
scripts/run_linux_gui_capture.sh --gui-capture \
  --target x86_64-unknown-linux-gnu --directory /tmp/arcforge-temporary-copies
```

Use a new output directory.

## Other targets in the same run

The Windows 11 ARM64 job captured the same dialogs, but they were not in the
foreground, so its observer rendered them with `PrintWindow`, which draws a
classic frame. The Linux ARM64 dialogs are pixel-identical to x64. Neither is
committed.
[Windows ARM64](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15895121930) ·
[Linux ARM64](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15894056650)

## Review against the design quality bar

Each question names the file, the archive it came from and what each answer
does, so the user can decide without opening anything. The action that keeps
the user's work is the default on macOS and Windows and the suggested action
on Linux; Cancel is present everywhere and keeps every copy. Windows uses the
warning icon. Text is crisp at 1× and nothing is clipped.

The macOS window behind the sheets shows the pinned capture folder in Files.
Long names there, such as `filename-workflow-utf8.zip`, are cut at the pane
edge without an ellipsis, and the folder name `macos-26-aarch64-apple-darwin`
is cut before its badge. This PR does not change the Files pane.

## Known gaps and defects

- On macOS the outcome of each Cancel (Quitting was canceled. The temporary
  copies are kept., and the files kept for the next start) is not drawn,
  because the status bar is hidden without an error, unsaved changes or
  running work.
- The AppKit sheets show no icon, so the warning kind is not visible on macOS.
- Windows covers Windows Server 2025 at 96 DPI only, and Linux covers Openbox
  on X11 only.
