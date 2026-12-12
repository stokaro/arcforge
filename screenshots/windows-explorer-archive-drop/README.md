# Copy an archive folder to File Explorer

File Explorer shows the newly copied `Bundle Notes` folder while the source
ZIP remains open in ArcForge behind it.

| Windows | Capture | Native artifact |
| --- | --- | --- |
| Server 2025 x64 (build 26100) | [File Explorer received the folder](01-windows-x64-explorer-copy.png) | [Copy, Escape, and Copy replay](https://github.com/stokaro/arcforge/actions/runs/49031568625/artifacts/16641815104) |

The image is an original 1024 × 768 whole-display capture of a light, 1×
GitHub-hosted desktop, including native window chrome. It shows the third
gesture while ArcForge is repainting after the copy. The [native replay at
`aa0c36f5`](https://github.com/stokaro/arcforge/blob/aa0c36f52fa09644c236588ebfe3d6ab67bad6b9/probe/check-arcforge-explorer.ps1)
built a synthetic ZIP with `Bundle Notes/Sub/Guide.txt` and an empty
`Bundle Notes/Empty` directory. It wrote a known `Zone.Identifier` stream on
the ZIP, then opened it in the debug ArcForge executable with
`native-capture` enabled.

1. Hold the selected folder over File Explorer. Check that the destination
   and private staging remain empty. Release and check the nested bytes,
   empty directory, and exact download mark on the copied file.
2. Drag again, press Escape, and check that no destination file or private
   staging remains.
3. Repeat Copy in the same windows. Compare the ZIP and its download mark
   before and after each gesture.

The Windows ARM64 job in this run compiled the adapter and ran its unit
tests. The hosted Start menu covered the source row before the gesture.
The capture covers Windows x64. See the [Finder
capture](../macos-finder-archive-drop/README.md) for the corresponding
macOS interaction and [#540](https://github.com/stokaro/arcforge/issues/540)
for Linux and editor delivery.
