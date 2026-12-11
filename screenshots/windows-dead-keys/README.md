# Dead keys and AltGr in archive Search and Rename on Windows

The [native replay](https://github.com/stokaro/arcforge/actions/runs/48711238117)
composed `café` with the United States-International keyboard and typed `ś`
with AltGr on the Polish (Programmers) keyboard, on Windows
Server 2025 Datacenter 24H2 build 26100.33828 x64 (runner image
`win25-vs2026` 20261129.326.1) and Windows 11 25H2 build 26200.9974 ARM64
(`win11-vs2026-arm64` 20261127.230.1), with a 1024 × 768 screen at 96 DPI
in light appearance, on a temporary interactive Win32 desktop. The
application is a debug build of `feat/p1-closeout` at
`e945d3403bc277c76e9cb905afda8506102ee294`, whose product sources the job
checked before building; the probe branch commit `3aa75d67` ran
[the replay](../../scripts/check_windows_dead_keys.ps1) through
`scripts/run_windows_native_desktop.ps1 -Check DeadKeys`.

## Reproduction

The workflow first adds `0409:00020409` (United States-International) and
`0415:00000415` (Polish) to the runner user's language list. After the replay
it takes both out again;
[`keyboard-layouts.json`](windows-server-2025-x64/keyboard-layouts.json)
records the list before, after and restored. The replay writes `Dead keys.zip`
with `café notes.txt` and `Guide.txt`, opens it with a 920 × 610 client, and
asks the ArcForge window to switch to the international layout with
`WM_INPUTLANGCHANGEREQUEST`. The active layout changed from `04090409` to
`F0010409` on both runners.

Each key is a `SendInput` event with the virtual key and the layout's scan
code: C, A, F, the apostrophe key (a dead acute accent in this layout) and
E. After each key the replay records the focused field's value, the window
title and the application's window list.

1. Ctrl+F focuses Search. The field reads `c`, `ca`, `caf`, `caf` after the
   dead key, then `café`. Only `café notes.txt` stays in the results.
   Ctrl+A, Backspace and Escape clear Search.
2. Down selects `Guide.txt` and F2 opens the Rename editor. Ctrl+A, the same
   five keys and the typed `.txt` produce `café.txt`. Enter stages the
   rename: the title gains `*`, the rows are `café.txt` and
   `café notes.txt`, and the source ZIP keeps its hash.
3. With that rename staged, the window switches to the Polish layout,
   `04150415`, and Ctrl+F focuses Search. AltGr+S types `ś` and does not
   save (#729): Windows reports AltGr as Ctrl with Alt. Ctrl+Alt+S on this
   layout types the same letter and does not save either. Ctrl+S from the same
   field then saves the archive, with `café.txt` in it.

No key of steps 1 and 2 left the field, changed the title or opened a window,
so neither the dead key nor the composed character fired a shortcut. At the
end the replay returns the window to `04090409` and unloads both layouts.

| Scene | Windows 11 ARM64 | Windows Server 2025 x64 |
| --- | --- | --- |
| `café` composed in Search, results filtered | [01](windows-11-arm64/01-search-composed.png) | [01](windows-server-2025-x64/01-search-composed.png) |
| `café.txt` in the Rename editor | [02](windows-11-arm64/02-rename-composed.png) | [02](windows-server-2025-x64/02-rename-composed.png) |
| Staged rename | [03](windows-11-arm64/03-rename-staged.png) | [03](windows-server-2025-x64/03-rename-staged.png) |
| `ś` typed with AltGr in Search | [04](windows-11-arm64/04-search-altgr.png) | [04](windows-server-2025-x64/04-search-altgr.png) |

The captures use the workspace's DWM frame, 922 × 611, including native
chrome. The [ARM64 report](windows-11-arm64/dead-keys.json) and
[x64 report](windows-server-2025-x64/dead-keys.json) hold the per-key
trail. See the [ARM64 artifact](https://github.com/stokaro/arcforge/actions/runs/48711238117/artifacts/16487370353)
and [x64 artifact](https://github.com/stokaro/arcforge/actions/runs/48711238117/artifacts/16486312701)
for the original files. The dead key part also passed on `cfad2ae9` in
[run 48567708641](https://github.com/stokaro/arcforge/actions/runs/48567708641) and on `ae347448` in
[run 48560167851](https://github.com/stokaro/arcforge/actions/runs/48560167851).

Only the acute accent was composed. Other dead keys (grave, circumflex,
diaeresis, tilde), a dead key followed by a character it cannot combine with,
AltGr in the Rename editor and other layouts were not run. Japanese IME
evidence for the same fields is recorded separately.