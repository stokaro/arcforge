# Live display scale and command routes on Windows 11 Enterprise ARM64

[Run](https://github.com/stokaro/arcforge/actions/runs/53172263691) · [Application](https://github.com/stokaro/arcforge/commit/f70274b2430b87d08aa000b4cbb99f30ae7c1fd2) · [Scale observer](https://github.com/stokaro/arcforge/blob/20fc583583c3c0590841edc0635c1977678e08e3/scripts/check_windows_workspace_scale.ps1) · [Menu and text observer](https://github.com/stokaro/arcforge/blob/f70274b2430b87d08aa000b4cbb99f30ae7c1fd2/scripts/check_windows_workspace_routes.ps1) · [File hashes](SHA256SUMS)

Build 26200.10251, native arm64, debug application with the native capture feature, test Mesa driver, default application zoom. The light desktop used the supported 1600 × 1200 display mode. See the [display report](display-mode.json) and [Windows Settings at 200%](06-200-scale.json). All PNGs here are original captures with native frames.

## Same document

[Window measurements and commands](replay.json) cover one running Live display scale.zip window. At each step the observer checked monitor bounds, visible and enabled Open, Extract all and View controls, and the File, Edit and View keyboard menus. Windows handled Maximize and Restore at 100%, 150% and 200%. Each step returned native hit codes 8, 9 and 20 before each click. Narrow and contrast used 96 DPI. Both the display mode and the contrast setting were restored.

| Step | DPI | Frame pixels |
| --- | ---: | ---: |
| [01-original-100](01-original-100.png) | 96 | 1530 × 1101 |
| [02-scaled-150](02-scaled-150.png) | 144 | 1580 × 1117 |
| [03-restored-100](03-restored-100.png) | 96 | 1530 × 1101 |
| [04-scaled-125](04-scaled-125.png) | 120 | 1582 × 1130 |
| [05-restored-100](05-restored-100.png) | 96 | 1530 × 1101 |
| [06-scaled-200](06-scaled-200.png) | 192 | 1576 × 1091 |
| [06-returned-100](06-returned-100.png) | 96 | 1530 × 1101 |
| [06-narrow](06-narrow.png) | 96 | 706 × 563 |
| [07-contrast](07-contrast.png) | 96 | 720 × 570 |

The application staged a rename, undid it, redid it, undid it again and saved a different rename. I separately read the downloaded ZIPs. [The source](replay.json) contained only Guide.txt and the saved copy only Notes.txt. Both streams were exactly the expected 46 bytes.

## Separate route suite interrupted by Windows Terminal

[The route report](routes.json) covers 34 frames of Command catalog.zip and Field notes.zip. I checked every recorded image size. The selected frames below show hidden and customized toolbars, command search and extraction review, increased text size, zero and one search result, extraction and the interrupted selection. The replay visited 12 Settings pages. It stopped before completing the five list layouts. The desktop image shows the Windows Subsystem for Linux update prompt occupying the foreground. The route suite failed. The earlier scale step had already returned successfully. With text at 175%, the search, toolbar and first row remained separated. The recorded Guide.txt digest matched the expected contents. The system text setting returned to its original value.

![01-original-100](01-original-100.png)

![02-scaled-150](02-scaled-150.png)

![03-restored-100](03-restored-100.png)

![04-scaled-125](04-scaled-125.png)

![05-restored-100](05-restored-100.png)

![06-scaled-200](06-scaled-200.png)

![06-returned-100](06-returned-100.png)

![06-narrow](06-narrow.png)

![07-contrast](07-contrast.png)

![06-scaled-200-maximize](06-scaled-200-maximize.png)

![06-scaled-200-restore](06-scaled-200-restore.png)

![06-scaled-200-file-menu](06-scaled-200-file-menu.png)

![08-pending](08-pending.png)

![09-undone](09-undone.png)

![11-saved](11-saved.png)

![hidden-open](hidden-open.png)

![hidden-synonym](hidden-synonym.png)

![hidden-review](hidden-review.png)

![custom-open](custom-open.png)

![custom-synonym](custom-synonym.png)

![custom-review](custom-review.png)

![large-text](large-text.png)

![large-filtered](large-filtered.png)

![results-empty](results-empty.png)

![results-one](results-one.png)

![results-review](results-review.png)

![results-complete](results-complete.png)

![views-failure](views-failure.png)
