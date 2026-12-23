# WinUI in the ArcForge window

The prototype for [#965](https://github.com/stokaro/arcforge/issues/965). The
[report](../../docs/research/winui-hosting.md) has the results. The code is in
`crates/platform-windows/src/windows/winui`, behind the `winui` feature.

| File | Purpose |
| --- | --- |
| `fetch.ps1` | Gets the pinned packages of the Windows App SDK from nuget.org |
| `bindings/` | Makes `winui/bindings.rs` from the metadata; `filter.txt` names what is in use |
| `manifest.ps1` | Names the runtime's classes for the manifest of a program that brings the runtime |
| `needed.ps1` | Finds which files of the runtime ArcForge needs beside itself |
| `check.ps1` | Uses the three surfaces with real keys and clicks, and takes pictures |

[`probe-winui.yml`](../../.github/workflows/probe-winui.yml) runs all of them on
hosted x64 and ARM64 runners. Start it by hand. It downloads about 270 MB from
nuget.org.

To build the feature for a computer with the Windows App Runtime 2.7 or later:

```sh
cargo build --locked -p arcforge --features winui
```

Set `ARCFORGE_WINUI=1` when you start that build. Otherwise it uses the Win32
controls, as the builds without the feature do.
