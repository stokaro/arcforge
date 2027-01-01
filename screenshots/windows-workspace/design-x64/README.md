# Windows workspace · x64

[Native desktop capture](https://github.com/stokaro/arcforge/actions/runs/52811594385) at [`2748d1fa7b`](https://github.com/stokaro/arcforge/commit/2748d1fa7b80021d280bdf21754d9e4b728a39de). Windows Server 2025 Datacenter 24H2, build 26100.34034, X64. Monitor 1024 × 768 at 100%. The original whole window includes DWM chrome. No image processing was applied.

| Scene | Pixels | DPI |
| --- | --- | --- |
| [sample-test](sample-test.png) | 1010 × 709 | 96 |
| [light-open](light-open.png) | 946 × 679 | 96 |
| [light-overview](light-overview.png) | 946 × 679 | 96 |
| [light-preview](light-preview.png) | 946 × 679 | 96 |
| [light-member-info](light-member-info.png) | 946 × 679 | 96 |
| [light-member-hex](light-member-hex.png) | 946 × 679 | 96 |
| [light-three](light-three.png) | 946 × 679 | 96 |
| [light-output](light-output.png) | 946 × 679 | 96 |
| [light-options](light-options.png) | 946 × 679 | 96 |
| [light-test](light-test.png) | 946 × 679 | 96 |
| [dark-open](dark-open.png) | 946 × 679 | 96 |
| [dark-preview](dark-preview.png) | 946 × 679 | 96 |
| [dark-output](dark-output.png) | 946 × 679 | 96 |
| [dark-options](dark-options.png) | 946 × 679 | 96 |
| [dark-complete](dark-complete.png) | 946 × 679 | 96 |

For `sample-test`, create a second ZIP with the same basename, member and 31 UTF-8 bytes including CRLF as the installer test. Open it in a fresh portable profile, then run Test with Ctrl+T. This is a separate keyboard reproduction, not evidence of Explorer invoking the installed verb.

Use the workflow at the pinned revision with a new profile and an interactive desktop. It sets up the display driver and the environment before running the following commands.

```powershell
$env:TARGET = 'x86_64-pc-windows-msvc'
cargo build --locked --target $env:TARGET -p arcforge --features native-capture
./scripts/run_windows_native_desktop.ps1 -Check FieldNotes -Output "$env:RUNNER_TEMP/evidence/field-notes"
```

The driver generates Field notes.zip. Light and dark use independent portable homes. Open the root, run Ctrl+T for the light test, expand Illustrations and select Alpine lake.png for Preview. Shift+Down twice selects the three adjacent images. Extract prepares the output plan. The data, image, installed Shell icons and user locations are specific to this fixture and desktop.

* Debug executable SHA-256 `3347ae4b2b1e4a491e0aa7aa0b3ff6e2a61a5379b39a7285d87e921fb52a9016`
* Field notes.zip SHA-256 `f2a46999fbf5351426a037c0028add051ad8c3032a79a92022b0bde0e511a7ad`

The visual checks cover only these states. Use the linked run for the separate workflow outcomes.
