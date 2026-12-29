# Extraction and PDF navigation on Windows 11, emulated x64

[Job and target](https://github.com/stokaro/arcforge/actions/runs/52581828883/job/162700445816) · [driver and fixtures](https://github.com/stokaro/arcforge/blob/04eff7a74bb5e362064c906f044aa412717b5a93/scripts/check_windows_plan_supplement.ps1)

Windows 11 Enterprise 25H2 build 26200.10251, Windows 11 ARM64 hosted image, 1024 × 768. The registry product string still says Windows 10. The image and build identify Windows 11. x64 executable under emulation on ARM64. This is not a native x64 desktop. Full debug build 0.4.0-dev with native-capture at 96 DPI, revision 04eff7a with the same Rust sources and lockfile as bb6cfe2.

Select the sole empty folder and toggle Skip empty folders twice. Check the no-output explanation and disabled final action in the middle. In separate fixtures invalidate a wrapper name, invalidate the selected scope and restore it explicitly, review a conflict with the source archive, and use the PDF preview page keys in both directions. Each case records the path or text exposed to UI Automation and the unchanged original archive. On the small display the driver scrolls the options into view again after the warning changes the layout.

| Observation | Original Windows frames in order |
| --- | --- |
| [empty](empty.json) | [empty-start](empty-start.png) · [empty-before](empty-before.png) · [empty-excluded](empty-excluded.png) · [empty-restored](empty-restored.png) |
| [pages](pages.json) | [pages-start](pages-start.png) · [pages-preview](pages-preview.png) · [pages-first](pages-first.png) · [pages-second](pages-second.png) · [pages-back](pages-back.png) · [pages-return](pages-return.png) |
| [scope](scope.json) | [scope-start](scope-start.png) · [scope-before](scope-before.png) · [scope-lost](scope-lost.png) · [scope-reselected](scope-reselected.png) · [scope-restored](scope-restored.png) |
| [source](source.json) | [source-start](source-start.png) · [source-plan](source-plan.png) · [source-review](source-review.png) · [source-options](source-options.png) · [source-return](source-return.png) |
| [wrapper](wrapper.json) | [wrapper-start](wrapper-start.png) · [wrapper-invalid](wrapper-invalid.png) · [wrapper-valid](wrapper-valid.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
