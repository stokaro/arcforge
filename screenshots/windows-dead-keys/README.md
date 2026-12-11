# Dead keys in archive Search and Rename on Windows

The [native replay](https://github.com/stokaro/arcforge/actions/runs/48602991915)
composed `café` with the United States-International keyboard on Windows
Server 2025 Datacenter 24H2 build 26100.33828 x64 (runner image
`win25-vs2026` 20261129.326.1) and Windows 11 25H2 build 26200.9974 ARM64
(`win11-vs2026-arm64` 20261207.238.1), with a 1024 × 768 screen at 96 DPI
in light appearance, on a temporary interactive Win32 desktop. The
application is a debug build of `p1/accessibility` at
`ac84fd7c8406803bae1dffbc83180e2428fea59d`, whose product sources the job
checked before building; the probe branch commit `94a7e830` ran
[the replay](../../scripts/check_windows_dead_keys.ps1) through
`scripts/run_windows_native_desktop.ps1 -Check DeadKeys`.

## Reproduction

The workflow first adds `0409:00020409` (United States-International) to
the runner user's language list; [`keyboard-layouts.json`](windows-server-2025-x64/keyboard-layouts.json)
records the list before and after. The replay writes `Dead keys.zip` with
`café notes.txt` and `Guide.txt`, opens it with a 920 × 610 client, and
asks the ArcForge window to switch to that layout with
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

No key left the field, changed the title or opened a window, so neither
the dead key nor the composed character fired a shortcut.

| Scene | Windows 11 ARM64 | Windows Server 2025 x64 |
| --- | --- | --- |
| `café` composed in Search, results filtered | [01](windows-11-arm64/01-search-composed.png) | [01](windows-server-2025-x64/01-search-composed.png) |
| `café.txt` in the Rename editor | [02](windows-11-arm64/02-rename-composed.png) | [02](windows-server-2025-x64/02-rename-composed.png) |
| Staged rename | [03](windows-11-arm64/03-rename-staged.png) | [03](windows-server-2025-x64/03-rename-staged.png) |

The captures use the workspace's DWM frame, 922 × 611, including native
chrome. The [ARM64 report](windows-11-arm64/dead-keys.json) and
[x64 report](windows-server-2025-x64/dead-keys.json) hold the per-key
trail. See the [ARM64 artifact](https://github.com/stokaro/arcforge/actions/runs/48602991915/artifacts/16432373526)
and [x64 artifact](https://github.com/stokaro/arcforge/actions/runs/48602991915/artifacts/16433435942)
for the original files. The same replay also passed on `cfad2ae9` in
[run 48567708641](https://github.com/stokaro/arcforge/actions/runs/48567708641) and on `ae347448` in
[run 48560167851](https://github.com/stokaro/arcforge/actions/runs/48560167851).

Only the acute accent was composed. Other dead keys (grave, circumflex,
diaeresis, tilde), a dead key followed by a character it cannot combine
with, and other layouts were not run. Japanese IME evidence for the same
fields is recorded separately.
