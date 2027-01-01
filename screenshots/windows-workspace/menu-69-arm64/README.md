# View height and editor focus on Windows 11 Enterprise ARM64

[Run](https://github.com/stokaro/arcforge/actions/runs/53177263854) · [application](https://github.com/stokaro/arcforge/commit/b088c769eb2a1af976d30df479fc434d0d3dccea) · [observer](https://github.com/stokaro/arcforge/blob/d44173d145648452895790dbeb42e9b6ecf64135/scripts/windows-document-commands.ps1) · [UI Automation measurements](measurement.json) · [hashes](SHA256SUMS)

Build 26200.10251, native arm64, 150% display scaling, light, Field notes.zip, debug build with native capture and Mesa. The PNGs preserve the original frame and native popups.

## Passed

The unchanged laptop-height test now passes. View has 24 nonseparator entries and four separators. The conservative estimate is 24 × 32 + 4 × 9 = 804 pixels against the 816 limit at 125%. This is separate from the actual screenshots at 150%. The observer reached Sort by with the arrow keys, opened its submenu and highlighted the enabled Folders first command. Exit full screen remained in View. The test comparing the command list with the documentation passed as well.

After returning to B02 and verifying the outline, the observer opened About with a selected file and returned with Escape. F11, Alt, F10 and View, Maximize and Restore passed. Later, Ctrl+F and notes narrowed the list to Notes.txt. F11 twice kept the original query focused and restored the exact frame bounds.

## Interrupted

After opening About with the typed query still active and pressing Enter on OK, the expected combination of a focused editor and a single result did not return. The last screenshot still shows the query and Notes.txt. This failing step makes the overall workflow red.

![B02](B02.png)

![View-root](View-root.png)

![View-sort](View-sort.png)

![Restored](Restored.png)

![Search-filtered](Search-filtered.png)

![Search-fullscreen](Search-fullscreen.png)

![Search-returned](Search-returned.png)

![About-OK](About-OK.png)

![failure](failure.png)
