# Japanese archive search on Windows ARM64

The [native replay](https://github.com/stokaro/arcforge/actions/runs/48715541522)
composed `日本` with Microsoft Japanese IME in ArcForge's Search and Rename
fields on Windows 11 25H2 build 26200.9974 ARM64 (`win11-vs2026-arm64`
20261127.230.1), at 96 DPI in light appearance. The application is a debug build
of `feat/p1-closeout` at `e945d3403bc277c76e9cb905afda8506102ee294`,
whose product sources the job checked before building. The probe branch commit
`5efdc213` ran [the check](../../scripts/check_windows_ime.ps1) through
`scripts/run_windows_native_desktop.ps1 -Check InputMethod`. This page shows
Search; [Rename](../zip-rename/windows-arm64-ime/README.md) has its own.

The workflow installs the Windows capability `Language.Basic~~~ja-JP` and adds
Japanese to the runner user's language list. Every key press is a `SendInput`
event with a virtual key and a scan code. A standard Windows edit goes through the
same steps first, so a failure of the input method would show there. After
every key it held the same text as ArcForge's fields, and Return confirmed
`日本`.

The check writes `IME Search.zip` with `Canada.txt` and `日本-guide.txt` and
opens it with a 900 × 660 client. After each key it records the text of the
field, the focused element, the title, the rows, the selected rows and the
hash of the ZIP. During a composition only the text of the field may change.

1. Ctrl+F focuses Search. The query `guide`, sent as Unicode text, leaves
   `日本-guide.txt`. After
   Ctrl+A, Ctrl+Caps Lock selects Hiragana, and n i h o n n composes `にほん`
   over the query. The rows stay filtered by `guide`.
2. Left and Right stay in the reading. Space converts it to `日本`, and Space
   again opens the candidate list at `二本`. Down and Up move in that list
   only, and no row is selected.
3. Escape closes the list, Escape again brings the reading back, and the third
   one cancels the composition. The field has `guide` again and keeps the
   focus.
4. With an empty field the same keys compose `日本`. Both rows stay until
   Return confirms the word. The field keeps the focus and only
   `日本-guide.txt` is left.
5. The next Return goes to the archive list and keeps the query (#728).

| State | Windows 11 ARM64 | Windows Server 2025 x64 |
| --- | --- | --- |
| The candidate list highlights 日本, both rows shown | [01](01-conversion-candidates.png) | [01](windows-server-2025-x64/01-conversion-candidates.png) |
| 日本 confirmed, the matching row left | [02](02-confirmed-search.png) | [02](windows-server-2025-x64/02-confirmed-search.png) |

The frames are the workspace's 902 × 661 DWM frame with native chrome. The
[report](replay.json) holds the state after every key. See the
[original artifact](https://github.com/stokaro/arcforge/actions/runs/48715541522/artifacts/16487937437).

The check also passed on [Windows Server 2025 x64](windows-server-2025-x64/README.md).
The trials on [Windows Server 2022 x64](windows-server-2022-x64/README.md) are
from `1daac7f2` and were not repeated; they did not press Escape or an arrow
key other than Up during a composition.

Not covered: other input methods, words of several clauses, typing with the
kana layout, and a change of the focus during a composition.
