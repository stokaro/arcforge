# Open by Path on Windows

The [native path dialog](open-by-path-windows.png) was captured on GitHub Actions' Windows Server 2025 x64 desktop (build 26100), at 96 DPI, in light appearance. It shows the native dialog including its own window chrome. The owner window is outside the capture. The synthetic ZIP fixtures contain the generated 320-row archive Outline.

The run used source tree `94bd59a55c030719a7a851b529d65eff620e8d5c` from PR head `08f982a163513f201be17dbc2245336bb04aa254`. The [native input script](../../scripts/check_windows_marquee.ps1) found Open by Path by name in the Win32 File menu, clicked it, verified the disabled owner and focused edit field, and typed and read back `Field Notes — Привет.zip`. Escape restored the original archive. The next invocation displayed the retained draft.

The final combined assertion timed out after Enter in that run. [Initial Windows x64 and ARM64 run](https://github.com/stokaro/arcforge/actions/runs/47274428757)

The [next x64 replay](https://github.com/stokaro/arcforge/actions/runs/47277240437) used source tree `889a2adfb1976057dd386113f3c945c3c7f7b7f1` from PR head `ddf8035252eacf27f5a637ee2f1cf5687ab80a50`, with the same OS, scale, appearance, and synthetic fixture. It typed the absolute Unicode path, verified Escape and the retained draft, then separately checked that Enter dismissed the dialog, opened the second ZIP, and returned focus to its enabled window. The [902 × 541 composed window capture](open-by-path-confirmed.png) shows the loaded archive with its native title bar and menus. The replay compared the two fixture files with their original bytes after the interaction.

## Windows 11 ARM64

The first standard ARM64 run could not foreground ArcForge. The
[isolated native replay](https://github.com/stokaro/arcforge/actions/runs/47311581601/job/144968024677)
on Windows 11 build 26200 used the unchanged ARM64 development package
from [PR CI](https://github.com/stokaro/arcforge/actions/runs/47304540218#artifacts).
The package digest matched its evidence. The clean build commit
`e7335175692bd4e9cc4c814e764c5984934af1d5` has the same tree
`c2c13bda1a4ea1fcf0f8c72b98ca9a561b910da0` as PR head `208ae3da8551`.

The replay opened the File menu with Alt+F, clicked Open by path, and
verified that Windows focused the edit control and disabled its owner.
It typed the synthetic absolute path containing `Field Notes — Привет.zip`
through Win32 Unicode input and read the complete value back. Escape
restored the original archive and owner focus. Reopening kept the draft
and field focus. Enter dismissed the dialog, opened the new ZIP, and
returned focus to the enabled owner. Both fixture files retained their
original bytes.

| Original capture | Scene |
| --- | --- |
| [510 × 175 native dialog](windows-11-arm64/open-by-path-windows.png) | The title, label, full Unicode path, and Open and Cancel buttons are visible. |
| [902 × 541 composed window](windows-11-arm64/open-by-path-confirmed.png) | The second archive is visible in the caption, navigation bar, and bottom path. The Inspector stays open without a selected file. The trailing column is partially visible at this width. |

Both frames use light appearance at 96 DPI.
[Native replay trace](windows-11-arm64/replay.json) ·
[Original run artifact](https://github.com/stokaro/arcforge/actions/runs/47311581601/artifacts/15828762611)

The [pinned workflow](https://github.com/stokaro/arcforge/blob/2e8ab6e12676ad421a21cf920441513c9d6d6acb/.github/workflows/windows-open-path-arm64-probe.yml)
runs the [path scenario](https://github.com/stokaro/arcforge/blob/2e8ab6e12676ad421a21cf920441513c9d6d6acb/scripts/check_windows_marquee.ps1)
on a [temporary interactive desktop](https://github.com/stokaro/arcforge/blob/2e8ab6e12676ad421a21cf920441513c9d6d6acb/scripts/probe_windows_open_path_desktop.ps1).
Its capture waits for the dialog pixels to replace the underlying archive
pixels and settle. The runner restored its original desktop and removed
the synthetic fixture drive afterward. This replay covers a clean archive;
the unsaved-changes decision and other display scales remain unverified
in this scenario.
