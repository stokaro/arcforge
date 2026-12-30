# Replaying Field notes on both Windows hosts

[Build b96fae2](https://github.com/stokaro/arcforge/commit/b96fae20cfb3e16e4d37351e6cd6a4c7681173cf) · [Run 52845102188](https://github.com/stokaro/arcforge/actions/runs/52845102188) · [Host builds, output digests and raw timings](observations.json) · [SHA-256](SHA256SUMS)

These native desktop captures use the debug applications on Windows 11 ARM64 and Server 2025 x64. The replay produced 57 and 58 Field notes frames respectively. This selection includes the additional output limit check on the taller x64 display. The x64 keyboard replay passed 25 steps. The driver read the effective limits, changed the scale of the live session and restored it twice. The measured DPI sequence was 96, 144, 96, 120 and 96.

Both hosts used the same ZIP. All three extracted image digests match on both routes on both hosts. Reopening the edit yielded the same 12 member names and digests, including Illustrations/Braies.png. The saved ZIPs also match byte for byte with SHA-256 `757C54B644EBB31D40FA5AFBF9A4FF0C516C6FE8EB24A585594B4C210DFB7107`.

The paired 100,000-entry run measured 3,985 ms on the default branch and 3,372 ms on the PR for the first row. Down and up scrolling measured 175 and 249 ms on the default branch and 179 and 395 ms on the PR. These are individual timings on one host.

[arm64-dark-output](arm64-dark-output.png)

[arm64-conflicts-complete](arm64-conflicts-complete.png)

[arm64-light-preview](arm64-light-preview.png)

[arm64-light-output](arm64-light-output.png)

[arm64-filter-applied](arm64-filter-applied.png)

[arm64-projects-done](arm64-projects-done.png)

[arm64-image-Info](arm64-image-Info.png)

[arm64-image-reopened](arm64-image-reopened.png)

[arm64-nested-undo](arm64-nested-undo.png)

[x64-dark-output](x64-dark-output.png)

[x64-conflicts-complete](x64-conflicts-complete.png)

[x64-light-preview](x64-light-preview.png)

[x64-light-output](x64-light-output.png)

[x64-filter-applied](x64-filter-applied.png)

[x64-projects-limits](x64-projects-limits.png)

[x64-projects-done](x64-projects-done.png)

[x64-image-Info](x64-image-Info.png)

[x64-image-reopened](x64-image-reopened.png)

[x64-nested-undo](x64-nested-undo.png)

[dpi-01-original-100](dpi-01-original-100.png)

[dpi-02-scaled-150](dpi-02-scaled-150.png)

[dpi-03-restored-100](dpi-03-restored-100.png)

[dpi-04-scaled-125](dpi-04-scaled-125.png)

[dpi-05-restored-100](dpi-05-restored-100.png)

[commands-large-text](commands-large-text.png)

[commands-results-text](commands-results-text.png)
