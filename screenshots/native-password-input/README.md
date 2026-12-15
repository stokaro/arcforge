# Native password input methods

The replay uses a synthetic `readme.txt` and creates a disposable encrypted
archive. It starts at New Archive, exercises Japanese composition in the native
password dialog, and reopens the archive to verify the unlocked preview.

| Platform | Report |
| --- | --- |
| macOS 26 ARM64 | [AppKit sheet and Romaji](macos-26-arm64/README.md) |
| Windows Server 2025 x64 | [Win32 password dialog and Microsoft IME](windows-server-2025-x64/README.md) |
| GNOME Wayland x64 | [GTK password dialog and Mozc](gnome-wayland-x64/README.md) |
