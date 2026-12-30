# Choosing a visit in the Windows history menu

[Keyboard replay](https://github.com/stokaro/arcforge/actions/runs/52648489639) on Windows 11 Enterprise ARM64, build 26200.10251, 96 DPI, 1024 × 768 desktop. [Product](https://github.com/stokaro/arcforge/commit/b047ac1b0f992dd120cf4b50d6f55cba50b5ab03) with the [capture driver](https://github.com/stokaro/arcforge/blob/b047ac1b0f992dd120cf4b50d6f55cba50b5ab03/scripts/check_windows_keyboard_workflow.ps1). The full edition used the native-capture debug build with the light theme, a 922 × 611 window including its native frame and the CI Mesa driver. The ARM64 runner’s legacy ProductName field uses Windows 10 even on Windows 11 build 26200. No Windows 10 desktop was involved.

In the generated Files pane.zip, Enter and Alt+Left showed Folder/Inside.txt. Alt+Up and Alt+Right showed Folder and From Files.txt. Focus Back and press Shift+F10. Escape kept the root. Choosing the earlier root kept both later visits in Forward. Selecting Folder in Forward showed Inside.txt. Alt+Right returned to the later root.

Ctrl+F filtered the archive to From Files.txt. Ctrl+Shift+F filtered the disk tree to Inner and its ancestors. UI Automation read each query after focus returned. Clearing the disk query restored the expanded tree while the archive still showed just one file. Clearing the archive query restored both rows. The input ZIP kept its SHA-256. [Observed rows, keys, product identity and dimensions](observations.json).

The PNGs are the original captures of the window and its native frame, including overlapping popups. No highlighting, compositing or scaling was applied.

![history enter](13-history-enter.png)

![history alt up](13-history-alt-up.png)

![history alt left](13-history-alt-left.png)

![history alt right](13-history-alt-right.png)

![files query](13-files-query.png)

![archive query](13-archive-query.png)

![files restored](13-files-restored.png)

![both restored](13-both-restored.png)

![visits Back](13-visits-Back.png)

![visits first root](13-visits-first-root.png)

![visits Forward](13-visits-Forward.png)

![visits folder](13-visits-folder.png)
