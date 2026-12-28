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
