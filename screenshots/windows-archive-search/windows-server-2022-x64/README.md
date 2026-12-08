# Japanese archive Search and Rename on Windows x64

The Microsoft Japanese IME replay used the clean `1daac7f2` package on
Windows Server 2022 x64 build 20348.0 with a fresh portable profile per
workspace. A standard Windows Edit control committed `二本` independently
on the same isolated desktop. The ArcForge fixture contains `Canada.txt`
and `日本-guide.txt`. Both the application and ZIP stayed byte-identical.
The observer captured the original 902 × 692 windows at 96 DPI, 1× app
zoom, and Light appearance without changing focus.

| Native input | Observed state |
| --- | --- |
| Ctrl+F and Japanese composition | [Candidate list](01-conversion-candidates.png) highlights 日本 in Search. |
| Return, then Escape | [Confirmed query](02-confirmed-search.png) retains 日本 and the only matching row, 日本-guide.txt. |
| Down, F2, Ctrl+A, and Japanese composition | [Candidate list](03-rename-conversion-candidates.png) highlights 日本 in the editor for Canada.txt. |
| First Return | [Confirmed editor text](04-rename-confirmed-draft.png) keeps 日本 in the editor and retains the original title and name in the Inspector. |
| Second Return | [Staged rename](05-rename-staged.png) shows an edited title, one pending change, and the unchanged sibling. |

Both measured trials produced `にほん` and committed `日本` in Search and
Rename. The first used the original key cadence with per-key UI Automation
readback. The second added 750 ms after the Hiragana switch. The images
above show the first trial. The first Search key followed the start of the
Hiragana shortcut by 295 ms and 1045 ms, respectively. The earlier Server
2022 replay produced `ihのん` in Search from the same package and keyboard
layout. Three further trials on one Server 2022 runner passed, including
the original protocol without intermediate accessibility reads. The earlier
mixed text did not recur, and its cause remains open. The separate
[Server 2025 replay](../windows-server-2025-x64/README.md) passed after the
language capability became available.

[Verified report and key timing](replay.json) ·
[Original captures and reports](https://github.com/stokaro/arcforge/actions/runs/48171494642/artifacts/16222397159) ·
[Earlier Server 2022 replay](https://github.com/stokaro/arcforge/actions/runs/48170501255/job/147846867843) ·
[Server 2025 provisioning result](https://github.com/stokaro/arcforge/actions/runs/48165245980/job/147828241904) ·
[Probe and fixture](https://github.com/stokaro/arcforge/blob/5936b78500d2777831746185fad0f214f47aa166/scripts/probe_windows_ime_search.ps1)
