# Windows 11 ARM64 file type selection

The [native installer probe](https://github.com/stokaro/arcforge/actions/runs/53290020138/job/165032125840)
ran [b8ae087f](https://github.com/stokaro/arcforge/tree/b8ae087f81a5f85db2c65adde92fd69e56d256bf).
Its first setup installed the real debug app and the preview DLL from
the same product sources as [the shortcut replay](../README.md).
The job built ArcForge, afc, both extraction programs and the installer
using Cargo and WiX. No mock application or saved user choice was used.

Select Desktop only, then **Install** and **Choose file types…**. Wait for
Settings to display the registered ArcForge page. PrintWindow with
PW_RENDERFULLCONTENT captured the Settings window directly, with native
chrome, 816 × 641, light theme, 100%. The system's first-login privacy prompt
had covered an earlier screen capture. The .7z row still shows Explorer.
The next three rows offer a choice. The native shell queries matched
[all 84 earlier observations](defaults.json) byte for byte before JSON line
ending conversion.

![Windows 11 ARM64, Apps → Default apps → ArcForge](windows-defaults.png)

The initial installation, settings capture, shell queries, upgrade and
uninstall passed. A separate lifecycle replay later in this job passed
paths with mixed delimiters to msiexec and failed with 1619. The corrected
[replay](https://github.com/stokaro/arcforge/actions/runs/53291662671)
uses Join-Path for all MSI paths.
