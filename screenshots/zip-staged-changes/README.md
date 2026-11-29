# Staged-change markers and Only Staged Changes

Rows that the next save changes carry a small marker at the icon (#161): an
orange arrow for a moved item, a green plus for a copy or a new folder. View >
Only Staged Changes then hides every other row and keeps the folders above the
changed ones; the bar above the list says so and offers Show All.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| The moved README with its arrow marker | [PNG](macos-26-aarch64-apple-darwin/01-moved-entry-marked.png) | [PNG](x86_64-pc-windows-msvc/01-moved-entry-marked.png) | [PNG](x86_64-unknown-linux-gnu/01-moved-entry-marked.png) |
| Only Staged Changes with the move, the copy and the new folder | [PNG](macos-26-aarch64-apple-darwin/02-only-staged-changes.png) | [PNG](x86_64-pc-windows-msvc/02-only-staged-changes.png) | [PNG](x86_64-unknown-linux-gnu/02-only-staged-changes.png) |

![Only Staged Changes on macOS 26](macos-26-aarch64-apple-darwin/02-only-staged-changes.png)

## Capture details

The images came from
[native CI run 46258370511](https://github.com/stokaro/arcforge/actions/runs/46258370511),
which built the PR #174 merge checkout `b7190b04186b547bfc8cf7a2b9afdc688a274369`
of head [`2ba5583`](https://github.com/stokaro/arcforge/tree/2ba5583) into
`feat/add-files`. The capture build uses the production Glow renderer with the
development-only `native-capture` feature. Each image uses light mode at
scale 1 and the native type sizes from
[`docs/reference/typography.md`](../../docs/reference/typography.md).

| Platform | Rendered area | Provenance |
| --- | --- | --- |
| macOS 26.7.2 ARM64 | 1280 × 884 including AppKit titlebar and toolbar | [JSON](macos-26-aarch64-apple-darwin/capture-provenance.json) |
| Windows x64 | 1024 × 768 client area | [JSON](x86_64-pc-windows-msvc/capture-provenance.json) |
| Linux x64 | 1280 × 800 X11 client area | [JSON](x86_64-unknown-linux-gnu/capture-provenance.json) |

Scene 33 moves `README.txt` into `Documents` by a held drag and selects it.
Scene 38 follows scene 37 (the copy and the new folder) and turns on Only
Staged Changes. Its validator requires exactly the changed rows and their
folders, the marker kind of each row, the moved README's origin
("Moved from the top level") and the filter state.

Known differences: Windows sorts folders first, so its new folder is listed
before the files. Its window is narrower, so the Kind column is cut and Ratio is
off-screen, as before this PR. Linux uses ArcForge's bundled Open Sans because
the runner has no complete Noto Sans or Cantarell pair. An empty new folder
shows an open triangle while the filter draws every folder open.

## Reproduce

Run `cargo xtask gui-capture --directory target/native-gui/staged-changes` in a
[supported desktop session](../../docs/native-captures.md). Scenes 33 and 38 of
the full sequence produce these images.
