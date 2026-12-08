# Add and Replace review

## Linux

Scenes 01 and 02 used source commit `f3f3d76842e54a3644e8b218a138b8d62bbf4b38`.
Scene 03 used the application code in `985ed00466166dc249d9492831754764a5085854`.
Scenes 04–07 used source commit `13be5557ea2d5683ae938b70c15fc3ccde975463` with
Rust 1.100.1 and the locked dependencies.
Scenes 08 and 09 used source commit `9310b1ae44de879613eb9d6f87663161dad25ab1`
with the same toolchain and build command.
Linux x86-64 ran Debian 12 with Openbox 3.6.1, Thunar 4.18.4, GTK 4.8.3,
libadwaita 1.2.2 and software OpenGL. The 1280 × 850 unaltered X11 display
captures include the window frame. The ArcForge client area is 1280 × 800
at 1×. Scenes 01–03 use the light appearance. Scenes 04–09 use the dark appearance.

| Scene | What to verify |
| --- | --- |
| [01 Add review](x86_64-unknown-linux-gnu/01-add-review.png) | The 382 × 262 libadwaita dialog lists the archive folder, the addition and its UTC modification time. The original three rows, toolbar and inspector remain visible behind it. The dialog text and both actions fit in the captured layout. |
| [02 After Cancel](x86_64-unknown-linux-gnu/02-after-cancel.png) | The same three rows and the unchanged title are visible. The status bar says the staged changes are unchanged. A checksum comparison confirms the ZIP still has its original bytes. |
| [03 Replacement metadata](x86_64-unknown-linux-gnu/03-replacement-metadata.png) | The 385 × 308 system dialog shows the read-only flag and the old timestamp and ownership fields by header. The text wraps within the dialog, both actions are visible, and the archive rows, titlebar, toolbar, and inspector stay in place. |
| [04 Dark before drop](x86_64-unknown-linux-gnu/04-dark-before-drop.png) | Three archive rows and full-height stripes in the ordinary window. |
| [05 Dark Add review](x86_64-unknown-linux-gnu/05-dark-add-review.png) | The 382 × 262 libadwaita dialog shows the archive folder, Agenda and both actions. The archive outline, toolbar, and idle inspector remain visible with inactive colors. The text wraps without clipping. |
| [06 Dark after Cancel](x86_64-unknown-linux-gnu/06-dark-after-cancel.png) | The archive regains focus with its original rows and title. The 520 × 130 stripe region at (275, 615) is pixel-identical to scene 04. The ZIP bytes match the original. |
| [07 Dark after Stage Changes](x86_64-unknown-linux-gnu/07-dark-after-staging.png) | The edited title, the new Agenda row with its staged marker, and a count of four entries confirm the action. The ZIP bytes still match the original. |
| [08 Dark metadata policy](x86_64-unknown-linux-gnu/08-dark-review-policy.png) | The 382 × 324 libadwaita dialog states which disk metadata ZIP uses and lists Agenda's UTC time and mode. The title, policy, input row, and both actions fit. The archive rows, toolbar, and inspector remain visible behind the dialog. |
| [09 Dark after canceling the metadata review](x86_64-unknown-linux-gnu/09-dark-after-cancel-policy.png) | The archive regains focus, shows the original three rows and unedited title, and reports that staged changes are unchanged. The ZIP bytes match the original fixture. |

### Reproduce

Build with `cargo build --locked -p arcforge -p arcforge-alert-gtk` and
place the helper beside `arcforge`. Create a synthetic ZIP and disk input.

```python
import os
import pathlib
import zipfile

root = pathlib.Path("add-review")
inputs = root / "input"
inputs.mkdir(parents=True, exist_ok=True)
with zipfile.ZipFile(root / "Meeting Pack.zip", "w") as archive:
    for name in ("Guide.txt", "Notes.txt", "Readme.txt"):
        entry = zipfile.ZipInfo(name, (2020, 9, 13, 12, 26, 40))
        archive.writestr(entry, name + "\n")
agenda = inputs / "Agenda.txt"
agenda.write_text("Synthetic agenda\n", encoding="utf-8")
os.chmod(agenda, 0o644)
os.utime(agenda, (1000, 1000))
```

1. Open `Meeting Pack.zip` and wait for the three files to appear.
2. Drag `Agenda.txt` from the file manager into the archive outline. Wait for
   **Add and Replace**, the Agenda row and both buttons before capturing.
3. Click **Cancel**. Wait for the archive to regain focus and compare its bytes
   with the original fixture.

For scenes 04–07, set the appearance to **Dark** before opening the same
three-entry fixture. Capture it with all three rows visible, then follow the
drop and cancel sequence. Drag Agenda into the outline again and click
**Stage Changes**. Capture once the fourth row and edited title are visible.
Compare the ZIP bytes before the drop, with the dialog open, after Cancel,
and after staging.

For scenes 08 and 09, use the same dark fixture and drop. Wait until the
dialog belongs to the archive window and displays the policy, Agenda row,
and both actions. Press Escape. Capture after the dialog disappears and
the archive regains focus. Compare the fixture bytes with the original in
both states.

For scene 03, make the ZIP contain `Agenda.txt` and `Notes.txt`. Give the
archived agenda a DOS creator, the archive attribute, a comment, and these
extra fields in both headers. The Notes timestamp reflects fixture creation.

```python
import struct
with zipfile.ZipFile(root / "Meeting Pack.zip", "w") as archive:
    entry = zipfile.ZipInfo("Agenda.txt", (2020, 9, 13, 12, 26, 40))
    entry.create_system = 0
    entry.external_attr = 0x20
    entry.comment = b"Keep this entry comment"
    entry.extra = struct.pack("<HHBI", 0x5455, 5, 1, 1_600_000_000)
    entry.extra += bytes([0x75, 0x78, 5, 0, 1, 1, 100, 1, 101])
    archive.writestr(entry, b"Old agenda\n")
    archive.writestr("Notes.txt", b"Notes\n")
os.chmod(agenda, 0o444)
os.utime(agenda, (1_700_000_000, 1_700_000_000))
```

Repeat the drop and choose **Stage Changes**. The window title acquires
the edited marker and the ZIP has the original bytes. After **Save**,
reopen the ZIP with an independent reader. Confirm the new payload and
UTC timestamp (Unix second `1700000000`), DOS creator and attributes
`0x21`, original comment, retained Notes payload, and valid CRCs. The old
ownership fields are absent. This sequence passed on Linux. [#241](https://github.com/stokaro/arcforge/issues/241)

Controller tests cover the ordinary archive background in light and dark
appearances, staging, and Undo. The clean merge snapshot
`216efb54a106ae4ea1601a71ccc5c5af7237358f` also passed CI scenes 47–49 with
the native GTK Cancel action and unchanged ZIP bytes.
[Linux x86-64 Cancel artifact](https://github.com/stokaro/arcforge/actions/runs/46458228932/artifacts/15395749484)

A GitHub-hosted Ubuntu 24.04 x86-64 run
also exercised the native picker and positive Stage Changes in scenes
52–54. The clean PR merge snapshot was
`10ebb4071938af0f61eb780a1ac27485db7c5e5a` at head
`d15d7c3e030ded9c6f0f896a7a39c7051310bf6c`. The light capture at 1× used
an isolated Xvfb X11 display, Openbox 3.6.1, the GTK portal 1.15.1, and
software OpenGL. The unaltered dialog frames include real window chrome
and the 1280 × 800 staged workspace shows the client area.
[Linux x86-64 picker and staging artifact](https://github.com/stokaro/arcforge/actions/runs/46475205031/artifacts/15406235651)

| Scene | What to verify |
| --- | --- |
| [10 Native Add Files picker](x86_64-unknown-linux-gnu/10-native-picker.png) | The 1098 × 847 GTK FileChooser shows Places, files in the capture directory, and the native Open and Cancel buttons. The frame precedes selecting Agenda. The observer verifies the GTK portal process, the archive parent and focus before selecting the fixture. |
| [11 Stage Changes review](x86_64-unknown-linux-gnu/11-stage-changes-review.png) | The 382 × 340 libadwaita dialog fits the archive scope, Agenda metadata, and both actions. The observer identifies the owned review and invokes the Stage Changes mnemonic. |
| [12 After Stage Changes](x86_64-unknown-linux-gnu/12-staged.png) | Agenda has a staged marker beside the five original root rows. The driver verifies the exact staged source path, available Save, and unchanged archive and input bytes. |

Reproduce these scenes with `scripts/run_linux_gui_capture.sh --gui-capture
--target x86_64-unknown-linux-gnu --directory <capture-directory>`. The
driver generates the ZIP and synthetic Agenda fixture and exercises the
native chooser, review, and staging callback.

## macOS 26

Apple Silicon, macOS 26.7.2 (25G332), light appearance, 1× scale. The
unaltered 1280 × 884 PNGs include the native window chrome. The first and
last frames capture the window by its verified CoreGraphics ID. The middle
frame captures its visible screen region with the matching AppKit sheet
attached. The build ran the production Glow renderer from clean PR merge
snapshot `216efb54a106ae4ea1601a71ccc5c5af7237358f` at head
`6ef3df5aa2abe05537f9b11feee25a80b8dbe34c`.
[Native macOS job and fixture metadata](https://github.com/stokaro/arcforge/actions/runs/46458228932/artifacts/15397875974)

| Scene | What to verify |
| --- | --- |
| [01 Before Add](aarch64-apple-darwin/01-before-add.png) | The toolbar, five root rows, pane dividers, and idle inspector are visible. The light archive area keeps full-height stripes and the filename and column labels fit. |
| [02 Native review](aarch64-apple-darwin/02-with-native-review.png) | The system dims the workspace evenly. The same outline, columns, and inspector remain visible. The centered AppKit dialog fits the archive scope, metadata wording, Agenda row, and both native actions. |
| [03 After Cancel](aarch64-apple-darwin/03-after-cancel.png) | The archive regains focus, showing the same title, outline, and pane positions. The status confirms that staged edits are unchanged. The 615 × 730-pixel outline region matches scene 01 exactly. The capture driver independently verifies that the ZIP bytes remain identical. |

Reproduce scenes 47–49 with `cargo xtask gui-capture --target aarch64-apple-darwin`.
The driver generates `workspace-demo.zip` with
`scripts/generate_ui_fixture.py --images`, creates a synthetic `Agenda.txt`,
and passes it to the production drop handler. These frames capture Cancel.
A prior manual AppKit walkthrough also exercised the file picker and
Stage Changes.

## Windows 11

Windows x86-64 build 26100.33828, light appearance, 96 DPI at 1× scale.
The 1024 × 768 before and after PNGs contain the ArcForge client area. The
385 × 284 TaskDialog PNG captures the visible dialog with its native frame
using `CopyFromScreen`. The capture verifies the owning HWND and the
Stage Changes and Cancel button labels and IDs. It exercises the same
scenes and clean merge snapshot as the macOS capture.
[Windows x86-64 artifact](https://github.com/stokaro/arcforge/actions/runs/46458228932/artifacts/15398640771)

| Scene | What to verify |
| --- | --- |
| [01 Before Add](x86_64-pc-windows-msvc/01-before-add.png) | The toolbar, five original rows, full-height stripes, and inspector are visible. At this viewport width the right edge of the Kind column scrolls out of view. |
| [02 Native TaskDialog](x86_64-pc-windows-msvc/02-native-task-dialog.png) | The system dialog fits the title, archive scope, Agenda metadata, and both buttons. Its pixels show the dialog separately from the owner. |
| [03 After Cancel](x86_64-pc-windows-msvc/03-after-cancel.png) | The same outline and inspector return. The 490 × 595-pixel outline region matches scene 01 exactly. The status confirms that staged edits are unchanged, and the driver independently verifies the ZIP bytes. |

Scenes 01–03 exercise the production drop handler and native Cancel button.
Scenes 04–06 use the same OS build and appearance, from clean PR merge
snapshot `4943e1ad9f9620d7c8dbfd6bebafe3800f6c20ce` at head
`68c1da5180f7cf4c6e8e0be504d7265bb71ba285`. The native window captures use
`CopyFromScreen` and the staged workspace captures the ArcForge client area.
[Windows x86-64 picker and staging artifact](https://github.com/stokaro/arcforge/actions/runs/46473154123/artifacts/15404742940)

| Scene | What to verify |
| --- | --- |
| [04 Native Add Files picker](x86_64-pc-windows-msvc/04-native-picker.png) | The 611 × 473 system `IFileOpenDialog` displays its navigation pane, filename field and Open and Cancel buttons. The frame precedes selecting the synthetic `Agenda.txt` fixture. Windows UI Automation verifies the writable filename field and the Open button. |
| [05 Stage Changes review](x86_64-pc-windows-msvc/05-stage-changes-review.png) | The 385 × 284 native TaskDialog shows the archive folder, Agenda metadata, and both buttons. The capture verifies the original owner and invokes the native Stage Changes button. |
| [06 After Stage Changes](x86_64-pc-windows-msvc/06-staged.png) | Agenda appears alongside the five original root rows with a staged marker. The harness verifies that Save is available, the staged source matches the exact selected fixture path, and both the ZIP and the input retain their original bytes. |

Reproduce scenes 52–54 with `cargo xtask gui-capture --target
x86_64-pc-windows-msvc` in an interactive Windows desktop session. The
driver creates the ZIP and Agenda fixture, then exercises the native file
picker, review, and staging callback. [#230](https://github.com/stokaro/arcforge/issues/230)

## Reviewed replacement on GNOME and Plasma Wayland

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47913036233)
ran clean packages from main `77c4f90f68252c473c5475193300f390337344fa`.
**File > Add files…** opened the GTK FileChooser portal on GNOME and the KDE
FileChooser portal on Plasma. The fixture already held a DOS-created
`Agenda.txt`. The chosen disk copy had different content, a known UTC
modification time, and read-only permissions. The owned Add and Replace
review displayed one replacement, the disk timestamp, and the metadata
policy. Escape returned to the original archive. Stage Changes, Undo, and
Redo left the source ZIP byte-identical.

Save As gave the edit a new destination. A native Save Copy confirmation
appeared before the new ZIP existed. The copy reopened on the original
Wayland surface with keyboard focus. A separate ZIP reader verified
payloads, CRCs, the retained comment, the DOS read-only bit, the new UTC
timestamp in both headers, and removal of the archived Unix ownership
field from both headers. The two inputs remained unchanged.

| Session | Review | Reopened copy | Reports and original artifact |
| --- | --- | --- | --- |
| GNOME Shell 46, Mutter 46.2, ARM64 at 200% | [Light](gnome-wayland-arm64/light-replacement-review.png) · [Dark](gnome-wayland-arm64/dark-replacement-review.png) | [Light](gnome-wayland-arm64/light-saved.png) | [Light](gnome-wayland-arm64/light-replay.json) · [Dark](gnome-wayland-arm64/dark-replay.json) · [Artifact](https://github.com/stokaro/arcforge/actions/runs/47913036233/artifacts/16101938427) |
| Plasma and KWin 6.6.7, x64 at 100% | [Light](plasma-wayland-x64/light-replacement-review.png) · [Dark](plasma-wayland-x64/dark-replacement-review.png) | [Light](plasma-wayland-x64/light-saved.png) | [Light](plasma-wayland-x64/light-replay.json) · [Dark](plasma-wayland-x64/dark-replay.json) · [Artifact](https://github.com/stokaro/arcforge/actions/runs/47913036233/artifacts/16101227212) |

The unmodified PNGs capture the native titlebar, shell, workspace, and
dialog. GNOME used a 3000 × 1940 outer capture and Plasma used 1600 × 1000.
The linked artifacts also include the Cancel, staged replacement, Save As,
and Save Copy confirmation frames for both appearances. The replay covers
the Add Files command and a file collision. Add Folder has its own picker
and is tracked separately in the [capability matrix](../../.research/skills/arcforge-native-ui-ux/references/parity-matrix.md).
