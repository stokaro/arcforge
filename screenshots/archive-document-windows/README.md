# Independent archive windows

| State | Ubuntu X11 capture |
| --- | --- |
| Same-named archives with independent staged changes and search | [Two windows](linux-x11-x64/01-independent-documents.png) |
| Closing the first archive with a staged rename | [Owned GTK question](linux-x11-x64/02-dirty-window-close-question.png) |
| The second archive retains its search after the first closes | [Remaining window](linux-x11-x64/03-second-document-after-closing-first.png) |

The original 1920 × 1080 frames show the actual Openbox decorations and GTK
question on Ubuntu 24.04.5 x64, at 96 DPI and in light appearance. The replay
used the ArcForge executable built from `219566ee123a5c527d42299b528badf2c4190135`
and the matching GTK helper from the earlier Linux package. The helper's
source was unchanged between those builds. The earlier product build exited
with `GLXBadWindow` while opening the second window. The replay on the updated
build passed each step. [Replay result](linux-x11-x64/replay.json).

The driver creates two ZIPs named `Collection.zip` in different directories
and a hard link to the first. It sends all three paths to a single ArcForge
process. It checks that two windows open, stages a rename in one, and filters
the other. Escape dismisses the owned GTK close question. Undo clears the
staged rename, and closing the first window preserves the other's search.
The observer clears the query, closes the remaining window, and checks
that ArcForge exited cleanly and both ZIPs retained their exact bytes.

Run the [X11 driver](../../scripts/check_x11_document_windows.py) with the
development executable and GTK helper on a disposable Linux desktop.

```bash
ARCFORGE_REPLAY_SCREEN=1920x1080 bash scripts/run_linux_desktop_replay.sh \
  x11 /path/to/arcforge /path/to/new-output "$(git rev-parse HEAD)" \
  check_x11_document_windows.py
```

The [Windows driver](../../scripts/check_windows_document_windows.ps1) is
registered for both Windows architectures. Hosted Windows results and a
macOS replay of this snapshot are pending. Delivery of Open requests to an
already running Windows or Linux process is outside this replay.
