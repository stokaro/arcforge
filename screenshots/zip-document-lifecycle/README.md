# Unsaved changes when leaving a document

Close Archive, closing the window, Quit, opening another archive and Revert
to Saved ask before they drop staged edits. The question is the system's own
alert. On macOS it is an AppKit sheet attached to the document window, with
Save as the default button, Don't Save and Cancel.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 | Linux ARM64 |
| --- | --- | --- | --- | --- |
| Close Archive with staged edits | [PNG](macos-26-aarch64-apple-darwin/06-discard-prompt-native-window.png) | [PNG](x86_64-pc-windows-msvc/06-discard-prompt-native-window.png) | [PNG](x86_64-unknown-linux-gnu/06-discard-prompt-native-window.png) | [PNG](aarch64-unknown-linux-gnu/06-discard-prompt-native-window.png) |

![The unsaved-changes alert sheet on macOS 26](macos-26-aarch64-apple-darwin/06-discard-prompt-native-window.png)

![The TaskDialog on Windows](x86_64-pc-windows-msvc/06-discard-prompt-native-window.png)

![The GNOME message dialog on Linux](x86_64-unknown-linux-gnu/06-discard-prompt-native-window.png)

## What the image shows

The fixture has one staged rename and one staged deletion; the status bar
lists both. The window is inactive behind its sheet, and the close button
carries the edited dot. macOS 26 stacks the three buttons vertically: Save,
Don't Save, Cancel. Return chooses Save, Escape chooses Cancel.

The harness captured the window together with its attached sheet by the
sheet's window ID, then answered Cancel through the sheet. The document kept
both edits.

On Windows the alert is a TaskDialog owned by the ArcForge window, laid out
as Notepad asks about unsaved changes: the caption "ArcForge", the question
as the main instruction, the consequence below it, no icon, and Save, Don't
Save and Cancel with Save as the default. The harness read the three buttons
through UI Automation (control IDs 100, 101 and 2, the `IDCANCEL` button),
captured the dialog with its frame and pressed Cancel with
`TDM_CLICK_BUTTON`.

On Linux the alert is the libadwaita message dialog of `arcforge-alert-gtk`, a direct child process of ArcForge installed next to it (#172). The window is transient for the ArcForge window and modal, with the dialog window type; the harness checked all three and that the helper sits in the application's directory. libadwaita draws its own title and buttons, so the image has no Openbox frame. The question is the heading and the buttons read Cancel,
Don't Save in the destructive style and Save in the suggested style, from
left to right, so the action that keeps the work is at the trailing edge, as
the GNOME guidelines place the affirmative action. Return chooses Save. The
harness closed it with `WM_DELETE_WINDOW`, which ArcForge reads as Cancel.
Openbox centers the dialog on the ArcForge window, which a check by hand
showed; the capture crops to the dialog.

Under KDE Plasma on X11 the same question is a kdialog box in the Plasma
style (#206). The Wayland replay below uses the installed Breeze helper.

## Guarded Save when closing on Wayland

In the packaged app, rename `Guide.txt` to `Revised.txt` in the synthetic
`Close Save.zip` and press Ctrl+W. Choose **Save** in the close prompt using
Return on GNOME or a click on Plasma. The
separate review describes the Unicode Path field that the rename removes.
Press Escape to check that the workspace regains focus, the draft rename
remains, and the archive stays byte-identical. Repeat Close and confirm
both dialogs. The workspace closes the archive and keeps keyboard focus.
A ZIP reader verifies the two entry payloads and their CRCs, the archive
comment, and removal of the Unicode Path field from both headers.

| Desktop | Close prompt | Save review | After Escape | Saved and closed | Replay |
| --- | --- | --- | --- | --- | --- |
| GNOME Shell 46, light | [PNG](gnome-shell-46/light/02-native-close-prompt.png) | [PNG](gnome-shell-46/light/03-guarded-save.png) | [PNG](gnome-shell-46/light/04-canceled-save-kept-draft.png) | [PNG](gnome-shell-46/light/07-saved-and-closed.png) | [JSON](gnome-shell-46/light/replay.json) |
| GNOME Shell 46, dark | [PNG](gnome-shell-46/dark/02-native-close-prompt.png) | [PNG](gnome-shell-46/dark/03-guarded-save.png) | [PNG](gnome-shell-46/dark/04-canceled-save-kept-draft.png) | [PNG](gnome-shell-46/dark/07-saved-and-closed.png) | [JSON](gnome-shell-46/dark/replay.json) |
| Plasma 6.6.7, light | [PNG](plasma-6.6.7/light/02-native-close-prompt.png) | [PNG](plasma-6.6.7/light/03-guarded-save.png) | [PNG](plasma-6.6.7/light/04-canceled-save-kept-draft.png) | [PNG](plasma-6.6.7/light/07-saved-and-closed.png) | [JSON](plasma-6.6.7/light/replay.json) |
| Plasma 6.6.7, dark | [PNG](plasma-6.6.7/dark/02-native-close-prompt.png) | [PNG](plasma-6.6.7/dark/03-guarded-save.png) | [PNG](plasma-6.6.7/dark/04-canceled-save-kept-draft.png) | [PNG](plasma-6.6.7/dark/07-saved-and-closed.png) | [JSON](plasma-6.6.7/dark/replay.json) |

The Plasma frames show the compositor desktop, window decorations, and the
installed Breeze helper. The output was 1440 × 900 at 1× in a 1600 × 1000
capture and the configured ArcForge window was 1140 × 740. The app came from
the x64 Ubuntu 26.04 [release artifact](https://github.com/stokaro/arcforge/actions/runs/47953361900)
for merge checkout `fd86f23d3ca2f17f1675302fab1396c2fd5dcbf9`. The
[replay source and workflow](https://github.com/stokaro/arcforge/tree/7291a47ba709b1b5306565a514c3edc8598759e7)
created the fixture with Python, sent real clicks and keys to nested KWin, and
captured the original light frames in [run 48020478830](https://github.com/stokaro/arcforge/actions/runs/48020478830).
[Run 48022295780](https://github.com/stokaro/arcforge/actions/runs/48022295780)
repeated the light scenario and captured the original dark frames.

GNOME Shell 46 used the packaged Ubuntu 24.04 ARM64 app from the same merge
checkout. Its libadwaita helper drew both alerts on nested Mutter, at the same
output size and scale as Plasma. [Run 48023560111](https://github.com/stokaro/arcforge/actions/runs/48023560111)
captured the light frames. [Run 48025193552](https://github.com/stokaro/arcforge/actions/runs/48025193552)
captured the dark frames and verified the complete flow on both desktops
in both appearances. See the [final replay workflow and probe source](https://github.com/stokaro/arcforge/tree/04e4f0de).

## Capture details

The PNG came from [native CI run 46218125561](https://github.com/stokaro/arcforge/actions/runs/46218125561),
which built the pull request merge commit `b8bb86d6179f`. Its tree,
`c994027e85f7`, is the tree of PR head
[`4e18611cd31b`](https://github.com/stokaro/arcforge/tree/4e18611cd31b2107f83a6a5c3892a0e7aba83b31).
[`capture-provenance.json`](macos-26-aarch64-apple-darwin/capture-provenance.json)
records the runner image, OS build, fixture hash, window IDs and image hash.

| Platform | Captured area | Renderer |
| --- | --- | --- |
| macOS 26.7.2, ARM64 | 1280 × 884, 1×, light. AppKit window with its toolbar, traffic lights and alert sheet | Glow with the native AppKit shell |
| Windows x64 | 352 × 170, 96 DPI, light. The TaskDialog with its native frame, copied from the desktop | Glow; the dialog is comctl32 v6 |
| Linux x64 and ARM64 | 385 × 201, light. The libadwaita dialog, client-side decorated | Glow; the dialog is libadwaita on Openbox under Xvfb |

The Linux PNGs came from [native CI run 46318824240](https://github.com/stokaro/arcforge/actions/runs/46318824240), which built the PR #209 merge commit `b88c20f`. Its tree, `edb91ef`, is the tree of PR head [`5001a64`](https://github.com/stokaro/arcforge/tree/5001a64).

The Windows PNG came from
[native CI run 46259871075](https://github.com/stokaro/arcforge/actions/runs/46259871075),
which built the PR #176 merge checkout `44fec49bdfe3`. Its tree,
`9f3efbe4780e`, is the tree of PR head
[`1f5cdb7997f9`](https://github.com/stokaro/arcforge/tree/1f5cdb7997f93d789ae47dcdf07cac8634c3ad29).
The same run captured Windows ARM64 with the same layout.
Each platform folder has a `capture-provenance.json` with the runner image,
window and process IDs, button evidence and image hash.

## Reproduce

Run `cargo xtask gui-capture --directory target/native-gui/lifecycle` in a
native macOS desktop session at the checked revision; see the
[capture prerequisites](../../docs/native-captures.md). For an interactive run,
generate the fixture with `python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`,
open it, rename one file, delete another and choose File > Close.
