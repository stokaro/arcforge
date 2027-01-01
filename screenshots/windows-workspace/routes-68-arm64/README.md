# Command routes and Activity on Windows 11 ARM64

[Workflow steps](https://github.com/stokaro/arcforge/actions/runs/53174667425) · [application and route script](https://github.com/stokaro/arcforge/blob/f70274b2430b87d08aa000b4cbb99f30ae7c1fd2/scripts/check_windows_workspace_routes.ps1) · [Activity script](https://github.com/stokaro/arcforge/blob/4298111b8d0cf8ad362cb311ad5608396272d864/scripts/check_windows_waiting_job.ps1) · [hashes](SHA256SUMS)

Windows 11 Enterprise ARM64 build 26200.10251, native debug application with the test Mesa driver, 1600 × 1200, 96 DPI, light, two isolated Win32 desktops. All captures include the actual window or dialog. Both of these steps passed. The additional gallery step was launched in the observer worktree and refused to capture from a dirty tree, so the overall workflow failed.

## Command reachability

[44 measurements](routes/routes.json) cover Command catalog.zip and Field notes.zip. With both hidden and customized toolbars, typing unzip in Find a Command led to Extract all. Escape canceled before writing. At 175% text, field height increased from 31 to 45 pixels. Row height increased from 31 to 42. The title search, commands and first row remained separated. The runner restored text settings.

The replay selected all 12 Settings pages. It extracted a single Guide.txt from results and verified its contents. It visited List, Flat List, Columns, Icons and Outline. Columns opened at the root, hiding the previous photo. The observer reentered Illustrations and selected Alpine lake.png before opening the detached viewer. It changed photos in full screen, used Escape to return to the viewer, then Escape to return to the archive. The selected adjacent thumbnails and the input hash were checked.

## Background operation

[Activity and file verification](job/check.json) cover Projects.zip with 45,000 items and Other.zip. The late conflict remained attached to Projects.zip after changing documents. There were only two original files at the decision. There were 38,416 paths before Stop and 38,673 after. The verifier accounted for both originals, 38,670 complete new files and the one zero-byte partial named in Activity. The partial was Note-38671.txt. No unexpected bytes or missing files were reported. The report represents cancellation during a write.

![routes/hidden-open](routes/hidden-open.png)

![routes/hidden-synonym](routes/hidden-synonym.png)

![routes/hidden-review](routes/hidden-review.png)

![routes/custom-open](routes/custom-open.png)

![routes/custom-synonym](routes/custom-synonym.png)

![routes/custom-review](routes/custom-review.png)

![routes/large-text](routes/large-text.png)

![routes/large-filtered](routes/large-filtered.png)

![routes/results-settings-search](routes/results-settings-search.png)

![routes/results-settings-general](routes/results-settings-general.png)

![routes/results-settings-toolbar](routes/results-settings-toolbar.png)

![routes/results-settings-columns](routes/results-settings-columns.png)

![routes/results-settings-extracting](routes/results-settings-extracting.png)

![routes/results-settings-creating-and-saving](routes/results-settings-creating-and-saving.png)

![routes/results-settings-opening-files](routes/results-settings-opening-files.png)

![routes/results-settings-formats](routes/results-settings-formats.png)

![routes/results-settings-places](routes/results-settings-places.png)

![routes/results-settings-filters](routes/results-settings-filters.png)

![routes/results-settings-presets](routes/results-settings-presets.png)

![routes/results-settings-passwords](routes/results-settings-passwords.png)

![routes/results-settings-advanced](routes/results-settings-advanced.png)

![routes/results-text](routes/results-text.png)

![routes/results-empty](routes/results-empty.png)

![routes/results-one](routes/results-one.png)

![routes/results-review](routes/results-review.png)

![routes/results-short](routes/results-short.png)

![routes/results-complete](routes/results-complete.png)

![routes/views-help](routes/views-help.png)

![routes/views-diagnostics](routes/views-diagnostics.png)

![routes/views-setup](routes/views-setup.png)

![routes/views-menu](routes/views-menu.png)

![routes/views-sort-by](routes/views-sort-by.png)

![routes/views-visible-columns](routes/views-visible-columns.png)

![routes/views-context](routes/views-context.png)

![routes/views-list](routes/views-list.png)

![routes/views-flat](routes/views-flat.png)

![routes/views-columns](routes/views-columns.png)

![routes/views-inside](routes/views-inside.png)

![routes/views-detached](routes/views-detached.png)

![routes/views-fullscreen](routes/views-fullscreen.png)

![routes/views-icons](routes/views-icons.png)

![routes/views-thumbnails](routes/views-thumbnails.png)

![routes/views-range](routes/views-range.png)

![routes/views-outline](routes/views-outline.png)

![job/01-plan](job/01-plan.png)

![job/02-first](job/02-first.png)

![job/03-background](job/03-background.png)

![job/04-second](job/04-second.png)

![job/05-waiting](job/05-waiting.png)

![job/06-late](job/06-late.png)

![job/07-decided](job/07-decided.png)

![job/08-running](job/08-running.png)

![job/09-terminal](job/09-terminal.png)

![job/10-restored](job/10-restored.png)
