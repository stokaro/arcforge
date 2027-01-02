# Shortcut choices and Windows defaults

[Native installer replay](https://github.com/stokaro/arcforge/actions/runs/53285916213/job/165019237371) at
[06966a7e](https://github.com/stokaro/arcforge/tree/06966a7e6703e2950920e891f8bf4bdb4b45b7b0) on
Windows Server 2025 x64, default light theme, 1024 × 768, 100%.
The disposable runner builds the shipping WiX source with an inert test EXE that records its argument.
It opens the two packages with msiexec at full UI level and captures native dialog frames with PrintWindow.
These frames demonstrate the installer, not Explorer registration or the Settings destination.

| Fresh install, 0.4.0 | Upgrade to 0.4.1 |
| --- | --- |
| ![Initial choice](install.png) | ![Restored choice](upgrade.png) |

Both windows are 412 × 235 pixels. After cancelling once, uncheck Start menu, check Desktop and install.
Only the desktop link appears. On upgrade the previous choice is already selected. Uninstall removes the link.

![Choose file types or close](install-complete.png)

The 412 × 186 pixel finish page offers the file type choice on first install.
Selecting it passes the single fixed argument `--choose-file-types` to the installed EXE.
The upgrade has only Close. No Windows dialog applies to macOS or Linux.
