# Open by Path on Linux

The original 1280 × 800 X11 screenshots include the ArcForge and Openbox window decorations at 96 DPI, with light appearance and Mesa software OpenGL.

| Scene | Environment |
| --- | --- |
| [GTK prompt](x86_64-unknown-linux-gnu/01-gtk-path-prompt.png) | Debian 12 x64, Openbox 3.6.1, GTK 4.8.3, libadwaita 1.2.2, GNOME selected as the desktop |
| [Qt/Breeze prompt](x86_64-unknown-linux-gnu/02-kde-path-prompt.png) | Debian 13 x64, Openbox 3.6.1, Qt 6.8.2, KDE Frameworks 6.13, Breeze 6.3.5, KDE selected as the desktop |

Both builds use source commit `ebbd0384e265a284d1eb82a26b5624e3c7798b6f` and the pinned Rust toolchain. Build ArcForge and the GTK helper with `cargo build --locked -p arcforge -p arcforge-alert-gtk`. For the Qt run, build `crates/platform-linux/kde-alert` with CMake and place `arcforge-alert-kde` next to the executable.

Create two ZIP files with Python's `zipfile`. Give `Původní archiv.zip` one member named `originalmarker.txt` and `replacement archive.zip` one member named `replacementmarker.txt`. Give both members the text `Archive used by the Open by Path replay.` followed by a line feed. Open the first ZIP in ArcForge and choose **File → Open by path…**. The modal should display the focused path field above the archive with its menu controls disabled. Click the File heading and confirm the modal stays open. Replace the field with the full path of the second ZIP, then press Escape. The first ZIP should remain open. Open the same command again and capture the dialog with the second path selected. Press Return and confirm the second ZIP opens in the workspace.

Both X11 replays completed the sequence and checked the selected helper process. Separate native helper probes verified the X11 transient owner, starting focus, Enter, Escape with an edited field, and dismissal when the owner's input pipe closed. The selected text scrolls horizontally when the path is longer than the field. The archive table and Inspector remain visible behind the prompt. Wayland runtime verification for this command remains pending. Earlier captures cover the [macOS sheet](../macos-open-by-path/README.md). [Windows Open by Path PR](https://github.com/stokaro/arcforge/pull/461)
