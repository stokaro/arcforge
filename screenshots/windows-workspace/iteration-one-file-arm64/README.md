# Windows workspace · arm64

[Native desktop capture](https://github.com/stokaro/arcforge/actions/runs/52808983086) at [`6d8f2e01d8`](https://github.com/stokaro/arcforge/commit/6d8f2e01d80a384c053cc86b9bd3b9412776adf0). Windows 11 Enterprise 25H2, build 26200.10251, Arm64. Monitor 1024 × 768 at 100%. The original whole window includes DWM chrome. No image processing was applied.

| Scene | Pixels | DPI |
| --- | --- | --- |
| [sample-test](sample-test.png) | 1010 × 709 | 96 |
| [light-preview](light-preview.png) | 946 × 679 | 96 |

For `sample-test`, create a second ZIP with the same basename, member and 31 UTF-8 bytes including CRLF as the installer test. Open it in a fresh portable profile, then run Test with Ctrl+T. This is a separate keyboard reproduction, not evidence of Explorer invoking the installed verb.

Use the workflow at the pinned revision with a new profile and an interactive desktop. It sets up the display driver and the environment before running the following commands.

```powershell
$env:TARGET = 'aarch64-pc-windows-msvc'
cargo build --locked --target $env:TARGET -p arcforge --features native-capture
./scripts/run_windows_native_desktop.ps1 -Check FieldNotes -Output "$env:RUNNER_TEMP/evidence/field-notes"
```

The driver generates Field notes.zip. Light and dark use independent portable homes. Open the root, run Ctrl+T for the light test, expand Illustrations and select Alpine lake.png for Preview. Shift+Down twice selects the three adjacent images. Extract prepares the output plan. The data, image, installed Shell icons and user locations are specific to this fixture and desktop.

* Debug executable SHA-256 `417eca7e6a29e25dff4766d9b9818dbfe935f63128b02c620980ff6c84871a65`
* Field notes.zip SHA-256 `f2a46999fbf5351426a037c0028add051ad8c3032a79a92022b0bde0e511a7ad`

The visual checks cover only these states. Use the linked run for the separate workflow outcomes.
