# Self-extracting 7z on Windows

[Issue #120](https://github.com/stokaro/arcforge/issues/120) lets ArcForge write a 7z archive behind its own small extraction program, as an `.exe` that runs on a Windows PC without an archiver.

The scene comes from the labeled CI run [50318690036](https://github.com/stokaro/arcforge/actions/runs/50318690036) on the merge commit `3edd70393` (branch `217158aa5` into main `8f917c991`): Windows Server 2025 x64 (image `windows-2025-vs2026` 20261213.340) and Windows 11 Arm64 (image `windows-11-vs2026-arm64` 20261213.244), 100% scale, light theme, with the capture fixtures. Each frame is the whole native window, 611 × 473, captured from the desktop.

| Scene | x64 | Arm64 |
| --- | --- | --- |
| New Archive save panel | [56-new-archive-panel.png](x86_64-pc-windows-msvc/56-new-archive-panel.png) | [56-new-archive-panel.png](aarch64-pc-windows-msvc/56-new-archive-panel.png) |

File → New Archive opens the system's own Save dialog with "Save as type" set to ZIP. The type list is closed in the frame; the scene reads the dialog's file types and requires "Self-extracting 7z archive (`.exe`)" among them. On both architectures it is the third type, after ZIP and 7z, followed by RAR, CAB, the TAR and single-file types. Choosing it creates the archive with the bundled `arcforge-sfx.exe`; `verify-package` on the same legs creates one, runs it twice and checks it with 7-Zip.

macOS and Linux do not offer the type: the extraction program is a Windows program, so their New Archive panels in the same run list no `.exe`, as scene 56 there requires.
