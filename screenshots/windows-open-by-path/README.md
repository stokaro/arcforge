# Open by Path on Windows

The [native path dialog](open-by-path-windows.png) was captured on GitHub Actions' Windows Server 2025 x64 desktop (build 26100), at 96 DPI, in light appearance. It shows the native dialog including its own window chrome. The owner window is outside the capture. The synthetic ZIP fixtures contain the generated 320-row archive Outline.

The run used source tree `94bd59a55c030719a7a851b529d65eff620e8d5c` from PR head `08f982a163513f201be17dbc2245336bb04aa254`. The [native input script](../../scripts/check_windows_marquee.ps1) found Open by Path by name in the Win32 File menu, clicked it, verified the disabled owner and focused edit field, and typed and read back `Field Notes — Привет.zip`. Escape restored the original archive. The next invocation displayed the retained draft.

The final combined assertion timed out after Enter. This run does not establish that the second ZIP opened or that the owner regained focus after confirmation. The Windows 11 ARM64 replay stopped before invoking the File menu because the runner could not bring ArcForge to the foreground. [Windows x64 and ARM64 run](https://github.com/stokaro/arcforge/actions/runs/47274428757)
