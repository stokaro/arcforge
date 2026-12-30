# Windows workspace · x64

[Native desktop capture](https://github.com/stokaro/arcforge/actions/runs/52806736871) at [`67c83eb34e`](https://github.com/stokaro/arcforge/commit/67c83eb34e2c6ec13fb8eafc57a2bf697691dea2). Windows Server 2025 Datacenter 24H2, build 26100.34034, X64. Monitor 1024 × 768 at 100%. The original whole window includes DWM chrome. No image processing was applied.

| Scene | Pixels | DPI |
| --- | --- | --- |
| [light-open](light-open.png) | 946 × 679 | 96 |
| [light-test](light-test.png) | 946 × 679 | 96 |

Use the workflow at the pinned revision with a new profile and an interactive desktop. It sets up the display driver and the environment before running the following commands.

```powershell
$env:TARGET = 'x86_64-pc-windows-msvc'
cargo build --locked --target $env:TARGET -p arcforge --features native-capture
./scripts/run_windows_native_desktop.ps1 -Check FieldNotes -Output "$env:RUNNER_TEMP/evidence/field-notes"
```

The driver generates Field notes.zip. Light and dark use independent portable homes. Open the root, run Ctrl+T for the light test, expand Illustrations and select Alpine lake.png for Preview. Shift+Down twice selects the three adjacent images. Extract prepares the output plan. The data, image, installed Shell icons and user locations are specific to this fixture and desktop.

* Debug executable SHA-256 `25f8b5da8e6f0b382b7bb8ae355c4a980c60f424689983cafa09f85b21077cdd`
* Field notes.zip SHA-256 `f2a46999fbf5351426a037c0028add051ad8c3032a79a92022b0bde0e511a7ad`

This is an intermediate layout study. The small desktop drops Modified, the search glyph reaches the field border and the Inspector keys are centered.
