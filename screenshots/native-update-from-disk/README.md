# Update from Disk on the native desktop

Open the synthetic `Disk update.zip` in Outline and select `Scope`. In the File
menu, open **Update from disk**. **Update files** proposes adding `New.txt` and
**Freshen files** proposes replacing `Match.txt` with the later disk copy.
Dismiss each review with Escape and check that focus returns to the same
archive with its original rows intact.

**Synchronize folder** compares `DiskSource` with the selected archive folder.
Its review lists the addition, replacement, and removal. Cancel once, then
repeat and choose **Stage Changes**. One Undo restores the original folder.
One Redo restores the entire proposed change. Save As preserves the original
ZIP. An independent ZIP reader checks the saved CRCs and the full bytes of
`Keep.txt`, `Scope/Match.txt`, and `Scope/New.txt`. `Scope/Stale.txt` has been
removed and the root-level `Keep.txt` remains outside the sync scope.

The fixture, fixed input times and independent ZIP assertions are in the
pinned replay. This section covers the three choices above. The
[folder-mode replay](folder-modes/README.md) covers **Update Folder** and
**Freshen Folder** from the File menu and the archive row menu.
[Wayland replay source](https://github.com/stokaro/arcforge/blob/811aaebd3722b8b12af38b5143dd94edeca3cf5d/scripts/check_wayland_update_from_disk.py)

## GNOME Shell Wayland

Ubuntu 24.04.5 ARM64, GNOME Shell 46.0 and Mutter 46.2, light appearance at 1×.
The original 1600 × 1000 desktop frames show the 1060 × 720 client inside the
nested compositor, with GNOME decorations and the libadwaita reviews. XTEST
sent keyboard and pointer input through the compositor. The replay matched the
review text to the installed `arcforge-alert-gtk` process through AT-SPI.
The product was built from clean main `b656e24629f853205332f1048d9534da6a19b67d`.
[Build and replay](https://github.com/stokaro/arcforge/actions/runs/47494641657) · [Results](gnome-wayland/replay.json)

| State | Original frame |
| --- | --- |
| File menu with all five update choices | [Update from disk](gnome-wayland/01-update-menu.png) |
| Update adds the new file | [Update review](gnome-wayland/02-update-review.png) |
| Freshen replaces the existing file | [Freshen review](gnome-wayland/03-freshen-review.png) |
| Synchronize previews the scoped removal | [Synchronize review](gnome-wayland/04-synchronize-review.png) |
| Stage Changes, source ZIP intact | [Staged folder](gnome-wayland/05-staged-sync.png) |
| The new ZIP is open and the status reports the result | [Saved copy](gnome-wayland/06-saved-copy.png) |

The menu leaves the selected scope visible, and the modal review keeps the
archive workspace behind it. The staged rows have change markers and withhold
their compression ratios until saved. In this baseline, the staged folder
displays `0%` and `0 bytes` compressed before the new payloads are packed.
The [pending compression fix](https://github.com/stokaro/arcforge/pull/519)
landed separately with its own desktop replay.

## Windows 11

Windows 11 ARM64 build 26200, light appearance at 96 DPI, with a 920 × 610
client. The 922 × 611 workspace captures include DWM window chrome. Each review
capture shows the foreground Win32 Task Dialog, including its title and buttons.
Alt+F, U, the arrow keys, and Enter opened the file and folder pickers. The
picker paths came from synthesized keyboard input on an isolated Win32 desktop.
The Synchronize dialog uses a warning icon for its proposed removal.
[Windows replay source](https://github.com/stokaro/arcforge/blob/91df25530661e848cbf10442fc51039ec859774e/scripts/check_windows_update_from_disk.ps1) · [Windows run](https://github.com/stokaro/arcforge/actions/runs/47495235940) · [Results and frame sizes](windows-11-arm64/replay.json)

| State | Original frame |
| --- | --- |
| File menu with the update submenu | [Update from disk](windows-11-arm64/01-update-menu.png) |
| Update adds the new file | [Update review](windows-11-arm64/02-update-review.png) |
| Freshen replaces the existing file | [Freshen review](windows-11-arm64/03-freshen-review.png) |
| Synchronize previews the scoped removal | [Synchronize review](windows-11-arm64/04-synchronize-review.png) |
| Stage Changes, source ZIP intact | [Staged folder](windows-11-arm64/05-staged-sync.png) |
| The new ZIP is open and the status reports the result | [Saved copy](windows-11-arm64/06-saved-copy.png) |

The keyboard menu visibly highlights the active update choice. The three
modal titles and each proposed path stay legible in the system layout. The
workspace shows the same pending-folder `0%` and `0 bytes` display as GNOME.

## KDE Plasma Wayland

Debian 13 ARM64, Plasma and KWin 6.3.6, Breeze, and Weston 14.0.2 with Pixman.
The 1060 × 720 client ran in a nested 1440 × 900 Wayland output at 1× in light
appearance. The original 1600 × 1000 frames include the composed desktop and
KWin decorations. The native KDE portal handled the file and folder pickers
and the installed `arcforge-alert-kde` process presented the reviews. Selecting
the directory used the editable location field in the folder chooser. The
separate file chooser uses Alt+N.

The release package matches clean main `b656e24629f853205332f1048d9534da6a19b67d`.
The Debian companion package was verified against the same helper source and
workspace version. The Freshen screenshot comes from the preceding attempt on
the same package, where the dialog painted before capture. The successful
replay independently verified the Freshen dialog's AT-SPI text before Cancel.
[Plasma session launcher](https://github.com/stokaro/arcforge/blob/5e2dc69e6fa3090c5751de5340b86ef583a5ae2a/scripts/probe_plasma_update_from_disk.sh) · [Results](plasma-wayland/replay.json)

| State | Original frame |
| --- | --- |
| File menu with the update submenu | [Update from disk](plasma-wayland/01-update-menu.png) |
| Update adds the new file | [Update review](plasma-wayland/02-update-review.png) |
| Freshen replaces the existing file | [Freshen review](plasma-wayland/03-freshen-review.png) |
| Synchronize previews the scoped removal | [Synchronize review](plasma-wayland/04-synchronize-review.png) |
| Stage Changes, source ZIP intact | [Staged folder](plasma-wayland/05-staged-sync.png) |
| The new ZIP is open and the status reports the result | [Saved copy](plasma-wayland/06-saved-copy.png) |

Breeze shows the archive scope, numbers and warning icon for the removal,
with legible path lines and both actions in view. The window remains visible
with an inactive selection during review. The pending-folder compression
values reproduce the same display gap as on Windows and GNOME.
