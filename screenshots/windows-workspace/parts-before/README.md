# New archive — Down on One file before the radio group fix

[Windows job](https://github.com/stokaro/arcforge/actions/runs/52585504997/job/162713221351) · [desktop driver](https://github.com/stokaro/arcforge/blob/75b55da35f09187546db3bf2b61394a4c8248cb2/scripts/check_windows_preset_supplement.ps1) · [native regression](https://github.com/stokaro/arcforge/blob/75b55da35f09187546db3bf2b61394a4c8248cb2/crates/platform-windows/src/windows/form/tests/assistant.rs#L450)

Windows Server 2025 Datacenter 24H2 build 26100.34034 x64, 1920 × 1080. Light, 96 DPI, debug 0.4.0-dev with native-capture at 75b55da. The production code matches c523a83. Four disposable text inputs. On Parts, Tab reached One file. After a single Down key the native Button still named One file and Size of a part never appeared. The new native arrow test also failed on focus while the existing click test passed. The driver stopped before saving a preset or writing an archive.

| Observation | Original Windows frames in order |
| --- | --- |
| [check](check.json) | [four](four.png) · [list](list.png) · [one](one.png) · [down](down.png) · [failure](failure.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
