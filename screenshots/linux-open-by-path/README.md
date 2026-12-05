# Open by Path on Linux

## X11 on Openbox

The original 1280 × 800 X11 screenshots include the ArcForge and Openbox window decorations at 96 DPI, with light appearance and Mesa software OpenGL.

| Scene | Environment |
| --- | --- |
| [GTK prompt](x86_64-unknown-linux-gnu/01-gtk-path-prompt.png) | Debian 12 x64, Openbox 3.6.1, GTK 4.8.3, libadwaita 1.2.2, GNOME selected as the desktop |
| [Qt/Breeze prompt](x86_64-unknown-linux-gnu/02-kde-path-prompt.png) | Debian 13 x64, Openbox 3.6.1, Qt 6.8.2, KDE Frameworks 6.13, Breeze 6.3.5, KDE selected as the desktop |

Both builds use source commit `ebbd0384e265a284d1eb82a26b5624e3c7798b6f` and the pinned Rust toolchain. Build ArcForge and the GTK helper with `cargo build --locked -p arcforge -p arcforge-alert-gtk`. For the Qt run, build `crates/platform-linux/kde-alert` with CMake and place `arcforge-alert-kde` next to the executable.

Create two ZIP files with Python's `zipfile`. Give `Původní archiv.zip` one member named `originalmarker.txt` and `replacement archive.zip` one member named `replacementmarker.txt`. Give both members the text `Archive used by the Open by Path replay.` followed by a line feed. Open the first ZIP in ArcForge and choose **File → Open by path…**. The modal should display the focused path field above the archive with its menu controls disabled. Click the File heading and confirm the modal stays open. Replace the field with the full path of the second ZIP, then press Escape. The first ZIP should remain open. Open the same command again and capture the dialog with the second path selected. Press Return and confirm the second ZIP opens in the workspace.

Both X11 replays completed the sequence and checked the selected helper process. Separate native helper probes verified the X11 transient owner, starting focus, Enter, Escape with an edited field, and dismissal when the owner's input pipe closed. The selected text scrolls horizontally when the path is longer than the field. The archive table and Inspector remain visible behind the prompt.

## Wayland on GNOME Shell and Plasma

The original screenshots include native window chrome. Both runs used Linux ARM64, a light 1040 × 700 point ArcForge client, a nested Wayland desktop at 1440 × 900 and 1×, and an outer 1600 × 1000 Xvfb display at 96 DPI. Both used ArcForge and helpers from source commit `da280fe2ccc6f5dd23b3b82d97c478f7a43ff047` with the pinned Rust toolchain.

| Environment | Native prompt after reopening | Second archive open | Replay report |
| --- | --- | --- | --- |
| Ubuntu 24.04, GNOME Shell 46.0 and Mutter 46.2, GTK 4.14.5 and libadwaita 1.5.0 | [Retained draft](gnome-wayland-arm64/04-retained-draft.png) | [Return result](gnome-wayland-arm64/05-opened.png) | [GNOME report](gnome-wayland-arm64/replay.json) |
| Debian 13, Plasma and KWin 6.3.6, Qt 6.8.2 and Breeze 6.3.5 | [Retained draft](plasma-wayland-arm64/04-retained-draft.png) | [Return result](plasma-wayland-arm64/05-opened.png) | [Plasma report](plasma-wayland-arm64/replay.json) |

Use an isolated nested session with both `DISPLAY` and `WAYLAND_DISPLAY` set. Enable the session's AT-SPI accessibility bus and install Python's `pyatspi` and PyGObject, `xdotool`, `libXtst`, ImageMagick `import`, and Tesseract. Build the matching helper as above and keep it beside ArcForge. Run the replay from the repository with a fresh output directory and the helper for the running desktop.

```sh
python3 scripts/check_wayland_open_path.py target/debug/arcforge /tmp/arcforge-open-path-gnome \
  --source "$(git rev-parse HEAD)" --helper arcforge-alert-gtk
```

For Plasma use `--helper arcforge-alert-kde` and a fresh output directory. The script generates two ZIP fixtures and drives the File menu and keyboard through the nested compositor with XTEST. ArcForge runs with only Wayland available. The replay verifies owner export, reads the focused helper's complete path through AT-SPI, checks that the parent File menu stays closed when clicked, and verifies that Escape keeps the first archive open. The next invocation must show the edited path. Return opens the second archive, and both files must retain their original bytes.

Earlier captures cover the [macOS sheet](../macos-open-by-path/README.md). [Windows Open by Path PR](https://github.com/stokaro/arcforge/pull/461)

## GNOME parent handle ending in a colon

A dark GNOME Shell 46.0 and Mutter 46.2 Wayland session on Ubuntu 24.04.5
ARM64 ran the clean development package from
`a30ec9bffb771f196d4f6bbe024feac4dd69062d`. ArcForge used a 900 × 660
logical-point client. The unaltered 1600 × 1000 PNGs show the composed
desktop with native window chrome. The nested output was 1440 × 900 at 1×.

Generate the synthetic archive with
`python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`.
Open File → Open by path, then press Escape. Repeat until the Wayland
trace shows a compositor-generated export ending in a colon. An earlier
clean package of `9a723e80` received such an export and showed the
in-window path editor on that request.
[Earlier report and original frame](https://github.com/stokaro/arcforge/actions/runs/47512119339/artifacts/15928494396)

With the fix, all 48 requests opened the GTK path editor. The last request
used a handle ending in a colon. AT-SPI read the focused archive path before
and after a pointer click on the owner's File heading. The menu stayed
closed. Escape restored keyboard focus to the same archive, and the ZIP
stayed byte-identical.

| Scene | Capture |
| --- | --- |
| Focused native path editor above the archive | [GNOME dark PNG](gnome-colon-parent/01-path-editor.png) |
| The archive regained focus after Escape | [GNOME dark PNG](gnome-colon-parent/02-returned-to-archive.png) |

[Measured replay](gnome-colon-parent/replay.json) ·
[Original frames and protocol report](https://github.com/stokaro/arcforge/actions/runs/47513861298/artifacts/15930513147) ·
[Replay driver](https://github.com/stokaro/arcforge/blob/a1cf9d80/scripts/probe_gnome_colon_owner.py)
