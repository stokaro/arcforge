# Windows workspace · first interactive pass

[Windows type scale run 52390516401](https://github.com/stokaro/arcforge/actions/runs/52390516401) built and drove b7841ac42303ea1746468b109ebe1af3c03f17a8. These are original window captures including the caption. Windows Server 2025 Datacenter x64 24H2 (26100.34034), 1920 × 1080 desktop, standard debug desktop executable with native capture support, isolated portable settings. No design images are used here.

Run the Windows type scale workflow with `live_workspace=true`. [The driver](../../scripts/capture_field_notes.ps1) generates [Field notes.zip](../../scripts/windows_workspace_fixtures.py) in a fresh directory. [Field notes manifest](field-notes.json) records input and binary hashes, dimensions and DPI. Each row is 1102 × 701 physical pixels at 96 DPI.

| Action | Light | Dark |
| --- | --- | --- |
| Open the archive | [Open](light-open.png) | [Open](dark-open.png) |
| Expand Illustrations, select Alpine lake.png while PNG decoding is in progress | [Loading](light-preview.png) | [Loading](dark-preview.png) |
| Extend twice with Shift+Down | [Three selected](light-three.png) | [Three selected](dark-three.png) |
| Click Extract 3 files | [Output preview](light-output.png) | [Output preview](dark-output.png) |
| Expand More options | [Policies](light-options.png) | [Policies](dark-options.png) |

Escape returned to the selection in both themes. The driver checked that First light.png remained selected, that the two candidate output directories were absent and that the input digest was unchanged. This sequence stops before any write.

The list, heading and bottom status stay separate. The Inspector retains its width when controls expand, the footer stays visible and the lower paths scroll. Thin strokes on the toolbar and the low contrast of unavailable controls warrant further review. The highlighted rows retain their accent and legible names. The first light loading capture includes a stray hover label. The preview metadata appears before decoding finishes. Output paths mix Windows and archive separators. These are observations of this revision, not acceptance of these states.

[Scale replay](replay.json) records the separate Live display scale.zip control in the same process across three DPI states, including bounds, selection and native menu checks. Inspect the window and menu at [100%](01-original-100.png) ([File](01-original-100-file-menu.png)), [150%](02-scaled-150.png) ([File](02-scaled-150-file-menu.png)) and [100% again](03-restored-100.png) ([File](03-restored-100-file-menu.png)). This server run does not cover client editions, ARM64 or a screen reader.

## Settings return regression

[Run 52393818394](https://github.com/stokaro/arcforge/actions/runs/52393818394) exercised 97961e4a3275b77e9c0c0097bd0f6d46e51c3b17 on the same x64 Server image, light appearance, 96 DPI, 1102 × 701 including the caption. See [manifest and error](settings/field-notes.json). The driver now waits for image decoding. The [verified PNG preview](settings/light-preview.png) sits above the Inspector properties. The [three outputs](settings/light-output.png) use Windows separators. The [cancelled draft](settings/light-cancel.png) leaves the selection. Ctrl+, opens the [searchable Settings page](settings/light-settings.png) in place. Its search focus ring, page names and General controls are visible.

This run **failed on Escape**. The first implementation read the viewport while holding the egui context write lock during page cleanup. No dark write or DPI replay completed in this run.

## Caption menus and New archive

[Run 52393827380](https://github.com/stokaro/arcforge/actions/runs/52393827380) tested the merge tree fdef4c68a97b57162b7e9130d01ac4e11bdbb00c for 97961e4. Both probes record the same EXE SHA-256. Windows Server 2025 x64 26100.34034, debug desktop, light.

- [Menu replay](menus/replay.json) started at 640 × 520 logical pixels. Reveal the headings with F10, click File and switch menus by pointer at [96 DPI](menus/edit-primary.png), [144 DPI](menus/edit-second.png), near the work area edge and [back at 96](menus/edit-back.png). The script checks the native popup contents and clipping at the edge as well. The popup sits under the active group, with commands and shortcuts aligned across the two scales.
- [Narrator speech and focus](menus/narrator.json) on the 1024 × 768 desktop. Open New archive with Field notes.txt. [Short](menus/short.png) shows the focused prefilled name. Tab to More options and press Space for [full](menus/full.png). The name and options fit the native forms. Speech recap includes the name and both button states. No extraction speech is inferred.

Use the Windows title menus and short forms workflow, including the interactive NarratorReading and CaptionMenus steps. It uses disposable inputs and the system narrator.

## Successful write, Settings return and keyboard search

[Run 52395000059](https://github.com/stokaro/arcforge/actions/runs/52395000059) built and drove 25b42686b1fe8688496b5cb67b6feec7f1d0592d, debug desktop, Windows Server 2025 x64 24H2 26100.34034, 1920 × 1080. The [Field notes manifest](verified/field-notes.json) contains the original input, EXE and three verified file hashes. Each theme uses its own empty parent. Frames include native chrome, 1102 × 701 at 96 DPI, together with the owned popups when visible.

| Steps in the running product | Light | Dark |
| --- | --- | --- |
| Open Field notes.zip | [Archive](verified/light-open.png) | [Archive](verified/dark-open.png) |
| Expand Illustrations, select Alpine lake.png and wait for verification | [Preview](verified/light-preview.png) | [Preview](verified/dark-preview.png) |
| Shift+Down twice | [Three selected](verified/light-three.png) | [Three selected](verified/dark-three.png) |
| Click Extract 3 files | [Paths](verified/light-output.png) | [Paths](verified/dark-output.png) |
| Expand More options | [Options](verified/light-options.png) | [Options](verified/dark-options.png) |
| Escape, verify selection and no writes | [Cancel](verified/light-cancel.png) | [Cancel](verified/dark-cancel.png) |

**Dark.** Open the plan again and press Extract. [The native completion report](verified/dark-complete.png) shows 3 of 3, 7.6 MiB, one directory and unchanged source. The driver enumerated the actual folder and hashed each file and its ZIP member independently. The native report uses the OS dialog theme over the dark workspace.

**Light.** Ctrl+, opens [Settings](verified/light-settings.png). Escape returns to the three selected files. Ctrl+F and `.png` show [four image hits and the enclosing folder](verified/light-search.png). Alt+F opens [File](verified/light-menu.png). Escape returns focus to the intact query. The active menu shortens the caption, leaving the query and the real system buttons visible. The archive overview could explain a multiple selection more clearly.

**Live scale control.** The same run used the separate Live display scale.zip input. [Replay data](verified/replay.json) includes dimensions, control bounds and menu observations at [100%](verified/01-original-100.png), [150%](verified/02-scaled-150.png) and [100% restored](verified/03-restored-100.png). The corresponding File captures are [initial](verified/01-original-100-file-menu.png), [scaled](verified/02-scaled-150-file-menu.png) and [restored](verified/03-restored-100-file-menu.png).
