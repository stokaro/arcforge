# Unsaved changes when leaving a document

Close Archive, closing the window, Quit, opening another archive and Revert
to Saved ask before they drop staged edits. The question is the system's own
alert. On macOS it is an AppKit sheet attached to the document window, with
Save as the default button, Don't Save and Cancel.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| Close Archive with staged edits | [PNG](macos-26-aarch64-apple-darwin/06-discard-prompt-native-window.png) | [PNG](x86_64-pc-windows-msvc/06-discard-prompt-native-window.png) | [PNG](x86_64-unknown-linux-gnu/06-discard-prompt-native-window.png) |

![The unsaved-changes alert sheet on macOS 26](macos-26-aarch64-apple-darwin/06-discard-prompt-native-window.png)

![The TaskDialog on Windows](x86_64-pc-windows-msvc/06-discard-prompt-native-window.png)

![The zenity question on Linux](x86_64-unknown-linux-gnu/06-discard-prompt-native-window.png)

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
through UI Automation (control IDs 100, 101 and the system Cancel button 2),
captured the dialog with its frame and pressed Cancel with
`TDM_CLICK_BUTTON`.

On Linux the alert is a zenity 4 question, a direct child process of
ArcForge, shown as a libadwaita message dialog: the question is the heading
and the buttons read Cancel, Don't Save, Save from left to right, so the
action that keeps the work is at the trailing edge, as the GNOME guidelines
place the affirmative action. zenity draws its own title and buttons, so the
image has no Openbox frame. The harness closed it with `WM_DELETE_WINDOW`,
which ArcForge reads as Cancel.

Known differences from the platform guidelines: zenity shows a question icon
next to the consequence, gives no button the suggested style and opens away
from the ArcForge window, because it has no transient parent (#172).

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
| Linux x64 | 453 × 254, light. The zenity window, client-side decorated | Glow; the dialog is zenity 4 on Openbox under Xvfb |

The Windows and Linux PNGs came from
[native CI run 46259871075](https://github.com/stokaro/arcforge/actions/runs/46259871075),
which built the PR #176 merge checkout `44fec49bdfe3`. Its tree,
`9f3efbe4780e`, is the tree of PR head
[`1f5cdb7997f9`](https://github.com/stokaro/arcforge/tree/1f5cdb7997f93d789ae47dcdf07cac8634c3ad29).
The same run captured Windows ARM64 and Linux ARM64 with the same layout.
Each platform folder has a `capture-provenance.json` with the runner image,
window and process IDs, button evidence and image hash.

## Reproduce

Run `cargo xtask gui-capture --directory target/native-gui/lifecycle` in a
native macOS desktop session at the checked revision; see the
[capture prerequisites](../../docs/native-captures.md). For an interactive run,
generate the fixture with `python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`,
open it, rename one file, delete another and choose File > Close.
