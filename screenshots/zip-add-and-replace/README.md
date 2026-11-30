# Add and Replace review

The running application uses source commit `f3f3d76842e54a3644e8b218a138b8d62bbf4b38`.
Linux x86-64 ran Debian 12 with Openbox 3.6.1, Thunar 4.18.4, GTK 4.8.3,
libadwaita 1.2.2 and software OpenGL. The 1280 × 850 unaltered X11 display
captures include the window frame. The ArcForge client area is 1280 × 800
at 1× in the light appearance.

| Scene | What to verify |
| --- | --- |
| [01 Add review](x86_64-unknown-linux-gnu/01-add-review.png) | The 382 × 262 libadwaita dialog lists the archive folder, the addition and its UTC modification time. The original three rows, toolbar and inspector remain visible behind it. The dialog text and both actions fit in the captured layout. |
| [02 After Cancel](x86_64-unknown-linux-gnu/02-after-cancel.png) | The same three rows and the unchanged title are visible. The status bar says the staged changes are unchanged. A checksum comparison confirms the ZIP still has its original bytes. |

## Reproduce

Build with `cargo build --locked -p arcforge -p arcforge-alert-gtk` and
place the helper beside `arcforge`. Create a synthetic ZIP and disk input.

```python
import os
import pathlib
import zipfile

root = pathlib.Path("add-review")
inputs = root / "input"
inputs.mkdir(parents=True, exist_ok=True)
with zipfile.ZipFile(root / "Meeting Pack.zip", "w") as archive:
    for name in ("Guide.txt", "Notes.txt", "Readme.txt"):
        entry = zipfile.ZipInfo(name, (2020, 9, 13, 12, 26, 40))
        archive.writestr(entry, name + "\n")
agenda = inputs / "Agenda.txt"
agenda.write_text("Synthetic agenda\n", encoding="utf-8")
os.chmod(agenda, 0o644)
os.utime(agenda, (1000, 1000))
```

1. Open `Meeting Pack.zip` and wait for the three files to appear.
2. Drag `Agenda.txt` from the file manager into the archive outline. Wait for
   **Add and Replace**, the Agenda row and both buttons before capturing.
3. Click **Cancel**. Wait for the archive to regain focus and compare its bytes
   with the original fixture.

Controller tests cover the ordinary archive background in light and dark
appearances, staging, and Undo. The container's GTK picker was
unavailable because the portal could not open the requesting process's
`/proc/<pid>/root`. These frames use the native file drop path. A fresh
stage capture attempt timed out before the dialog appeared. A prior macOS
walkthrough exercised the system picker, AppKit sheet and staging. Its sheet
capture did not retain usable pixels. Current macOS and Windows captures
remain pending. [#230](https://github.com/stokaro/arcforge/issues/230)
