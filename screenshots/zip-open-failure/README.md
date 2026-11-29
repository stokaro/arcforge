# Why a file did not open

When a file does not open, ArcForge reads its start and end and says what it
found, in the platform's own alert. The alert offers only the steps that can
work for that file; there is no placeholder text and no unexplained Open
Anyway. The case shown is a ZIP whose download stopped before its central
directory, which offers Scan for Entries and showing the file in the file
manager.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| An incomplete download | [PNG](macos-26-aarch64-apple-darwin/01-incomplete-download-alert.png) | [PNG](x86_64-pc-windows-msvc/01-incomplete-download-alert.png) | [PNG](x86_64-unknown-linux-gnu/01-incomplete-download-alert.png) |

![The open-failure alert sheet on macOS 26](macos-26-aarch64-apple-darwin/01-incomplete-download-alert.png)

![The TaskDialog on Windows](x86_64-pc-windows-msvc/01-incomplete-download-alert.png)

![The zenity question on Linux](x86_64-unknown-linux-gnu/01-incomplete-download-alert.png)

## What the images show

The fixture `Download.zip` is the demo archive cut off at its first central
directory record, as an interrupted download leaves it. The question names
the file and says it is incomplete; the text below says what that usually
means and what to do.

On macOS the alert is an AppKit sheet on the empty ArcForge window. macOS 26
stacks the buttons: Scan for Entries as the default, Show in Finder and
Cancel. The status bar repeats the question, and the error bar keeps the
explanation with the provider's technical reason, since NSAlert has no
disclosure for it. The harness captured the window with its sheet by window
ID and answered Cancel.

On Windows the alert is a TaskDialog owned by the ArcForge window: the
caption "ArcForge", the question as the main instruction, the explanation
below it, Scan for entries and Open file location as buttons, Cancel, and
the technical reason under See details. The harness read the buttons through
UI Automation (control IDs 100, 101 and 2, the `IDCANCEL` button), captured
the dialog with its frame from the desktop and pressed Cancel with
`TDM_CLICK_BUTTON`.

On Linux the alert is a zenity 4 question, a direct child process of
ArcForge: the question is the heading, and the buttons read Cancel, Show in
Folder and Scan for Entries from left to right, with the action at the
trailing edge as the GNOME guidelines place it. zenity draws its own title
and buttons, so the image has no window manager frame. The harness closed it
with `WM_DELETE_WINDOW`, which ArcForge reads as Cancel.

Known differences from the platform guidelines: the Windows dialog in
these captures has no icon (since #191 it shows the error icon, as the
[test alert captures](../archive-test/README.md) show); zenity shows a
question icon, gives no button the suggested
style and opens away from the ArcForge window, since it has no transient
parent (#172); on macOS and Linux the technical reason is in the error bar,
not in the alert.

## Capture details

The PNGs came from
[native CI run 46301706067](https://github.com/stokaro/arcforge/actions/runs/46301706067),
which built the PR #187 merge commit `d4af845`. Its tree, `03f8020`, is the
tree of PR head
[`07e8ab5`](https://github.com/stokaro/arcforge/tree/07e8ab5af7d3d77e092f95f2d5f14350216483e9).
The same run captured Windows ARM64, Linux ARM64 and macOS on x86_64 with
the same layout. Each platform folder has a `capture-provenance.json` with
the runner image, fixture hashes, window and process IDs, button evidence
and image hash.

| Platform | Captured area | Renderer |
| --- | --- | --- |
| macOS 26.7.2, ARM64 | 1280 × 884 pixels, 1×, light. AppKit window with its toolbar, traffic lights and alert sheet | Glow with the native AppKit shell |
| Windows x64 | 479 × 174 pixels, 96 DPI, light. The TaskDialog with its native frame, copied from the desktop | Glow; the dialog is comctl32 v6 |
| Linux x64 | 560 × 236 pixels, light. The zenity window, client-side decorated | Glow; the dialog is zenity 4 on Openbox under Xvfb |

## Reproduce

Run `cargo xtask gui-capture --directory target/native-gui/open-failure` in a
native desktop session at the checked revision; see the
[capture prerequisites](../../docs/native-captures.md). The harness writes
`Download.zip` next to the demo fixture. For an interactive run, generate the
fixture with `python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`,
cut the copy before the first `PK\x01\x02` signature and open it.
