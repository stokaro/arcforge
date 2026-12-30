# Windows workspace · x64

[Native desktop capture](https://github.com/stokaro/arcforge/actions/runs/52818817001) at [`7f9b574531`](https://github.com/stokaro/arcforge/commit/7f9b57453182a086ece11a4cae6884479562ff8e). Windows Server 2025 Datacenter 24H2, build 26100.34034, X64. Monitor 1024 × 768 at 100%. The original whole window includes DWM chrome. No image processing was applied.

| Scene | Pixels | DPI |
| --- | --- | --- |
| [sample-test](sample-test.png) | 1010 × 709 | 96 |
| [sample-text](sample-text.png) | 1010 × 709 | 96 |
| [light-overview](light-overview.png) | 946 × 679 | 96 |
| [light-preview](light-preview.png) | 946 × 679 | 96 |
| [light-member-info](light-member-info.png) | 946 × 679 | 96 |
| [light-output](light-output.png) | 946 × 679 | 96 |
| [dark-output](dark-output.png) | 946 × 679 | 96 |

For `sample-test`, create a second ZIP with the same basename, member and 31 UTF-8 bytes including CRLF as the installer test. Open it in a fresh portable profile, then run Test with Ctrl+T. This is a separate keyboard reproduction, not evidence of Explorer invoking the installed verb.

Use the workflow at the pinned revision with a new profile and an interactive desktop. It sets up the display driver and the environment before running the following commands.

```powershell
$env:TARGET = 'x86_64-pc-windows-msvc'
cargo build --locked --target $env:TARGET -p arcforge --features native-capture
./scripts/run_windows_native_desktop.ps1 -Check FieldNotes -Output "$env:RUNNER_TEMP/evidence/field-notes"
```

The driver generates Field notes.zip. Light and dark use independent portable homes. Open the root, run Ctrl+T for the light test, expand Illustrations and select Alpine lake.png for Preview. Shift+Down twice selects the three adjacent images. Extract prepares the output plan. The data, image, installed Shell icons and user locations are specific to this fixture and desktop.

* Debug executable SHA-256 `154f044263bbe8dd447648368defab73f59a60403147b66f59f5c467b96a6502`
* Field notes.zip SHA-256 `f2a46999fbf5351426a037c0028add051ad8c3032a79a92022b0bde0e511a7ad`

The visual checks cover only these states. Use the linked run for the separate workflow outcomes.
