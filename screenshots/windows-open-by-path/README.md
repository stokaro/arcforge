# Open by Path on Windows

The [native path dialog](open-by-path-windows.png) was captured on GitHub Actions' Windows Server 2025 x64 desktop (build 26100), at 96 DPI, in light appearance. It shows the native dialog including its own window chrome. The owner window is outside the capture. The synthetic ZIP fixtures contain the generated 320-row archive Outline.

The run used source tree `94bd59a55c030719a7a851b529d65eff620e8d5c` from PR head `08f982a163513f201be17dbc2245336bb04aa254`. The [native input script](../../scripts/check_windows_marquee.ps1) found Open by Path by name in the Win32 File menu, clicked it, verified the disabled owner and focused edit field, and typed and read back `Field Notes — Привет.zip`. Escape restored the original archive. The next invocation displayed the retained draft.

The final combined assertion timed out after Enter in that run. [Initial Windows x64 and ARM64 run](https://github.com/stokaro/arcforge/actions/runs/47274428757)

The [next x64 replay](https://github.com/stokaro/arcforge/actions/runs/47277240437) used source tree `889a2adfb1976057dd386113f3c945c3c7f7b7f1` from PR head `ddf8035252eacf27f5a637ee2f1cf5687ab80a50`, with the same OS, scale, appearance, and synthetic fixture. It typed the absolute Unicode path, verified Escape and the retained draft, then separately checked that Enter dismissed the dialog, opened the second ZIP, and returned focus to its enabled window. The [902 × 541 composed window capture](open-by-path-confirmed.png) shows the loaded archive with its native title bar and menus. The replay compared the two fixture files with their original bytes after the interaction.

The Windows 11 ARM64 replay stopped before invoking the File menu in both runs. The runner could not bring ArcForge to the foreground, so ARM64 remains unverified for this interaction.
