# Unsaved changes when leaving a document

Close Archive, closing the window, Quit, opening another archive and Revert
to Saved ask before they drop staged edits. The question is the system's own
alert. On macOS it is an AppKit sheet attached to the document window, with
Save as the default button, Don't Save and Cancel.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| Close Archive with staged edits | [PNG](macos-26-aarch64-apple-darwin/06-discard-prompt-native-window.png) | [Later PNG](../native-alerts-and-paths/x86_64-pc-windows-msvc/06-discard-prompt-native-window.png) | [Later PNG](../native-alerts-and-paths/x86_64-unknown-linux-gnu/06-discard-prompt-native-window.png) |

This page retains the original macOS capture. The later Windows and Linux
images have their own source revisions, platform details and cancellation
evidence in the [native alerts and paths gallery](../native-alerts-and-paths/README.md).

![The unsaved-changes alert sheet on macOS 26](macos-26-aarch64-apple-darwin/06-discard-prompt-native-window.png)

## What the image shows

The fixture has one staged rename and one staged deletion; the status bar
lists both. The window is inactive behind its sheet, and the close button
carries the edited dot. macOS 26 stacks the three buttons vertically: Save,
Don't Save, Cancel. Return chooses Save, Escape chooses Cancel.

The harness captured the window together with its attached sheet by the
sheet's window ID, then answered Cancel through the sheet. The document kept
both edits.

## Original macOS capture details

The PNG came from [native CI run 46218125561](https://github.com/stokaro/arcforge/actions/runs/46218125561),
which built the pull request merge commit `b8bb86d6179f`. Its tree,
`c994027e85f7`, is the tree of PR head
[`4e18611cd31b`](https://github.com/stokaro/arcforge/tree/4e18611cd31b2107f83a6a5c3892a0e7aba83b31).
[`capture-provenance.json`](macos-26-aarch64-apple-darwin/capture-provenance.json)
records the runner image, OS build, fixture hash, window IDs and image hash.

| Platform | Captured area | Renderer |
| --- | --- | --- |
| macOS 26.7.2, ARM64 | 1280 × 884, 1×, light. AppKit window with its toolbar, traffic lights and alert sheet | Glow with the native AppKit shell |

At this historical revision, Windows used Yes / No / Cancel and neither
Windows nor Linux had native-alert capture evidence. PR #168 added explicit
Windows TaskDialog labels and the external observers. The later gallery
records the actual **Save / Don't Save / Cancel** TaskDialog and the native
zenity question, their targeted cancellation and the retained staged edits.

## Reproduce

Run `cargo xtask gui-capture --directory target/native-gui/lifecycle` in a
native macOS desktop session at the checked revision; see the
[capture prerequisites](../../docs/native-captures.md). For an interactive run,
generate the fixture with `python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`,
open it, rename one file, delete another and choose File > Close.
