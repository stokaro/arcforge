# Update Folder and Freshen Folder

The folder commands keep the chosen disk folder's name inside the selected archive scope. The replay selects `Scope` in the synthetic `Folder updates.zip` and chooses the disk directory `DiskSource`. The two commands compare entries under `Scope/DiskSource`. Synchronize instead compares the chosen folder's contents directly with the selected archive scope.

- **Update Folder** adds `New.txt` and replaces `Match.txt` with the newer disk copy.
- **Freshen Folder** replaces `Match.txt` and reports why it skipped `New.txt`.
- Both retain the newer archive copy of `Keep-newer.txt`, the archive-only `Archive-only.txt`, and the root-level `Keep.txt` outside the selected scope.

Each replay opens the directory chooser and the native review through **File → Update from Disk**, then cancels and verifies focus in the same archive with no staged change. It repeats the same operation through the **Update from Disk** submenu opened by right-clicking `Scope`. It stages the review, checks Undo and Redo, and opens a Save As copy. An independent ZIP reader checks the CRCs and every saved file's bytes. The original ZIP remains byte-identical.

The [verification record](replay.json) includes the observed review paths, counts, and checked saved entries for each desktop and mode.

The packaged ArcForge source is clean main `97d99b0b151c46abb32781ee804873717e344b9c`. Captures use light appearance and normal app zoom. [Package build](https://github.com/stokaro/arcforge/actions/runs/47497824456)

| Desktop | Original frames and results |
| --- | --- |
| Windows 11 build 26200 ARM64 | Composed 982 × 611 DWM workspace with native caption, 980 × 610 client pixels at 96 DPI. The popup capture follows the native fade. The reviews use foreground Win32 Task Dialogs. A real right-click opens the menu, and native menu bounds guide the pointer to the command. [Row submenu](windows-11-arm64/01-row-submenu.png) · [Update review](windows-11-arm64/02-update-folder-review.png) · [Freshen review](windows-11-arm64/03-freshen-folder-review.png) · [Hosted replay](https://github.com/stokaro/arcforge/actions/runs/47500610858) |
| GNOME Shell 46 and Mutter 46.2 on Ubuntu 24.04.5 ARM64 | Composed 1600 × 1000 captures of the nested Wayland desktop at 1×. The 1060 × 720 client stays visible behind the libadwaita review. [Row submenu](gnome-wayland/01-row-submenu.png) · [Update review](gnome-wayland/02-update-folder-review.png) · [Freshen review](gnome-wayland/03-freshen-folder-review.png) · [Hosted replay](https://github.com/stokaro/arcforge/actions/runs/47499241600) |
| Plasma and KWin 6.3.6 on Debian 13.8 ARM64 | Composed 1600 × 1000 desktop frames with the 1060 × 720 client at 1×. The KDE portal opens the Breeze directory chooser, and the installed Breeze companion owns the reviews. Its source is identical at the product and companion build revisions. [Row submenu](plasma-wayland/01-row-submenu.png) · [Update review](plasma-wayland/02-update-folder-review.png) · [Freshen review](plasma-wayland/03-freshen-folder-review.png) · [Plasma launcher and replay](https://github.com/stokaro/arcforge/blob/dbe37606be6233b2702e32e85742639c797fd1b5/scripts/probe_plasma_folder_variants.sh) |

These are normal-width scenes on the listed desktops. The context submenu on Linux is ArcForge's shared popover for the egui archive table. The directory chooser and review use the active desktop's helpers. The [file and Synchronize modes](../README.md) have separate evidence.

## Pending recapture for #502 menus

On Windows the row menu's submenu is now in sentence case: Update from
disk, Add files…, Update folder… and Freshen folder…. The Windows row submenu
image above still shows the title case, until the next Windows capture
replaces it. GNOME and Plasma are unchanged.
