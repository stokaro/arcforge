# Save external edits back into an archive

Open `Documents/Guide.txt` from `workspace-editor-source.zip` in the default
editor. Save a change in the editor and return to ArcForge, which asks once
for each settled change. **Update** stages the replacement of that entry, and
saving the archive writes it. **Not Now** keeps watching and asks again after
the next change. **Stop Watching** keeps the edited copy and stops asking.

![AppKit alert asking whether to update Guide.txt](macos-26-aarch64-apple-darwin/01-update-question.png)

| Desktop | Question | Capture area |
| --- | --- | --- |
| macOS 26.7.3 ARM64 | [AppKit alert](macos-26-aarch64-apple-darwin/01-update-question.png) | 1280 × 800 window and alert |
| Windows Server 2025 x64 | [Win32 TaskDialog](x86_64-pc-windows-msvc/01-update-question.png) | 428 × 200 native dialog frame |
| Ubuntu 24.04.5 x64 | [libadwaita dialog](x86_64-unknown-linux-gnu/01-update-question.png) | 557 × 211 X11 window frame |
| Ubuntu 24.04.5 ARM64 | [libadwaita dialog](aarch64-unknown-linux-gnu/01-update-question.png) | 557 × 211 X11 window frame |

**Save As** writes a new archive. The Inspector shows the updated
`Guide.txt` in the saved copy, with the original archive intact.

![Inspector preview with the line added in another application](macos-26-aarch64-apple-darwin/02-saved-copy.png)

## Capture provenance

The [#838 capture run](https://github.com/stokaro/arcforge/actions/runs/49109626314)
built PR head `9d179ef4ee6f089e65a885ec872d4ccfff27dca9` with the
`ci-screenshots` label. The macOS frames come from the
[macOS 26 ARM64 job](https://github.com/stokaro/arcforge/actions/runs/49109626314/job/151066303225),
which uses Metal with AppKit. The
[Windows x64 job](https://github.com/stokaro/arcforge/actions/runs/49109626314/job/151066674572)
uses the Glow renderer and an owned Win32 TaskDialog, captured as a native
frame. The [Linux x64](https://github.com/stokaro/arcforge/actions/runs/49109626314/job/151066674636)
and [ARM64](https://github.com/stokaro/arcforge/actions/runs/49109626314/job/151066674575)
jobs use Glow with Openbox on Xvfb and the bundled GTK helper. On Windows and
Linux the observer checks that **Update** is the question's default action,
then presses it in the native dialog.

## Reproduce

Run `cargo xtask gui-capture --directory target/native-gui/editor-save-back`
in a [supported desktop session](../../docs/native-captures.md). Scenes
109–111 exercise the native editor handoff, the approval dialog, and the
saved ZIP. The harness writes a known edit to the private working copy after
handoff and checks the archive result. On Linux it also checks the bytes
delivered to the process-local fixture editor.

The independent ZIP check compares every member in the source and saved
archives. Only `Documents/Guide.txt` gains `Edited in another app.`. The
source SHA-256 stays the same, all temporary copies owned by the replay are
gone after normal exit, and the unrelated directory is preserved.
