# Archive plugin prototype

This is research for [#114](https://github.com/stokaro/arcforge/issues/114).
The [report](../../docs/research/plugins.md) has the decision and the limits,
and the [author guide](../../docs/plugin-authors.md) describes a provider. It
is a Cargo workspace of its own. ArcForge does not build, load or ship it.

| Path | What it is |
| --- | --- |
| `src/frame.rs`, `src/message.rs` | The protocol |
| `src/host.rs`, `src/process.rs`, `src/manifest.rs` | The host: checks, limits, processes, what is installed |
| `src/worker.rs`, `src/toy.rs` | The provider's side, and a native reader of a toy format |
| `src/windows/` | Own declarations of the WCX interface, the module worker, the AppContainer and job |
| `wcx-module/` | A WCX module for the same toy format, with switches that make it misbehave |
| `src/bin/plugin-probe/` | Runs a provider against a fixture, and the Windows scenarios |
| `fixtures/`, `results/` | Fixtures, and the recorded Windows run |

The unsafe code is in `src/windows/`, `wcx-module/` and the two Windows
programs. The module is a test object: its switches crash, hang, fill the disk
up to the host's limit and try to read and write files that the probe made.

## Run it

On macOS or Linux:

```sh
cargo test --locked
cargo run --locked --bin plugin-probe -- fixture > fixtures/toy.json
```

For Windows, build on any system with `cargo-xwin`, or natively without it:

```sh
cargo xwin build --locked --release --workspace --target x86_64-pc-windows-msvc
cargo xwin build --locked --release --workspace --target i686-pc-windows-msvc
```

Copy `plugin-probe.exe`, `wcx-worker.exe`, `toy-provider.exe` and
`toy_wcx.dll` of both builds to a disposable Windows machine or container, as
`x64\` and `x86\`. Rename the library to `toy.wcx64` and `toy.wcx`. Then:

```bat
x64\plugin-probe.exe windows x64\wcx-worker.exe x64\toy.wcx64 x86\toy.wcx
x64\plugin-probe.exe windows x86\wcx-worker.exe x86\toy.wcx x64\toy.wcx64
x64\plugin-probe.exe manifest x64\toy-provider.exe > x64\provider.json
x64\plugin-probe.exe conformance x64\provider.json toy.json
```

The probe prints one JSON document. The exit code is 0 if everything passed, 1
if something did not and 2 if it could not run.
