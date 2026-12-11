# Native workspace states

Fourteen matched states on macOS, Windows and Linux X11 at
[0beb2403](https://github.com/stokaro/arcforge/commit/0beb240341401bd2a7f1966125a57898058941b9).
The macOS and Linux X11 frames come from the native GUI jobs of [one CI
run](https://github.com/stokaro/arcforge/actions/runs/48711219105). A pull
request run checks out GitHub's test merge; its tree is the same as that
commit's. The Windows frames come from [a
capture](https://github.com/stokaro/arcforge/actions/runs/48719472564) of the
probe commit
[e90f75e7](https://github.com/stokaro/arcforge/commit/e90f75e705e254d0392e850ade4f932d2f9f6d4a).
It holds the same product code and differs only in its workflow file and the
two capture scripts of
[d20cf030](https://github.com/stokaro/arcforge/commit/d20cf030c3afad91c20d6c6f6daf1d72be3815b4),
which keep the tooltip of a resting pointer and a highlighted Close button out
of the frames. Fourteen states of GNOME and Plasma Wayland come from a package
of the earlier commit
[e1087158](https://github.com/stokaro/arcforge/commit/e10871583736f66e3d27a57b13dac5f383ba53a4).
They still show the current Linux program: only a test, documents, the license
list and one Windows source file of winit [changed between the two
commits](https://github.com/stokaro/arcforge/compare/e10871583736f66e3d27a57b13dac5f383ba53a4...0beb240341401bd2a7f1966125a57898058941b9).

Everything is in the Light theme at 1× app zoom and 1× display scale. Each
PNG is the unedited original and matches the SHA-256 in its capture report;
the [provenance record](record.json) has the commit, scene, original file,
capture API, frame size and system version for each.

The archives are a generated workspace-demo.zip, the registered Info-ZIP
split set and the header-encrypted RAR 5 test file of rars. [Workspace
fixture](../../scripts/generate_ui_fixture.py) · [Split ZIP
fixture](../../tests/fixtures/split-zip-sets.hex) · [Encrypted
RAR](../../tests/fixtures/rars/rar50/header_encrypted.rar) · [Scene and
readiness procedure](../../docs/native-captures.md)

| State | macOS 26.7 ARM64 | Windows 11 ARM64 | Ubuntu 24.04 X11 | Recorded interaction |
| --- | --- | --- | --- | --- |
| Fresh start | [Workspace](macos-arm64/fresh-start.png) | [Workspace](windows-arm64/fresh-start.png) | [Workspace](linux-x11/fresh-start.png) | Start ArcForge with a new profile and no archive. The first frame has the drop target, Open and New Archive, and an empty Inspector. |
| Loaded | [Text preview](macos-arm64/loaded-preview.png) | [Text preview](windows-arm64/loaded-preview.png) | [Text preview](linux-x11/loaded-preview.png) | Select Documents/Guide.txt and wait for the full 170-byte CRC32-verified preview. |
| Dirty | [Staged rename](macos-arm64/staged-rename.png) | [Staged rename](windows-arm64/staged-rename.png) | [Staged rename](linux-x11/staged-rename.png) | Rename Guide.txt to Handbook.txt. The selection retains its identity and the pending-change count is one. |
| Saved | [Saved copy](macos-arm64/saved-copy.png) | [Saved copy](windows-arm64/saved-copy.png) | [Saved copy](linux-x11/saved-copy.png) | The edited copy opens with zero pending renames or removals. An independent ZIP reader checks the saved payload and CRC. |
| Changed on disk | [Save refused](macos-arm64/source-changed.png) | [Save refused](windows-arm64/source-changed.png) | [Save refused](linux-x11/source-changed.png) | Stage a deletion, replace the archive from outside, then choose Save. ArcForge leaves the new file as it is, keeps the staged deletion, disables Save and offers Reopen. |
| Empty after close | [Workspace](macos-arm64/empty-after-close.png) | [Workspace](windows-arm64/empty-after-close.png) | [Workspace](linux-x11/empty-after-close.png) | Close the archive and confirm that the drop target and Open and New Archive buttons are present. |
| Extraction options | [Extract form](macos-arm64/extract-options.png) | [Extract form](windows-arm64/extract-options.png) | [Extract form](linux-x11/extract-options.png) | Select the Documents folder, choose Extract and the folder Projects. The form proposes extracting directly into it, because everything is inside one folder. |
| Extraction conflict | [Conflict list](macos-arm64/extract-conflicts.png) | [Conflict list](windows-arm64/extract-conflicts.png) | [Conflict list](linux-x11/extract-conflicts.png) | Projects already holds two of the files. The list asks about each one. Only one has a choice, so Extract is off, and nothing is written yet. |
| Add canceled | [Returned outline](macos-arm64/add-canceled.png) | [Returned outline](windows-arm64/add-canceled.png) | [Returned outline](linux-x11/add-canceled.png) | Cancel adding a file. The original workspace-demo.zip outline returns with its five top-level rows and no staged disk input. |
| Incomplete archive | [Alert](macos-arm64/incomplete-zip-alert.png) | [Alert](windows-arm64/incomplete-zip-alert.png) | [Alert](linux-x11/incomplete-zip-alert.png) | Open the truncated Download.zip. The alert identifies an incomplete archive and offers Scan for Entries. |
| Recovered | [Archive Info](macos-arm64/recovered-zip.png) | [Archive Info](windows-arm64/recovered-zip.png) | [Archive Info](linux-x11/recovered-zip.png) | Choose Scan for Entries. The entries found open read-only, and Info says why saving is unavailable. |
| Read-only split ZIP | [Volume sizes](macos-arm64/read-only-zip.png) | [Volume sizes](windows-arm64/read-only-zip.png) | [Volume sizes](linux-x11/read-only-zip.png) | Open Field.z01 and select Info. The Inspector lists all three volumes and their combined size without cutting a number, and reports Save Copy as unavailable. |
| Password | [Prompt](macos-arm64/password-prompt.png) | [Prompt](windows-arm64/password-prompt.png) | [Prompt](linux-x11/password-prompt.png) | Open locked.rar, whose list of entries is encrypted. The platform's own password prompt asks before anything is shown. |
| Wrong password | [Second prompt](macos-arm64/wrong-password-retry.png) | [Second prompt](windows-arm64/wrong-password-retry.png) | [Second prompt](linux-x11/wrong-password-retry.png) | Answer with a wrong password. The same prompt returns and says so. Cancel leaves the file closed. |

Every scene runs through the ordinary commands and worker, and the capture
stops if the state behind it is not the one named here. The sources of the
opened archives are hashed before and after.

The macOS frames show the whole AppKit window at 1280 × 800 pt. The saved copy
looks inactive there, because an earlier scene opened a file in another app.
The Windows frames include the system caption and menu bar where the scene
checks native controls, and the client area otherwise. The Linux workspace
frames show the 1280 × 800 client area; the GTK alerts and password prompts
are separate windows there and are captured on their own.

[macOS artifact](https://github.com/stokaro/arcforge/actions/runs/48711219105/artifacts/16486154911) ·
[Windows artifact](https://github.com/stokaro/arcforge/actions/runs/48719472564/artifacts/16490206950) ·
[Linux X11 artifact](https://github.com/stokaro/arcforge/actions/runs/48711219105/artifacts/16487491159)

## Controls changed with this set

The review of these frames led to the changes below. Each link shows the
result in this set.

| Change | Frames |
| --- | --- |
| [#734](https://github.com/stokaro/arcforge/issues/734): Extract comes before Cancel in the Windows conflict list | [Windows](windows-arm64/extract-conflicts.png) |
| [#735](https://github.com/stokaro/arcforge/issues/735): labels and table text line up in the macOS sheets | [Extract form](macos-arm64/extract-options.png) · [Conflict list](macos-arm64/extract-conflicts.png) · [Filename Encoding](macos-arm64/filename-encoding.png) |
| [#736](https://github.com/stokaro/arcforge/issues/736): the Implementation value wraps in a narrow Inspector | [GNOME](gnome-wayland/12-recovered-entries.png) · [Plasma](plasma-wayland/12-recovered-entries.png) |
| [#737](https://github.com/stokaro/arcforge/issues/737): the Inspector tabs keep the width of their control on macOS 26 | [macOS](macos-arm64/staged-rename.png) |
| [#740](https://github.com/stokaro/arcforge/issues/740): a focused text field has a border in the accent color | [GNOME](gnome-wayland/08-filtered-outline.png) · [Plasma](plasma-wayland/08-filtered-outline.png) · [Windows](windows-arm64/focused-search.png) |
| [#740](https://github.com/stokaro/arcforge/issues/740): the rename editor fits its row | [macOS](macos-arm64/rename-editor.png) · [Windows](windows-arm64/rename-editor.png) · [X11](linux-x11/rename-editor.png) |

No capture scene has a focused search field on Windows. That frame comes from
the dead key check on Windows 11 ARM64, which types into Search with the
keyboard: [run](https://github.com/stokaro/arcforge/actions/runs/48711898922)
·
[artifact](https://github.com/stokaro/arcforge/actions/runs/48711898922/artifacts/16485663352)
· [report](windows-arm64/focused-search.json). The border in the Dark theme
has a unit test and no frame.

## macOS archive filter

The matching package at 42890c6e ran on macOS 26.7.2 ARM64 in Light and
Dark. Quartz Command-F focused the native AppKit Search field. Typing
readme left only Readme.txt in Outline. Command-A and Delete cleared
Search, restored Guide.txt and Readme.txt, and left both the application
and Search field focused. The ZIP stayed byte-identical. The composed
frames include the toolbar and the complete 1280 × 800 pt window at 1×.
The filter changes the visible Outline rows and keeps the Inspector's
archive-wide count at two.

| Appearance | Active query | Cleared query | Report |
| --- | --- | --- | --- |
| Light | [Filtered](macos-arm64/filter-light/01-filtered-archive.png) | [Restored](macos-arm64/filter-light/02-filter-cleared.png) | [Replay](macos-arm64/filter-light/replay.json) |
| Dark | [Filtered](macos-arm64/filter-dark/01-filtered-archive.png) | [Restored](macos-arm64/filter-dark/02-filter-cleared.png) | [Replay](macos-arm64/filter-dark/replay.json) |

[Native driver](https://github.com/stokaro/arcforge/blob/262f536d6de2e21a36bdaf9ffefce989aadd28ca/scripts/check_macos_archive_filter.swift) ·
[Light artifact](https://github.com/stokaro/arcforge/actions/runs/48087141409/artifacts/16178553948) ·
[Dark artifact](https://github.com/stokaro/arcforge/actions/runs/48087141409/artifacts/16178667909)

## GNOME and Plasma Wayland

The Linux x86_64 package of e1087158 ran in GNOME Shell 46.0 on Ubuntu 24.04.5
LTS and KWin and Plasma 6.6.7 on Ubuntu 26.04.1 LTS. A driver used it as a
person would, with keys, the portal file choosers and accessibility actions.
ArcForge ran at 1× within the 1440 × 900 compositor output; the frames show
the whole 1600 × 1000 screen with the native window chrome.

| State | GNOME Wayland | Plasma Wayland | Verified interaction |
| --- | --- | --- | --- |
| Fresh start | [Frame](gnome-wayland/00-fresh-start.png) | [Frame](plasma-wayland/00-fresh-start.png) | A new portable profile starts with the archive actions and an empty Inspector. |
| Loaded | [Frame](gnome-wayland/04-workspace-focus.png) | [Frame](plasma-wayland/04-workspace-focus.png) | The desktop's Open portal loaded the fixture. The detached Preview copied all 36 bytes, and Escape returned focus and selection to Guide.txt. |
| Filtered | [Frame](gnome-wayland/08-filtered-outline.png) | [Frame](plasma-wayland/08-filtered-outline.png) | Typing notes in Search reduced the Outline to Notes.txt. The accent border shows that the field has the keyboard focus. Archive Info kept the two-entry total. |
| Filter cleared | [Frame](gnome-wayland/09-filter-cleared.png) | [Frame](plasma-wayland/09-filter-cleared.png) | Ctrl+A and Backspace cleared the search and restored both rows. |
| Read-only split ZIP | [Frame](gnome-wayland/10-split-zip-read-only.png) | [Frame](plasma-wayland/10-split-zip-read-only.png) | Field.z01 opened the three-volume set. Text recognition on the frame found every byte count and the total, and Save copy is unavailable. |
| Incomplete archive | [Frame](gnome-wayland/11-incomplete-zip-alert.png) | [Frame](plasma-wayland/11-incomplete-zip-alert.png) | Opening Download.zip without its central directory showed the GTK alert. Escape returned focus to the empty workspace. |
| Recovered | [Frame](gnome-wayland/12-recovered-entries.png) | [Frame](plasma-wayland/12-recovered-entries.png) | Return on the same alert chose Scan for Entries. Both entries opened read-only in the same window. |
| Changed on disk | [Frame](gnome-wayland/13-source-changed.png) | [Frame](plasma-wayland/13-source-changed.png) | Another file replaced the archive while a deletion was staged. Ctrl+S left that file unchanged, kept the deletion and offered Reopen. Undo restored the row. |
| Extraction options | [Frame](gnome-wayland/14-extract-options.png) | [Frame](plasma-wayland/14-extract-options.png) | Extract All and the desktop's folder chooser led to the form. The archive has one folder, so the form proposes extracting directly into the chosen one. |
| Extraction conflict | [Frame](gnome-wayland/15-extract-conflicts.png) | [Frame](plasma-wayland/15-extract-conflicts.png) | Extract All into a folder that holds both files listed two items, and the folder was still unchanged. |
| Extraction finished | [Frame](gnome-wayland/16-extraction-kept-both.png) | [Frame](plasma-wayland/16-extraction-kept-both.png) | Keep both and Extract wrote two new files next to the earlier ones, whose bytes stayed the same. |
| Password | [Frame](gnome-wayland/17-password-prompt.png) | [Frame](plasma-wayland/17-password-prompt.png) | Locked.rar showed the GTK password prompt before any entry name. |
| Wrong password | [Frame](gnome-wayland/18-wrong-password-retry.png) | [Frame](plasma-wayland/18-wrong-password-retry.png) | A wrong password brought the prompt back with the reason. |
| Opened with the password | [Frame](gnome-wayland/19-encrypted-archive.png) | [Frame](plasma-wayland/19-encrypted-archive.png) | The right password opened the archive in the same window. |

Canceling the GTK and KDE Save As portals preserved the staged deletion.
Saving on retry opened a new archive whose sole entry passed independent
content and CRC checks. Every source archive stayed byte-identical, except
the one that the driver itself replaced. Plasma showed the GTK alerts of the
portable package; the optional KDE companion was outside this replay.

- [GNOME replay](gnome-wayland/replay.json) · [Capture provenance](gnome-wayland/capture.json) · [Original artifact](https://github.com/stokaro/arcforge/actions/runs/48706766992/artifacts/16483898667)
- [Plasma replay](plasma-wayland/replay.json) · [Capture provenance](plasma-wayland/capture.json) · [Original artifact](https://github.com/stokaro/arcforge/actions/runs/48706766992/artifacts/16483699607)
- [Native driver and fixtures](https://github.com/stokaro/arcforge/blob/e10871583736f66e3d27a57b13dac5f383ba53a4/scripts/check_wayland_open_preview_save.py) · [Passing run on both desktops](https://github.com/stokaro/arcforge/actions/runs/48706766992)

## Related galleries

- The [fresh-start replays](../compact-startup-workspace/README.md) cover
  both appearances at compact widths and elevated zoom.
- The [system Open and Save As replays](../native-archive-workflow/README.md)
  record native pickers, Preview, cancellation, and original-byte
  preservation on macOS, Windows, GNOME Wayland, and Plasma Wayland.
- The [filtered-listing replays](../scoped-listing/README.md) cover Windows,
  GNOME, and Plasma.
- The [compact split ZIP replays](../split-zip-appledouble/compact-volume-sizes/README.md)
  show the volume sizes at a 300-point Inspector, on Windows x64 as well.
- The [recovery replays](../zip-open-failure/README.md) choose Scan for
  Entries on macOS and Plasma.
- The [password prompt gallery](../rar-support/README.md) shows the prompt,
  its retry and its cancellation on each platform.
