# Last visible row when staging the first change

[Server 2025 x64 desktop job](https://github.com/stokaro/arcforge/actions/runs/52541073383/job/162558742316) at bcf7206f3f08f5da6e06613c6587b6768fa5cb93. The verification branch used the same application sources as f076dc3. The light desktop was 1920 × 1080 at 96 DPI. Original native frames and [the focus trail](replay.json) include dimensions and executable identity.

Run [capture_windows_filters_presets.ps1](../../../scripts/capture_windows_filters_presets.ps1) with -CheckWorkspace on a hosted Windows desktop. This uses the filter fixture, a different Field notes.zip containing Plan.txt and Photos/Day 1 through 4. SHA-256 `c0feb1d9f0f25b42aa92716bfc792a748bc9ee71596791f93208b98bc121bf63`.

Use Alt+E to open Select by filter. During typing, the affected list moves between no files and eight files. Load the saved filter, change the rule, restore it, then use Select. Tab to the archive and select Plan.txt at the bottom of the visible list. Use F2, Ctrl+A, Trip.txt and Enter. The test stops because UI Automation cannot find the selected row. Compare [before F2](08-icons-only.png) with [after Enter](failure.png). The Inspector and breadcrumb show Trip.txt. The new pending change bar takes a row of height and the selected name falls below the list.
