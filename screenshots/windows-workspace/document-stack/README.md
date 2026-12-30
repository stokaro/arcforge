# Multiple archive windows and main-thread stack use

[Initial job](https://github.com/stokaro/arcforge/actions/runs/52644369954/job/162914556344) · [all-feature comparison](https://github.com/stokaro/arcforge/actions/runs/52657733717) · [reports, sizes and dimensions](observations.json)

Windows Server 2025 x64 build 26100.34034, full edition, 1024 × 768 isolated desktops, light theme, original window frames and owned dialogs. The driver records the screen and capture dimensions but omits scale. The five before frames cover the completed steps prior to the failure. There was no West window to capture in that run. The ten after frames come from the first boxed run.

1. Stage a rename in North archive.zip, filter South archive.zip, raise North again through a hard link, then cancel both close questions. Restore South from a second launch.
2. Minimize the two windows. Open West archive.zip from another process. Close the clean window while keeping the staged change in North. Continue through the menu and extraction controls in South.
3. At 1b06ef2, merge 815dd1d, the main thread reported stack overflow before West appeared. In the [comparison with all features](https://github.com/stokaro/arcforge/blob/7f90562e52c555878dcb6ffc91014e9eb15dbdc6/.github/workflows/windows-type-scale.yml) each variant completed all 19 steps twice. The earlier [capture-feature-only test](https://github.com/stokaro/arcforge/actions/runs/52656086902) also passed twice on each layout.

A separate test binary measured the size of the child window map value after each replay. It went from 30,640 to 72 bytes. The desktop application itself occupied 30,576 bytes on both builds. The map now moves a box pointer alongside the window metadata. No thread stack setting changed. These measurements cover the size of a Rust value. They do not measure peak stack usage or prove the intermittent overflow cannot recur.

![before 01 first document staged](before-01-first-document-staged.png)

![before 02 second document filtered](before-02-second-document-filtered.png)

![before 02b raised by second launch](before-02b-raised-by-second-launch.png)

![before 03a owned close question](before-03a-owned-close-question.png)

![before 03b minimized close question](before-03b-minimized-close-question.png)

![after 01 first document staged](after-01-first-document-staged.png)

![after 02 second document filtered](after-02-second-document-filtered.png)

![after 02b raised by second launch](after-02b-raised-by-second-launch.png)

![after 03 second document after closing first](after-03-second-document-after-closing-first.png)

![after 03a owned close question](after-03a-owned-close-question.png)

![after 03b minimized close question](after-03b-minimized-close-question.png)

![after 04 edit hover](after-04-edit-hover.png)

![after 05 edit by key](after-05-edit-by-key.png)

![after 06 extract](after-06-extract.png)

![after 07 extract options](after-07-extract-options.png)
