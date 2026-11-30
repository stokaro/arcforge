# Reviewed ZIP input permissions

Both scenes use source commit `7ee5d06236a0f5ae76d9f244440cc7dec3b31a0a`,
Rust 1.100.1 and the locked dependencies. Linux x86-64 ran Debian 12 with
Openbox 3.6.1, Thunar 4.18.4, GTK 4.8.3, libadwaita 1.2.2 and software
OpenGL. These are unaltered 1280 × 850 X11 display captures with the Openbox
frame. The ArcForge client area is 1280 × 800 at 1× in the light appearance.

| Scene | What to verify |
| --- | --- |
| [01 Preview](x86_64-unknown-linux-gnu/01-reviewed-mode.png) | The native Add and Replace review shows **Disk mode 4755** and **ZIP mode 0755** for Agenda. Text and both actions fit. The ordinary archive table, toolbar and inspector remain behind the 382 × 277 dialog. |
| [02 Save stopped](x86_64-unknown-linux-gnu/02-permissions-changed.png) | The title and Agenda row still show the staged edit. The error tells the user to review the input again. The original archive remains byte-identical. |

## Reproduce

Build with `cargo build --locked -p arcforge -p arcforge-alert-gtk -p arcforge-cli`
and keep the GTK helper beside the desktop executable. Create an isolated
fixture on a Linux filesystem that exposes the selected POSIX mode.

```python
import os
from pathlib import Path
from zipfile import ZipFile, ZipInfo

root = Path("zip-input-permissions")
inputs = root / "input"
inputs.mkdir(parents=True)
with ZipFile(root / "Meeting Pack.zip", "w") as archive:
    for name in ("Guide.txt", "Notes.txt", "Readme.txt"):
        archive.writestr(ZipInfo(name, (2020, 9, 13, 12, 26, 40)), name + "\n")
agenda = inputs / "Agenda.txt"
agenda.write_text("Synthetic archive review text\n", encoding="utf-8")
os.utime(agenda, (1000, 1000))
os.chmod(agenda, 0o4755)
assert agenda.stat().st_mode & 0o7777 == 0o4755
```

1. Open Meeting Pack and wait for all three files. Drop Agenda from Thunar
   into the outline and wait for the native review with both mode labels.
2. Choose **Stage Changes** and wait for the edited title. Set Agenda's mode
   to 0444 while keeping the same file, contents and modification time.
3. Press Ctrl+S. Wait for the permission error and the status that says the
   changes are still staged. Compare the source ZIP to the original.

With the original 4755 mode, the CLI Create dry run records the observed
`metadata.permissions` and the projected `metadata.disk_mode`. A real CLI
Create on Linux produced mode 0755. Python's `zipfile` verified the mode and
payload. The two permission-change tests first failed on macOS when Create
and Save published the original reviewed mode. After the fix, both passed
with files and folders, and creation inside a selected folder still worked.

The full macOS ARM64 `cargo xtask check` passed 898 tests. The Linux x86-64
provider test suite passed 259 tests. Stable Windows object identity during
review and publication is tracked separately.
[#246](https://github.com/stokaro/arcforge/issues/246) · [#247](https://github.com/stokaro/arcforge/issues/247) · [#248](https://github.com/stokaro/arcforge/issues/248)

## Native input reviews on three desktops

These unaltered light-mode frames came from source
`571dc117e32b845f91ba3896469e0770661c2b3d` in the
[native capture run](https://github.com/stokaro/arcforge/actions/runs/46510762521).
Reproduce on the native desktop with `cargo xtask gui-capture --directory target/permission-review`.
The harness builds with locked dependencies. It generates `workspace-demo.zip`
and a plain-text `Agenda.txt` set to Unix second 1000. The mode is `1644`
on POSIX, or the read-only attribute is set on Windows. The driver waits for
the real native review after passing the input to the drop or creation handler.

| Desktop at 1× | Add and Replace | New Archive | Visible input and ZIP evidence |
| --- | --- | --- | --- |
| macOS 26.7.2 ARM64 | [1280 × 884 AppKit window](aarch64-apple-darwin/03-add-source-and-zip-mode.png) | [492 × 424 AppKit sheet](aarch64-apple-darwin/04-create-source-and-zip-mode.png) | Disk mode 1644 and ZIP mode 0644 |
| Windows 10.0.26100.33828 x86-64 | [385 × 284 TaskDialog](x86_64-pc-windows-msvc/03-add-source-and-zip-mode.png) | [754 × 239 TaskDialog](x86_64-pc-windows-msvc/04-create-source-and-zip-mode.png) | Disk read-only flag is set and ZIP mode 0444 |
| Ubuntu 24.04 x86-64, Openbox/X11 | [382 × 357 libadwaita dialog](x86_64-unknown-linux-gnu/03-add-source-and-zip-mode.png) | [310 × 570 libadwaita dialog](x86_64-unknown-linux-gnu/04-create-source-and-zip-mode.png) | Disk mode 1644 and ZIP mode 0644 |

The macOS Add frame includes the real title bar, outline and inspector behind
the sheet. The other frames focus on the owned native dialogs. All six show
both permissions and the UTC time in the entry row. Linux wraps the row and
stacks New Archive actions vertically. Windows keeps all actions visible in
one row. This Windows run captured both controls successfully, then failed the
independent ZIP reader because Create declared a DOS creator for its Unix mode.
That serialization defect is tracked separately. [#280](https://github.com/stokaro/arcforge/issues/280)
