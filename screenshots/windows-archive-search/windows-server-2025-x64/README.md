# Japanese archive Search and Rename on Windows Server 2025

The [native replay](https://github.com/stokaro/arcforge/actions/runs/48715541522)
composed `日本` with Microsoft Japanese IME in ArcForge's Search and Rename
fields on Windows Server 2025 Datacenter 24H2 build 26100.33828 x64
(`win25-vs2026` 20261129.326.1), at 96 DPI in light appearance. The application is
a debug build of `feat/p1-closeout` at
`e945d3403bc277c76e9cb905afda8506102ee294`, whose product sources the job
checked before building. The probe branch commit `5efdc213` ran
[the check](../../../scripts/check_windows_ime.ps1). The steps are those of
the replay on Windows 11 ARM64, for [Search](../README.md) and for
[Rename](../../zip-rename/windows-arm64-ime/README.md), and the results are
the same. Only canceling takes one Escape more, four instead of three: here the
second and the third both leave the reading `にほん`. The standard edit needs
the fourth one too.

| State | 902 × 661 window |
| --- | --- |
| Search, the candidate list highlights 日本 | [Conversion candidates](01-conversion-candidates.png) |
| Search after Return | [Confirmed query and the matching row](02-confirmed-search.png) |
| Rename, the candidate list highlights 日本 | [Conversion candidates](03-rename-conversion-candidates.png) |
| Rename after the first Return | [Confirmed text in the editor, nothing staged](04-rename-confirmed-draft.png) |
| Rename after the second Return | [Staged rename](05-rename-staged.png) |

A standard Windows edit on the same desktop went through the same steps first.
After every key it held the same text as ArcForge's fields, and Return
confirmed `日本`.

[Report with the state after every key](replay.json) ·
[Original artifact](https://github.com/stokaro/arcforge/actions/runs/48715541522/artifacts/16489026227)
