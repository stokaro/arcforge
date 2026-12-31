# Menus, windows and keyboard navigation on Windows 11 Enterprise ARM64

[Run and artifacts](https://github.com/stokaro/arcforge/actions/runs/52882430615) · [packaged revision](https://github.com/stokaro/arcforge/commit/7ed088d790a2d4078b2974ec72a055d859a49896) · [observer](https://github.com/stokaro/arcforge/tree/10559262f2742882048dd53210ea319b3643b8f1/scripts) · [input, build, window and keyboard records](observations.json)

Build 26200.10251. These unchanged PNG files come from two separate replays of the same full release executable on a 1024 × 768 isolated desktop with the CI Mesa driver. The keyboard replay reported 96 DPI. The ZIP hash comes from the sidecar checked against the download before launch. The application hash in each report identifies the executable after unpacking.

The multi-window and keyboard checks below completed. The separate Narrator step in the same job failed when the Speech recap control returned no text after two reads at the partial conflict screen. These captures provide no evidence for that speech checkpoint.

The 19 window steps include independent North and South archive states, reopening through a hard link, the save prompt on a minimized dirty window, restoration on a second launch and the close of a third archive. Undo and close North, check South, use the native menu bar and cancel the expanded extraction form without writing.

The 25 keyboard steps start with Desktop smoke.zip and end with Files pane.zip. The Files search for “inner” and the archive search for “from” retained distinct values when focus moved. Clearing the filters restored the expanded tree. Enter, Alt+Up, Alt+Left and Alt+Right alternated between the folder and the root. Escape preserved the row list. The Back and Forward menus offered both visits, and choosing Folder from Forward exposed Inside.txt. The trace records the popup labels separately because a window capture can exclude the popup.

![01 first document staged](01-first-document-staged.png)

![02 second document filtered](02-second-document-filtered.png)

![03b minimized close question](03b-minimized-close-question.png)

![03 second document after closing first](03-second-document-after-closing-first.png)

![07 extract options](07-extract-options.png)

![13 archive query](13-archive-query.png)

![13 files query](13-files-query.png)

![13 files restored](13-files-restored.png)

![13 both restored](13-both-restored.png)

![13 visits Back](13-visits-Back.png)

![13 visits first root](13-visits-first-root.png)

![13 visits Forward](13-visits-Forward.png)

![13 visits folder](13-visits-folder.png)
