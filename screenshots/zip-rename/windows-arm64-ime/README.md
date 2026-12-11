# Japanese archive rename on Windows ARM64

The same [native replay](https://github.com/stokaro/arcforge/actions/runs/48715541522)
as for [Search](../../windows-archive-search/README.md) went on with Rename in
the same window, with Microsoft Japanese IME on Windows 11 ARM64 build
26200.9974, at 96 DPI in light appearance. The application is a debug build
of `feat/p1-closeout` at `e945d3403bc277c76e9cb905afda8506102ee294`; the
probe branch commit `5efdc213` ran
[the check](../../../scripts/check_windows_ime.ps1).

Down selects `Canada.txt`, F2 opens the editor and Ctrl+A selects the name.
During a composition only the text of the editor may change: the focus, the
title, the rows, the selected row and the ZIP are compared after every key.

| Keys | Observed state |
| --- | --- |
| n i h o n n, Left, Right, Space, Space, Down, Up, Up | `にほん`, `日本`, `二本`, the third candidate, `二本`, `日本`. The arrow keys move in the reading and in the candidate list; `Canada.txt` stays selected. |
| Escape three times | The list closes, the reading comes back, and the composition is canceled. The editor stays open with `Canada.txt`. |
| Ctrl+A, then the first row of keys again | [The candidate list](03-rename-conversion-candidates.png) highlights 日本. |
| First Return | [Confirmed text](04-rename-confirmed-draft.png): the editor keeps 日本 and the focus, the title has no `*`, nothing is staged. |
| Second Return | [Staged rename](05-rename-staged.png): the title gains `*`, the rows are 日本 and 日本-guide.txt, and the source ZIP keeps its hash. |

The report of the replay is [beside the Search frames](../../windows-archive-search/replay.json).
[Windows Server 2025 x64](../../windows-archive-search/windows-server-2025-x64/README.md)
gave the same results. See the
[original artifact](https://github.com/stokaro/arcforge/actions/runs/48715541522/artifacts/16487937437).
