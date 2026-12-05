# Browse, create and edit RAR archives

Scenes 70–78 and 81 of the native capture sequence open a solid RAR 5 archive,
plan a solid RAR 4 archive, ask for the password of a RAR whose headers are
encrypted, and save a deleted and a renamed entry to a new RAR. Each platform shows its own dialogs.

`Field Notes.rar` is decoded from `tests/fixtures/rar-field-notes.hex`. RAR 6.24
made it with `rar a -ma5 -m3 -s -rr3% -zcomment.txt -tl -idq` from the inputs of
`scripts/generate_rar_fixture_inputs.py`: seven entries, solid compression, a
recovery record and an archive comment (SHA-256
`85fadb8bee14db75fa7fd3b779e25640a9aad544482dc3f095be25e49837c77a`). The
harness writes a `Station Log` folder with `readings.csv` and `notes.txt` for
the New Archive scenes. `locked.rar` is a copy of rars's
`rar50/header_encrypted.rar` (SHA-256
`52b27e973012de863d431f40001a86bf16e538e04c718bcee398b3339b6caf86`), and the
existing Save As target `Field Notes copy.rar` is a copy of
`rar50/multifile.rar` (SHA-256
`21cc49678dc2133f61e98acb3f2aa4f92bd7373a8f5e9a3d0087062e40ea5936`).

After each of scenes 70 to 74 the driver checks that both RAR fixtures, the
Station Log files and the Save As target are unchanged and that no other RAR
exists. Scene 76's Replace review was canceled on every OS. The driver checked
that the private stage existed while the review was open; in scene 77 it
checked that `Field Notes.rar` and `Field Notes copy.rar` kept their bytes and
that the stage was removed. Scene 78 saves to the new name
`Field Notes edited.rar`, which asks no review. After the run,
`arcforge-cli list --container` had to show the source's entries without
`Journal/2026-11-28.txt` and with `About.txt` in place of `README.txt`, in the
same order and with the same kinds, sizes, CRC32s and times; `test` had to
report the copy verified; and `info` had to read back the comment, RAR 5,
Solid Yes and Recovery record Yes. The saved copy has six entries and SHA-256
`e6aad3253a94b25d317b99414765ab0b9da52860276e7c8e74651fb7c7a6d254` on all
three platforms. Every check passed in the run below. The
[capture documentation](../../docs/native-captures.md#run-and-inspect) lists
the readiness record of each scene.

All three platforms come from one CI run, 47199277315, on PR merge snapshot
`ef36b2b166ba01aa987cadf85009ffa14c026540` at head `52d4a9a`, with no local
changes, built with the pinned Rust 1.100.1 toolchain, locked dependencies and
the `native-capture` debug build. Every scene is in the light appearance at 1×.
Scene 73 (`04-new-rar-review.png`) on every platform and scene 76
(`07-save-review.png`) on macOS were captured again for PR #488; see
[Recapture for PR #488](#recapture-for-pr-488). Scenes 74 and 81, the password
prompt, come from a later run; see [Recapture for PR #516](#recapture-for-pr-516).

| Scene | Capture | File |
| --- | --- | --- |
| 70 | Entry details for readings.csv | `01-entry-details.png` |
| 71 | Archive Info | `02-archive-info.png` |
| 72 | Solid Compression warning | `03-new-rar-solid.png` |
| 73 | Review New RAR Archive | `04-new-rar-review.png` |
| 74 | Password prompt for encrypted headers | `05-encrypted-open.png` |
| 75 | Staged deletion and rename | `06-staged-edit.png` |
| 76 | Replace review for Save As | `07-save-review.png` |
| 77 | After the review was canceled | `08-save-canceled.png` |
| 78 | Saved and reopened copy | `09-saved-copy.png` |
| 81 | Password prompt after a wrong password | `10-wrong-password-retry.png` |

## macOS 26

Apple Silicon with macOS 26.7.2 (25G332), GitHub image macos26
20261123.0526.1. The helper set the runner desktop to 1600 × 1200 for the
session. The workspace PNGs are 1280 × 800 captures of the native window by its
CoreGraphics window ID, with the window frame and AppKit toolbar and without
the shadow. CoreGraphics identified each AppKit sheet and its owner window.
03, 04 and 07 capture the sheet's visible screen region; 05 is the whole window
with its sheet.
[macOS 26 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47199277315/artifacts/15772685968)

| Scene | What to verify |
| --- | --- |
| [01 Entry details](aarch64-apple-darwin/01-entry-details.png) | The title reads Field Notes.rar. Field Notes and Data are expanded, readings.csv has the full-row selection, Journal stays collapsed and README.txt follows. The File tab shows 1629 bytes · CRC32 verified over a colored CSV preview, then Path Field Notes/Data, Size 1.6 KiB (1,629 bytes), Compressed 576 bytes, Attributes -rw-r--r--, Ratio 35% and the RAR rows Method Normal, Dictionary 1 MiB, Solid No and Host OS Unix. Add, New Folder and Save are dimmed in the toolbar; Delete is available. The path bar ends at readings.csv. |
| [02 Archive info](aarch64-apple-darwin/02-archive-info.png) | Nothing is selected and the Info tab is chosen. Archive metadata lists Provider rars 0.13.2+arcforge, Volumes 1, Encrypted entries 0, Header encryption No, Save copy Supported, Version RAR 5, Solid Yes, Recovery record Yes and Dictionary 1 MiB, then Implementation Native Rust, bundled, and the note that payload integrity has not been verified for the entire archive. No operation is listed as unavailable. View and Delete are dimmed. |
| [03 Solid warning](aarch64-apple-darwin/03-new-rar-solid.png) | The 260 × 388 sheet is titled Solid Compression. It explains that extracting one file decodes the files before it, and that programs built on libarchive, such as tar on Windows, cannot open solid RAR 4 archives (libarchive pull request 3936). Not Solid is the default button, followed by Solid and Cancel. All text fits. The observer chooses Solid. |
| [04 Review](aarch64-apple-darwin/04-new-rar-review.png) | Recaptured for PR #488. The 492 × 551 sheet is titled Review New RAR Archive and reads 3 entries · 64 B · RAR 4 · Normal · Solid · RAR archive, No password., and No time or size limit · progress is shown and Stop cancels. The metadata note and the same libarchive warning follow. The read-only list shows Station Log/, Station Log/notes.txt and Station Log/readings.csv. Six buttons are stacked: Choose Destination… (default, with the accent fill), Compression Options…, Password…, Volumes…, Add More Inputs… and Cancel, with no One ZIP per Input. All labels fit. The observer cancels, so no RAR is written. |
| [05 Password](aarch64-apple-darwin/05-encrypted-open.png) | Recaptured for PR #516. The 1280 × 800 window has no document open and is titled Untitled. It holds the 312 × 202 sheet Enter the password for “locked.rar”. with the detail Its list of files is encrypted. ArcForge keeps the password only while the archive is open., one secure field with the Password placeholder and the focus ring, the unchecked Remember this password in my keychain, and Cancel and OK side by side, OK as the default with the accent fill. No error bar is behind the sheet. The harness answers Cancel. |
| [10 Wrong password](aarch64-apple-darwin/10-wrong-password-retry.png) | Recaptured for PR #516. The same 312 × 186 sheet after a wrong password: the detail reads The password is not correct. Try again., the field is empty and focused, and the keychain choice and buttons are unchanged. The request uses the warning style, which the sheet does not show without an icon. |
| [06 Staged edit](aarch64-apple-darwin/06-staged-edit.png) | The title shows Edited under Field Notes.rar and the close button has the unsaved dot. Every folder is expanded; 2026-11-28.txt is gone from Journal, and About.txt replaces README.txt with the rename badge on its icon and the selection. Field Notes totals 2.1 KiB and Journal 153 B. The File tab shows 368 bytes · CRC32 verified, the text preview, Compressed 212 bytes, Dictionary 1 MiB and Solid Yes. The status bar reads 1 pending rename or move, 1 pending deletion, 1 selected and Previewed 368 bytes · CRC32 verified. Save is enabled. |
| [07 Save review](aarch64-apple-darwin/07-save-review.png) | Recaptured for PR #488. The 260 × 256 sheet asks Replace this file?. Under Destination the runner path to Field Notes copy.rar wraps over five lines, followed by This save replaces the existing file at this location. Cancel is on the left with the accent fill, as the default button, and Replace File is on the right without it; AppKit lays out a two-button sheet this way, and ArcForge keeps it. The readiness record names Cancel as the AppKit sheet's default button. The sheet does not name RAR; the status line behind it reads Review the RAR metadata before saving. The capture presses Escape, which chose Cancel. |
| [08 Canceled](aarch64-apple-darwin/08-save-canceled.png) | The sheet is gone and the status bar reads Save cancelled. Your changes are still staged. after the two pending-change counts. The title still shows Edited, and the outline, badge and inspector match scene 06. |
| [09 Saved copy](aarch64-apple-darwin/09-saved-copy.png) | The title and path bar read Field Notes edited.rar, without Edited or the unsaved dot. The rows are the same without markers, About.txt is selected and Save is dimmed again. rars packed the retained files again, so the ratios differ from scene 06 (About.txt 64%, readings.csv 30%, Journal 80%) and About.txt shows Compressed 237 bytes and Dictionary 128 KiB; Solid stays Yes. The writer fits the dictionary to the data, as RAR does, and 2.1 KiB needs only RAR 5's smallest. There is no status bar. The status the save reported, Saved Field Notes edited.rar · 1 renamed or moved · 1 removed, is in the readiness record. |

Reproduce in an interactive macOS desktop with `cargo xtask gui-capture --target aarch64-apple-darwin`.

## Windows Server 2025 x64

Build 26100.33828, GitHub image win25-vs2026 20261123.321.1, 96 DPI at 1×
scale, with Mesa 26.3.1 llvmpipe software OpenGL. 01 and 02 are 962 × 672
desktop copies (`CopyFromScreen`) of the foreground ArcForge window,
including the native caption buttons and window border; the observer verified
the integrated caption and its hit codes. The TaskDialogs in 03, 04, 05 and 07
are desktop copies with their native frame; UI Automation read each button's
label and ID. 06, 08 and 09 are the 960 × 671 client area and exclude system
chrome, so the caption buttons are not in them.
[Windows x86-64 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47199277315/artifacts/15772317929)

| Scene | What to verify |
| --- | --- |
| [01 Entry details](x86_64-pc-windows-msvc/01-entry-details.png) | The title band reads Field Notes.rar - ArcForge beside File, Edit, View, Go and Help. The outline and File tab show the same rows and RAR values as on macOS. Add files is dimmed. The preview is about three text lines tall: the header row is cut at the right edge, two data rows follow and only the top half of the third is visible. The Filename and archive metadata disclosure is below the visible inspector. The status bar reads 1 selected and Previewed 1629 bytes · CRC32 verified. |
| [02 Archive info](x86_64-pc-windows-msvc/02-archive-info.png) | The Info tab lists the same archive rows as on macOS. Delete is dimmed. With nothing selected, the status bar still reads Previewed 1629 bytes · CRC32 verified from scene 01. |
| [03 Solid warning](x86_64-pc-windows-msvc/03-new-rar-solid.png) | The 352 × 269 TaskDialog has the caption ArcForge, the warning icon, Solid Compression as the main instruction and the full explanation. Not Solid (default), Solid and Cancel share one row. The observer chooses Solid. |
| [04 Review](x86_64-pc-windows-msvc/04-new-rar-review.png) | Recaptured for PR #488. The 790 × 314 TaskDialog has the warning icon, the summary with No password., the metadata note and libarchive warning, and the three Station Log paths in the text. Choose Destination… (default), Compression Options…, Password…, Volumes…, Add More Inputs… and Cancel fit in one row. The observer presses Cancel (button 2). |
| [05 Password](x86_64-pc-windows-msvc/05-encrypted-open.png) | Recaptured for PR #516. ArcForge's 408 × 256 Win32 dialog (class `#32770`) is captioned ArcForge with a close button. The main instruction Enter the password for “locked.rar”. is in the blue instruction style over the detail, then the Password: label, one secure edit with the caret, the unchecked Remember in Credential Manager, and OK and Cancel at the bottom right. The observer cancels it without typing. |
| [10 Wrong password](x86_64-pc-windows-msvc/10-wrong-password-retry.png) | Recaptured for PR #516. The same dialog, 408 × 241, with the detail The password is not correct. Try again. and an empty edit. Nothing else marks the retry. |
| [06 Staged edit](x86_64-pc-windows-msvc/06-staged-edit.png) | Client area. The title band reads *Field Notes.rar - ArcForge. About.txt has the rename badge and the selection, 2026-11-28.txt is gone, and the status bar lists the pending rename and deletion. The Name column cuts 2026-11-29.txt to 2026-11-29.t with no ellipsis. The preview shows Field Notes, its underline and the top pixels of a later line. |
| [07 Save review](x86_64-pc-windows-msvc/07-save-review.png) | The 360 × 254 TaskDialog has the warning icon and asks Replace this file?. The destination wraps at its separators and a hyphen over four lines; its mixed `\` and `/` come from the CI output directory. This save replaces the existing file at this location. and Archive file attributes could not be fully inventoried. follow; the second line appears only on Windows, as in the ZIP Save review. Replace File and Cancel follow, with Cancel as the default. The observer presses Cancel. |
| [08 Canceled](x86_64-pc-windows-msvc/08-save-canceled.png) | Client area. The status bar reads Save cancelled. Your changes are still staged. The title keeps its asterisk and the rows match scene 06. |
| [09 Saved copy](x86_64-pc-windows-msvc/09-saved-copy.png) | Client area. The title band reads Field Notes edited.rar - ArcForge without the asterisk. The rows have no markers, and About.txt shows Compressed 237 bytes, Ratio 64% and Dictionary 128 KiB. The status bar reads 1 selected and Previewed 368 bytes · CRC32 verified. |

Reproduce in an interactive Windows CI desktop with `cargo xtask gui-capture --target x86_64-pc-windows-msvc`.

## Linux x64

Ubuntu 24.04 x86-64, GitHub image ubuntu24 20261129.29.1, with Xvfb, Openbox,
an isolated D-Bus, Mesa software OpenGL and the libadwaita dialogs of
`arcforge-alert-gtk`. 01, 02, 06, 08 and 09 are the 1280 × 800 client area and
exclude the Openbox frame and title. 03, 04, 05 and 07 are X11 captures of the
dialog windows. libadwaita draws its own decorations, so these have no Openbox
frame. The observer checked that each dialog was transient for the ArcForge
window.
[Linux x86-64 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47199277315/artifacts/15772536887)

| Scene | What to verify |
| --- | --- |
| [01 Entry details](x86_64-unknown-linux-gnu/01-entry-details.png) | Client area. Files shows Home with actions-runner and work. The outline and File tab show the same rows and RAR values as on macOS; the preview shows the header and six data rows, and the Filename and archive metadata disclosure is visible. Add files is dimmed. The status bar reads 1 selected and Previewed 1629 bytes · CRC32 verified. |
| [02 Archive info](x86_64-unknown-linux-gnu/02-archive-info.png) | Client area. The Info tab lists the same archive rows as on macOS. Delete is dimmed. As on Windows, the status bar still reads Previewed 1629 bytes · CRC32 verified with nothing selected. |
| [03 Solid warning](x86_64-unknown-linux-gnu/03-new-rar-solid.png) | The 387 × 306 dialog has the heading Solid Compression and the centered explanation. Cancel, Solid and Not Solid read from left to right, with Not Solid in the suggested style at the trailing edge. The observer chooses Solid. |
| [04 Review](x86_64-unknown-linux-gnu/04-new-rar-review.png) | Recaptured for PR #488. The 310 × 749 dialog wraps the heading over two lines and sets the summary with No password., the metadata note, libarchive warning and the three Station Log paths in a narrow centered column. The six actions are stacked, Choose Destination… suggested first, then Compression Options…, Password…, Volumes…, Add More Inputs… and Cancel last. The harness closes it with `WM_DELETE_WINDOW`, which ArcForge reads as Cancel. |
| [05 Password](x86_64-unknown-linux-gnu/05-encrypted-open.png) | Recaptured for PR #516. The 374 × 301 libadwaita dialog has the heading Enter the password for “locked.rar”. over the centered detail, the Password label, a password entry with the show-text icon, the unchecked Remember password in the keyring, and Cancel and OK, OK dimmed while the entry is empty. The observer cancels it without typing. |
| [10 Wrong password](x86_64-unknown-linux-gnu/10-wrong-password-retry.png) | Recaptured for PR #516. The same dialog, 333 × 284, with the detail The password is not correct. Try again.; the entry has the red error style. |
| [06 Staged edit](x86_64-unknown-linux-gnu/06-staged-edit.png) | Client area. About.txt has the rename badge and the selection, and 2026-11-28.txt is gone. The window title, recorded as *Field Notes.rar — ArcForge, is in the Openbox frame outside the image. The preview shows the heading and four lines of text, three of them cut at the pane edge. The status bar lists the pending rename and deletion. |
| [07 Save review](x86_64-unknown-linux-gnu/07-save-review.png) | The 381 × 255 dialog asks Replace this file?, wraps the destination over three lines and states that the save replaces the existing file. Cancel is on the left and Replace File on the right in the destructive red style; no action is suggested. The harness closes it as Cancel. |
| [08 Canceled](x86_64-unknown-linux-gnu/08-save-canceled.png) | Client area. The status bar reads Save cancelled. Your changes are still staged.; the rows and inspector match scene 06. |
| [09 Saved copy](x86_64-unknown-linux-gnu/09-saved-copy.png) | Client area. The path bar reads Field Notes edited.rar, the rows have no markers, and About.txt shows Compressed 237 bytes, Ratio 64% and Dictionary 128 KiB. The status bar reads 1 selected and Previewed 368 bytes · CRC32 verified. |

The owned X11 session launcher runs the full sequence, including scenes 70–78.

```sh
scripts/run_linux_gui_capture.sh --gui-capture \
  --target x86_64-unknown-linux-gnu --directory /tmp/arcforge-rar-support
```

Use a new output directory.

## Review against the design quality bar

Toolbar and title: Add is dimmed on every platform, and New Folder on macOS,
because rars does not add files or folders; Delete is dimmed without a
selection. The
edited state uses the macOS Edited subtitle and close-button dot, and the
Windows title asterisk. On macOS Save is dimmed until there are changes; on
Windows and Linux the Save button stays enabled on the clean document because
Save As is available.

Typography: macOS draws the System Font at 13 pt with an 11 pt detail line and
SF Mono at 12 pt in the preview, Windows uses Segoe UI 12 px and Consolas
13 px, and Linux uses ArcForge's bundled Open Sans at 14.67 px with Noto Sans
Mono, because the runner has no complete Noto Sans or Cantarell pair. Text is
crisp at 1× in every image.

Proportions: the panes are 230, 627 and 422 points wide on macOS and Linux
(18%, 49% and 33%) and 173, 470 and 317 pixels on the 960-pixel Windows
window.

Rows: list rows are 20 pt on macOS, 24 px on Windows and 28 px on Linux, with
16 px icons at 1×, continuing stripes and full-row selection. The rename badge
on About.txt is small at 1×, but the status bar states both pending changes in
words.

Inspector: the selected basename is centered, quiet labels align against
right-aligned values, and the RAR rows follow the common ones.

Dialogs: each platform uses its own controls and button order. Not Solid is
the default or suggested action everywhere. For Replace, Cancel is the Windows
default, Linux gives Replace File the destructive style and suggests nothing,
and since PR #488 the macOS sheet makes Cancel the default with the accent
fill. AppKit puts that Cancel at the leading edge of the two-button sheet, and
ArcForge keeps the system's layout, as the
[design reference](../../docs/reference/betterzip-6.md#native-alert-layout-per-platform--2026-11-29)
records.

Changed state: the staged deletion removes the row, the rename keeps its
badge until the save, and cancellation keeps both edits with an explicit status.
The saved copy opens clean.

## Known gaps and defects

- At the 960 × 671 Windows window, the File tab leaves the preview about
  three text lines: two lines of readings.csv and a clipped third, or only the title
  and underline of About.txt. The Filename and archive metadata disclosure is
  out of view.
- The Windows Name column cuts 2026-11-29.txt to 2026-11-29.t without an
  ellipsis.
- The text preview does not wrap. On every platform the long lines of
  About.txt and the readings.csv header end at the pane edge and need the
  horizontal scrollbar.
- On Windows and Linux, the status bar keeps Previewed 1629 bytes · CRC32
  verified after the selection is cleared in scene 71.
- The AppKit sheets show no icon, so the warning kind of 03, 04 and 07 is not
  visible on macOS.
- The Linux New RAR review is 749 pixels tall at 310 pixels wide since
  Password… and Volumes… were added (663 before); the centered paragraphs and
  path list are harder to scan than a left-aligned list.
- The File tab reports readings.csv as Solid No while Info reports the archive
  as Solid Yes. readings.csv is the first file, so it starts the solid stream
  and its own flag is clear; the screen does not explain that.
- The encrypted-archive text cites issue #49 to the user, and the Windows save
  review adds Archive file attributes could not be fully inventoried. without
  saying what it affects.
- The archive comment is checked in the readiness records of scenes 75–78 but
  is not visible: the File tab draws it only with no selection.
- In this run the Files sidebar listed only `.zip` files, so a favorite
  folder did not list its RAR archives; they opened through File > Open. The
  captures show the No ZIP archives notice under Downloads but no folder that
  holds a RAR. #433 lists RAR and the compressed streams after this run.
- Windows covers Windows Server 2025 at 96 DPI only, and Linux covers Openbox
  on X11 only.

## Recapture for PR #488

PR #488 adds Password… and Volumes… to the New RAR review (#84) and makes
Cancel the default button in macOS alerts whose action loses data, such as
Replace File. The four images above marked as recaptured come from CI run
47432192990 on PR merge snapshot `88a279419088650331df1a1ff7c5f8e48a6a61bc` at
head `85169a5`, with no local changes and the same toolchain and build. That
head differs from the PR #488 head `32a3831` only in a Windows CI script and
in the text of the alert for private folders that a crashed session left,
which no scene here shows. They used macOS 26.7.2 (25G332) on GitHub image
macos-26-arm64 20261130.0538.1, Windows Server 2025 build 26100.33828 on
win25-vs2026 20261129.326.1, and Ubuntu 24.04 on ubuntu24 20261129.29.1 with
libadwaita 1.5. The capture methods are those described above. The PNGs are
the unaltered artifact files; their SHA-256 values match the run's
`capture-run.json`. The earlier macOS 07 capture, from run 47199277315, showed
the same sheet with no default button. The Windows and Linux Replace reviews
(07) in that run look as in the earlier run and were not replaced. The other
scenes keep their original snapshot.
[macOS 26](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15894986203) ·
[Windows x86-64](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15895578754) ·
[Linux x86-64](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15895190646)

The same run's scene 50, the ZIP Replace review, shows Cancel as the default
in the macOS sheet in the same way. The earlier
[ZIP Save review capture](../zip-save-review/README.md#macos-26) still shows
that sheet without a default button and has not been replaced.

## Recapture for PR #516

The stack before PR #516 replaced the encrypted archive alert of scene 74
with a password prompt (#49) and added scene 81, the prompt after a wrong
password, with the choice to remember the password in the system's store.
05 and 10 on every platform come from CI run
[47506754874](https://github.com/stokaro/arcforge/actions/runs/47506754874) on
PR #516's merge snapshot `0b8fb98f1b998025e7c933385a3711543155c560` at head
`585eb860`, with no local changes and the same toolchain and build. They used
macOS 26.7.2 (25G332) on GitHub image macos-26-arm64 20261130.0538.1, Windows
Server 2025 build 26100.33828 on win25-vs2026 20261129.326.1, and Ubuntu 24.04
on ubuntu24 20261129.29.1. On macOS the PNG is the whole window with its
sheet. On Windows the prompt is ArcForge's own Win32 dialog, not a
TaskDialog, since a TaskDialog has no text field; it is a desktop copy with
its native frame. On Linux it is the `arcforge-alert-gtk` dialog captured
from X11. The PNGs are the unaltered artifact files; their SHA-256 values
match the run's `capture-run.json`.
[macOS 26](https://github.com/stokaro/arcforge/actions/runs/47506754874/artifacts/15927596655) ·
[Windows x86-64](https://github.com/stokaro/arcforge/actions/runs/47506754874/artifacts/15927244241) ·
[Linux x86-64](https://github.com/stokaro/arcforge/actions/runs/47506754874/artifacts/15927328661)

The prompt asks for one password, without a confirmation field, and says the
password is kept only while the archive is open; remembering it is opt-in on
every platform. OK is the default on macOS and Windows; GTK keeps it dimmed
until the entry has text. On a retry the GTK entry turns red, while the macOS
and Windows prompts change only the detail.

## Pending recapture for #502

The New RAR review now has three buttons besides Cancel: Choose Destination…
(the default), Add More Inputs… and Options…. Options… opens RAR Options, a
new scene 93 (`93-new-rar-options`) captured between scenes 72 and 73: it
states the settings and offers Compression…, Password… and More Options…,
which leads to Volumes… and Recovery…; the observer cancels it, which returns
to the review. The 04 Review images above still show the six stacked buttons,
and no image of scene 93 is committed, until the next CI capture replaces and
adds them; no image here comes from a local run.
