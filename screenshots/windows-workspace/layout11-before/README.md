# Windows regression examples at 32a5f55

These are earlier frames from [the native gallery](https://github.com/stokaro/arcforge/actions/runs/52813734534) and [the desktop run](https://github.com/stokaro/arcforge/actions/runs/52813715867), on Windows Server 2025 x64 build 26100.34034 with the light theme, 96 DPI, debug builds. The gallery reached the compact toolbar and stopped later, waiting for the archive comment editor. In the keyboard run the file tree did not show the selected pin. UI Automation also saw a one-level RGB difference in a bottom row. The 175% text run checked the previous search position. These captures record the conditions before the changes in 688ec0a. They are separate from the successful live display-scale replay.

![Guide.txt in a 902 × 641 window](61-compact-toolbar-native-window.png)

![The short text before the C05 revision](02-keyboard-browse.png)

![175% text with a clipped path and Search in the caption](large-text.png)

![After adding a pin, the tree does not show its selected root](failure.png)
