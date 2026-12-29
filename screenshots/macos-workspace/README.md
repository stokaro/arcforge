# Mac archive windows

These are original Mac windows from [the second workspace run](https://github.com/stokaro/arcforge/actions/runs/52413464317)
for [#1203](https://github.com/stokaro/arcforge/issues/1203). The clean
checkout used merge `47685b2c53dffc35e6be4fd9f749c3bfb7879711` of
`943324448` with `2b22194e6`. Use the [state index](../../docs/verification/macos-workspace.md)
to find the corresponding interaction and the separate outcome tests.

## Selection, edits and recovery

[Native capture](https://github.com/stokaro/arcforge/actions/runs/52413464317/artifacts/18100298455)
ran on a hosted Apple silicon Mac with macOS 26.7.3 (25G342), eframe
Metal, a 1600 × 1200 display at 1× and the AppKit shell. The build was
`cargo build --locked --target aarch64-apple-darwin -p arcforge --features native-capture`.
The original window PNGs include native chrome and attached sheets.
All are 1280 × 800 points in Light appearance except where noted.

On a disposable hosted Mac, set `ARCFORGE_CAPTURE_TEXTEDIT=1` and
`ARCFORGE_VERIFY_OUTLINE_SCROLL=1` and run
`cargo xtask gui-capture --target aarch64-apple-darwin --directory "$out"`
in a fresh output directory. The capture creates `workspace-demo.zip`
with [the image fixture](../../scripts/generate_ui_fixture.py) and
`--images`. The scene numbers refer to `capture-run.json`. The source
revision and native frame digests were checked before copying the files.

| Scene | Action and visible result |
| --- | --- |
| [01 · Image](01-image.png) | In scene 02, rename Guide.txt and select Photos/Color-study.png. Wait for all nine tiles. The inactive window shows the path and one count beside it. The status shows the edit and verification. |
| [02 · Compact](02-compact.png) | In scene 61, narrow the window to 900 × 800 with Guide.txt selected. The toolbar overflows and the preview action stays beside the title. The path shortens before the filename. |
| [03 · Staged changes](03-staged.png) | In scene 41, switch to Dark, show only staged changes and select README.txt. The edited dot, move, new folder and copy survive filtering. The text preview and the 226-byte total refer to the highlighted item. |
| [04 · Source conflict](04-source-changed.png) | In scene 30, stage a deletion in workspace-save.zip, change the file outside the app and request Save. The Reopen banner and the pending deletion remain. The run separately verified that the external bytes survived. |
| [05 · Damaged entry](05-damaged.png) | In scene 46, test Damaged.zip, a copy with a byte inverted in Documents/Guide.txt. Wait for one damaged member and 13 intact members. The sheet offers Select Damaged Entries. The [selection test](../../crates/ui-egui/src/tests/testing.rs) checks what happens after that choice. |
| [06 · Password retry](06-password.png) | In scene 81, open a copy of the [encrypted RAR fixture](../../tests/fixtures/rars/rar50/header_encrypted.rar) and enter a wrong password. The retry has an empty focused secure field. Remember is unchecked. |
| [07 · Background work](07-operations.png) | In scene 120, select Documents with two operations active. The path strip shows one folder and 615 B. The status strip has a separate operations control and two pending edits. The progress indicator varies by frame. |

The wide outline leaves roughly half the window to the archive. The
system font, row stripes and separators remain distinct at 1×. The
inactive selection in 01 is gray. The active selection in 03 is blue.
In 02 the middle pane is about 284 points wide. The modified date is
partly visible at the scrolling edge. The shorter toolbar title and
intermediate path components leave room for the member name. Neither
the count nor the small metadata text overlaps the image or its action.

## Packaged keyboard run

[08 · Outline in Dark appearance](08-outline-dark.png) is from the
[direct package replay](https://github.com/stokaro/arcforge/actions/runs/52413464317/job/162131163433)
on macOS 15.8.3 (24H241), Apple silicon, 1024 × 768 at 1×. The capture
includes the entire 1024 × 684 window. The runner built and verified
the full direct download using `cargo xtask package` and
`cargo xtask verify-package`, both with `--target aarch64-apple-darwin`.
The [integration script](../../scripts/check_macos_full_integration.sh)
creates Field notes.zip with [the workspace fixture](../../scripts/macos_workspace.py).
In Outline, press Down to Illustrations, Right, then Down. The selected
Alpine lake.png row, nine tiles, path and 7.6 KiB count agree. The
rightmost Kind column is partially visible at the edge.

Only the first step passed in this run. The next assertion expected the
leaf name in List, which exposes the full path. The earlier capture also
showed that the app restored its own frame. The revised driver requests
the two sizes through Accessibility and checks them before capture.
The images here do not establish later keyboard steps, Intel behavior,
VoiceOver speech or motion cadence. This change targets only macOS.

## Repeated upgrade request

[09 · Request already sent](09-already-requested.png) is the
[L05 purchase replay](https://github.com/stokaro/arcforge/actions/runs/52413464317/job/162144075169)
on macOS 27.0.1 (26A434), Apple silicon, 1024 × 768 at 1×. The native
window in Light appearance measures 720 × 570 points including its title
bar. The same source revision was built with
`cargo xtask package --target aarch64-apple-darwin --variant app-store`
and checked with the matching `verify-package` command.

Use the [local test store](../../scripts/check_macos_store_purchases.py)
on a disposable runner. Buy Pro, enable Ask to Buy, request the upgrade
twice and wait for the information icon. Pro alone shows Bought. The
message fits above Restore Purchases without covering the trial or price.
The host counted exactly one pending request. It then approved the request
and verified both purchases. Both cards reflected ownership in the open
window. The later confirmation sheet test failed before it could cancel.
The prices belong to Xcode's test store.
