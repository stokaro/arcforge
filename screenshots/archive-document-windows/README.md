# Independent archive windows

| State | Ubuntu X11 capture |
| --- | --- |
| Same-named archives with independent staged changes and search | [Two windows](linux-x11-x64/01-independent-documents.png) |
| The desktop launcher reopens a hard link and raises the existing archive | [Existing window in front](linux-x11-x64/01b-reopened-from-desktop.png) |
| Closing the first archive with a staged rename | [Owned GTK question](linux-x11-x64/02-dirty-window-close-question.png) |
| The second archive retains its search after the first closes | [Remaining window](linux-x11-x64/03-second-document-after-closing-first.png) |

The original 1920 × 1080 frames show the actual Openbox decorations and GTK
question on Ubuntu 24.04.5 x64, at 96 DPI and in light appearance. The replay
used the ArcForge executable built from `5368bd4e530979d5cff0523e9c92bf6923a9eda6`
and the matching GTK helper from the earlier Linux package. The helper's
source was unchanged between those builds. The earlier Linux package started
a second process for the second request and that process exited with
`GLXBadWindow`. On the updated build the sender returned successfully and the
first process opened both windows. [Earlier Linux package](https://github.com/stokaro/arcforge/actions/runs/49231543887/artifacts/16726933904) · [Replay result](linux-x11-x64/replay.json).

The driver creates two ZIPs named `Collection.zip` in different directories
and two hard links to the first. It starts ArcForge with the first ZIP, then
starts another command with two relative paths, including a hard link whose
name starts with a hyphen and contains a byte outside UTF-8. It checks that
the first process owns both windows. It stages a rename in one window and
filters the other. `gio launch` uses the shipped `.desktop` entry to open the
second hard link. The existing window takes focus and keeps the staged rename.
Escape dismisses the owned GTK close question. Undo clears the staged rename,
and closing the first window preserves the other's search. The observer
clears the query, closes the remaining window, and verifies that ArcForge
exited cleanly and the archives retained their exact bytes.

Run the [X11 driver](../../scripts/check_x11_document_windows.py) with the
development executable and GTK helper on a disposable Linux desktop.

```bash
ARCFORGE_REPLAY_SCREEN=1920x1080 bash scripts/run_linux_desktop_replay.sh \
  x11 /path/to/arcforge /path/to/new-output "$(git rev-parse HEAD)" \
  check_x11_document_windows.py
```

The [GNOME Wayland capture](linux-gnome-wayland-x64/document-activation.png)
shows the original `Northern.zip` window in front after the GTK launcher
opened its hard link. The probe checks the compositor's keyboard focus and
the identity of the existing surface, and confirms that both ZIP files are
byte-for-byte unchanged. It ran on Ubuntu 24.04.5 x64 with GNOME Shell 46,
in light appearance. The nested 1440 × 900 desktop is shown in its original
1600 × 1000 capture including the window decorations. The same build also
completed the X11 startup notification on the existing archive window and
passed the independent window replay. [Native run](https://github.com/stokaro/arcforge/actions/runs/49267494182) · [Wayland result](linux-gnome-wayland-x64/replay.json).

Run the [Wayland driver](../../scripts/check_wayland_document_activation.py)
in a disposable GNOME desktop with the shipped desktop entry and GTK 4.

```bash
bash scripts/run_linux_desktop_replay.sh \
  gnome /path/to/arcforge /path/to/new-output "$(git rev-parse HEAD)" \
  check_wayland_document_activation.py
```

The [Windows driver](../../scripts/check_windows_document_windows.ps1) is
registered for both Windows architectures. It checks a second launch with
relative paths, reopening the dirty archive through a hard link, and retained
search after closing the first window. The [MSI check](../../scripts/check_windows_msi.ps1)
sends two separate requests through the installed ZIP handler and requires
both windows in the same process. Windows captures from these changes are
pending.
