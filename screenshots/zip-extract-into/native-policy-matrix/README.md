# Extraction scopes, conflicts, and metadata on native desktops

Each desktop passed the same nine cases. **Extract All** and **Extract
Selected** wrote into the archive's folder or another existing destination.
The replays exercised the Ask, Replace, Replace if newer, Keep both, and
Skip file policies, and the Merge, Ask, Keep both, and Skip folder
policies. Cancel closed the first review before writing. When a folder
needed a decision, Merge led to a second review with independent file choices.

| Desktop at 1× in light appearance | Conflict review | Metadata review | Replay |
| --- | --- | --- | --- |
| Windows Server 2025 x64, build 26100.33828 | [Dialog](windows-x64/01-conflict-review.png) | [Dialog](windows-x64/02-metadata-review.png) | [JSON](windows-x64/replay.json) |
| Windows 11 ARM64, build 26200.9974 | [Dialog](windows-arm64/01-conflict-review.png) | [Dialog](windows-arm64/02-metadata-review.png) | [JSON](windows-arm64/replay.json) |
| GNOME Shell 46 Wayland, Ubuntu 24.04.5 x64 | [Desktop](gnome/01-conflict-review.png) | [Desktop](gnome/02-metadata-review.png) | [JSON](gnome/replay.json) · [Versions](gnome/versions.txt) |
| Plasma 6.6.7 Wayland, Ubuntu 26.04.1 x64 | [Desktop](plasma/01-conflict-review.png) | [Desktop](plasma/02-metadata-review.png) | [JSON](plasma/replay.json) · [Versions](plasma/versions.txt) |

The Windows frames contain the owned dialog and its native title bar. The
Wayland frames contain the compositor desktop and ArcForge window. The
conflict frames show Keep both for `Reports/Newer.txt` and Replace for
`Reports/Older.txt`, after an explicit Merge of their parent directory.

The verifier checked the exact destination paths and bytes, including the
preexisting files each policy had to preserve. It checked the source ZIP
before and after extraction and verified that Done returned keyboard focus
to the archive. The metadata review restored the two declared modification
times everywhere and the `0640` file modes on Linux. The Windows review
identified the archive's POSIX mode as unsupported. The separate
[late-cancellation replay](../../late-extraction-cancellation/README.md)
covers the output retained by Stop after writing has begun.

## Reproduce

The [native workflow](https://github.com/stokaro/arcforge/actions/runs/49464320948)
built ArcForge with normal desktop features at `98bd2afab7d082d4465677510ba2c6dc74e22dd9`.
That tree differs from the draft's app sources only in the feature-gated
developer capture checkpoint used by the separate late-cancellation replay.
This workflow leaves that feature disabled. Its
[driver and build commands](https://github.com/stokaro/arcforge/blob/98bd2afab7d082d4465677510ba2c6dc74e22dd9/.github/workflows/probe-p2-690-extraction-choices.yml)
exercise native pointer and keyboard input. The
[fixture and filesystem verifier](https://github.com/stokaro/arcforge/blob/98bd2afab7d082d4465677510ba2c6dc74e22dd9/scripts/verify_extraction_choices.py)
create the ZIP and both older and newer destination files and check the written
outputs separately from the UI.

This completes the extraction-policy row of [#690](https://github.com/stokaro/arcforge/issues/690).
Plasma alert styling is tracked in [#210](https://github.com/stokaro/arcforge/issues/210).
