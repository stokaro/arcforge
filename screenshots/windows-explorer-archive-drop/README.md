# Copy an archive folder to File Explorer

File Explorer shows the newly copied `Bundle Notes` folder while the source
ZIP remains open in ArcForge behind it.

| Windows | Capture | Native artifact |
| --- | --- | --- |
| Server 2025 x64 (build 26100) | [File Explorer received the folder](01-windows-x64-explorer-copy.png) | [Copy, Escape, and Copy replay](https://github.com/stokaro/arcforge/actions/runs/49032889114/artifacts/16642265471) |
| Windows 11 Enterprise ARM64 (build 26200) | [File Explorer received the folder](02-windows-arm64-explorer-copy.png) | [Copy, Escape, and Copy replay](https://github.com/stokaro/arcforge/actions/runs/49032889114/artifacts/16642006719) |

The images are original 1024 × 768 whole-display captures of light, 1×
GitHub-hosted desktops, including native window chrome. Both show the
third gesture while ArcForge is repainting after the copy. The [native replay at
`3d38def1`](https://github.com/stokaro/arcforge/blob/3d38def1ec2c9732f4cd69efe33b592d599b7232/probe/check-arcforge-explorer.ps1)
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

See the [Finder capture](../macos-finder-archive-drop/README.md) for the
corresponding macOS interaction and [#540](https://github.com/stokaro/arcforge/issues/540)
for Linux and editor delivery.
