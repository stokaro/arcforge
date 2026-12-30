# Reading the native extraction report from Done

The [initial run](https://github.com/stokaro/arcforge/actions/runs/52702580766) and [repeat](https://github.com/stokaro/arcforge/actions/runs/52704204168) showed the same missing automatic announcement on the x64 debug application. [Reading forward](https://github.com/stokaro/arcforge/actions/runs/52707083345) reached the title bar and Close. The ARM64 forward trial did not produce text in a later Speech recap. These runs used the contrast theme on disposable desktops with Mesa.

In the [backward navigation run](https://github.com/stokaro/arcforge/actions/runs/52708616489), start at Done after extracting three photos from Field notes.zip. After Narrator+B and Narrator+Tab, the first Narrator+Left moved to Copy destination. The second read the path, 3 files, 1 directory, 7.6 MiB, 3 of 3 planned entries completed and the unchanged source. The next moved to Extraction complete. [Keyboard observer](https://github.com/stokaro/arcforge/blob/93574bf8824f6fb93306df8e2377dc5ab0129d3a/scripts/check_windows_narrator_reading.ps1) · [PR build](https://github.com/stokaro/arcforge/commit/4ead84f29734118d3c9ff5d80eaaabda13579c5a)

The two platforms use the same production renderer as the PR. These are native framed screenshots from the debug build with native-capture. Each interval starts after the previous cumulative Speech recap. Reading the report did not satisfy the separate check for the automatic status. The ARM64 run passed nine speech checks. The x64 run passed eight. Both produced the same three file hashes and all twelve expected names and payloads when reading the saved ZIP independently.

## Windows 11 Enterprise ARM64

Build 26200.10251, Narrator 10.0.26100.10075, 96 DPI, 1024 × 768. [Speech intervals and hashes](arm64.json)

![Owned report after extracting three files](arm64-result.png)

## Windows Server 2025 x64

Build 26100.34034, Narrator 10.0.26100.34029, 96 DPI, 1024 × 768. [Speech intervals and hashes](x64.json)

![Owned report after extracting three files](x64-result.png)
