# Self-extracting 7z on Windows

[Issue #120](https://github.com/stokaro/arcforge/issues/120) lets ArcForge write a 7z archive behind its own small extraction program, as an `.exe` that runs on a Windows PC without an archiver.

The original save panel scene comes from the labeled CI run [50318690036](https://github.com/stokaro/arcforge/actions/runs/50318690036) on the merge commit `3edd70393` (branch `217158aa5` into main `8f917c991`): Windows Server 2025 x64 (image `windows-2025-vs2026` 20261213.340) and Windows 11 Arm64 (image `windows-11-vs2026-arm64` 20261213.244), 100% scale, light theme, with the capture fixtures. Each frame is the whole native window, 611 × 473, captured from the desktop.

| Scene | x64 | Arm64 |
| --- | --- | --- |
| New Archive save panel | [56-new-archive-panel.png](x86_64-pc-windows-msvc/56-new-archive-panel.png) | [56-new-archive-panel.png](aarch64-pc-windows-msvc/56-new-archive-panel.png) |

File → New Archive opens the system's own Save dialog with "Save as type" set to ZIP. The type list is closed in the frame; the scene reads the dialog's file types and requires "Self-extracting 7z archive (`.exe`)" among them. On both architectures it is the third type, after ZIP and 7z, followed by RAR, CAB, the TAR and single-file types. At that revision choosing it created the archive with the bundled `arcforge-sfx.exe`; `verify-package` on the same legs creates one, runs it twice and checks it with 7-Zip.

macOS and Linux do not offer the type: the extraction program is a Windows program, so their New Archive panels in the same run list no `.exe`, as scene 56 there requires.

## Choose a processor on Windows on Arm

[Issue #935](https://github.com/stokaro/arcforge/issues/935) adds a choice after compression. An Arm PC can create an archive for an Intel or AMD PC. The Arm64 button remains the default for compatibility with Windows 10 on Arm. The x64 package already creates x64 archives and skips this question. The Mac and Linux panels still omit this Windows type.

| Compression | Processor |
| --- | --- |
| ![New Archive offers LZMA2, Store and Cancel](aarch64-pc-windows-msvc/01-compression.png) | ![ArcForge asks which processor will run the archive, with Arm64 focused](aarch64-pc-windows-msvc/02-processor.png) |

These are unmodified 994 × 697 desktop captures including the owner window, title bar and native TaskDialog. Windows 11 Enterprise Arm64 build 26200, light appearance, 96 DPI, 100% scale. The standard message area wraps the explanation above a single row of buttons. Both questions keep the toolbar and selection visible behind the modal window. Calendar.txt in the sample Workshop.zip supplies context for the presentation replay.

1. Choose **File → New Archive** on Windows on Arm and save as **Self-extracting 7z archive**. Choose **LZMA2** or **Store**. Choose the processor, or press Escape to cancel.
2. The [build](https://github.com/stokaro/arcforge/actions/runs/50939113897/job/157250469383) at `52b507495` used the application code from `5027e76fd`. It recorded the actual New Archive questions by running `cargo test --locked --target aarch64-pc-windows-msvc -p arcforge-ui-egui --lib -- windows_arm_can_choose_x64 --test-threads=1` with `ARCFORGE_ALERT_INVENTORY` pointing to an empty JSON Lines file. Both compression choices and cancellation are covered by the state test.
3. The first attempts lost the foreground to the hosted desktop's WSL update prompt. The [successful replay](https://github.com/stokaro/arcforge/actions/runs/50941631872) at [`9f99799f7`](https://github.com/stokaro/arcforge/blob/9f99799f726e792764ac6bfdba6df2def66016fc/scripts/capture_windows_sfx.ps1) used the same presenter and inventory on a disposable desktop. Return selected LZMA2 and Arm64. Escape canceled each question. The automation exercised the native presenter separately from the save panel.

### Check the same archive on both processors

The [Arm64 job](https://github.com/stokaro/arcforge/actions/runs/50939113897/job/157250468861) checked the app, CLI, extraction programs, archive offsets and both generated prefixes. It sent the 700,290-byte x64 archive to the [x64 job](https://github.com/stokaro/arcforge/actions/runs/50939113897/job/157258553107) on Server 2025 build 26100. Both jobs verified the same SHA-256, extracted the same seven paths, compared the bytes with the reference and an independent 7-Zip extraction, and rechecked the executable after extraction. See the [reproduction script](https://github.com/stokaro/arcforge/blob/52b507495bec18ea9d632886c5f829727b76efed/scripts/check_windows_sfx_compatibility.py). Windows 10 and release signing were outside this run.
