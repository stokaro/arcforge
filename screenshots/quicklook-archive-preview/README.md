# Quick Look archive preview

The macOS [Quick Look extension](../../crates/quicklook-macos/README.md)
(#96) shows an archive's outline when Finder previews it. This topic has
two kinds of evidence from one Mac: client-area frames of the extension's
real view controller, and the state the extension showed for each declared
format inside the Quick Look sandbox.

No frame shows the Quick Look panel. The Mac's console session was locked,
so `screencapture` and the window capture helper both failed with "could
not create image from display" for every fixture. Screenshots of the panel,
Finder's Space-bar path and the sandboxed Open in ArcForge handoff are
unverified until the check runs in an unlocked session, such as a GitHub
macOS runner. The extension exists only on macOS, so there are no Windows
or Linux scenes; the Explorer preview handler is #97.

## Source and host

Both kinds come from `feat/quicklook-96` at `7b12f033` on top of
`949e410a`, with no local changes, built with the pinned Rust 1.100.1
toolchain and locked dependencies:

- `cargo xtask package --target aarch64-apple-darwin`, a release bundle
  with SHA-256
  `558cc898e53fd8d265d65f1f87ca78c99d1273f96593508a4a2526ff9c20d9ff`,
  accepted by `cargo xtask verify-package --target aarch64-apple-darwin`;
- `cargo build --locked -p arcforge-quicklook-macos --example render_scenes`,
  a debug build of the same crate source.

The host is a Mac with Apple silicon (arm64) and macOS 27.2.1 (26B131),
reached over ssh. Its region formats dates as `2. 1. 2024` and groups
digits with a space; the language is English.

## Fixtures

`python3 scripts/check_macos_quicklook.py --app ArcForge.app
--fixtures-only DIR` writes them. `Trip Photos.zip` is
`tests/fixtures/native-preview.hex` (SHA-256
`f5a5e25468fed4d7027f82af4b1357027a59a95db25a5db760ff184879508de6`): a
folder with a duplicate `readme.txt`, `café.txt`, hidden `.private` and
`__MACOSX` entries, an empty folder and `Readme.txt`. `Truncated.zip` lacks
its last 30 bytes. `Partial.zip` has 60,000 files in their own folders,
more rows than the model's node bound, and `Too Many.zip` has 100,001
entries, more than the open budget. The bundled CLI writes the 7z, RAR 5,
RAR 4, encrypted-names RAR, four-volume RAR, TAR and stream fixtures from
a small `Trip` folder with a hidden `.notes`, so their times and hashes
change with each run. `/usr/bin/zip -P` writes `Encrypted Entries.zip`,
Python writes the LZMA stream and `/usr/bin/compress` the `.Z` stream.
`First Part/` holds a copy of the first RAR volume alone.

## Quick Look sandbox

`python3 scripts/check_macos_quicklook.py --app ArcForge.app --output DIR`
copied the bundle to `~/Applications`, registered it with LaunchServices
and pluginkit, opened each fixture with `qlmanage -p`, read the state the
extension logged, and removed the app and its registration afterward.
[`quicklook-check.json`](aarch64-apple-darwin/quicklook-check.json) is its
report, with the home folder written as `~`. pluginkit listed the
extension as enabled (`+`) with no other provider for its 18 types. Every
fixture got the content type the extension declares, including the types
the app imports, and showed the expected state:

| Fixture | Content type | State logged by the extension |
| --- | --- | --- |
| Trip Photos.zip, Encrypted Entries.zip | `public.zip-archive` | Complete |
| Truncated.zip | `public.zip-archive` | Unavailable(Unsupported) |
| Empty.zip | `public.zip-archive` | Empty |
| Partial.zip | `public.zip-archive` | Partial(Limit(Nodes)), 110,000 rows in 315 ms |
| Too Many.zip | `public.zip-archive` | Unavailable(Limit(Source)) |
| Sample.7z | `org.7-zip.7-zip-archive` | Complete |
| Sample RAR5.rar, Sample RAR4.rar | `com.rarlab.rar-archive` | Complete |
| Encrypted Names.rar | `com.rarlab.rar-archive` | Unavailable(PasswordRequired) |
| Volumes.part01.rar, next to its other volumes | `com.rarlab.rar-archive` | Unavailable(Unreadable) |
| First Part/Volumes.part01.rar | `com.rarlab.rar-archive` | Unavailable(Unreadable) |
| Sample.tar | `public.tar-archive` | Complete |
| Sample.tar.gz, Readme.txt.gz | `org.gnu.gnu-zip-archive` | Complete |
| Sample.tgz | `org.gnu.gnu-zip-tar-archive` | Complete |
| Sample.tar.bz2, Readme.txt.bz2 | `public.bzip2-archive` | Complete |
| Sample.tar.xz, Readme.txt.xz | `org.tukaani.xz-archive` | Complete |
| Sample.tar.zst, Readme.txt.zst | `com.facebook.zst-archive` | Complete |
| Sample.tar.lz, Readme.txt.lz | `org.nongnu.lzip-archive` | Complete |
| Sample.tar.br, Readme.txt.br | `com.google.br-archive` | Complete |
| Readme.txt.lzma | `org.tukaani.lzma-archive` | Complete |
| Readme.txt.zz | `net.zlib.zlib-archive` | Complete |
| Readme.txt.Z | `public.z-archive` | Complete |

The first volume of a set shows the same state next to its other volumes
as alone: Quick Look grants the extension the previewed file only. Outside
the sandbox, frame 19 lists the whole set. The log does not carry the
core's reason, because it never names files.

## Client-area frames

`render_scenes DIR OUT` draws the extension's controller in a borderless,
inactive window, at 2× with the system appearance set to light or dark,
after the load finishes and expansion animations end.
[`render-report.jsonl`](aarch64-apple-darwin/render-report.jsonl) records
each frame's state, rows, summary, message and size. These frames show no
Quick Look panel, window chrome or shadow. Because the window is inactive,
Show Hidden Items is drawn inactive. Open in ArcForge is disabled because
the example does not run inside ArcForge.app; in the bundle it is enabled.

| Frame | What to verify |
| --- | --- |
| [01 Outline](aarch64-apple-darwin/01-outline-light.png) | 760 × 480 points. Name, Date Modified and Size headers; Trip Photos, empty and Readme.txt at the root with folder and text icons; "7 items, 26 bytes, 4 hidden" |
| [02 Dark](aarch64-apple-darwin/02-outline-dark.png) | The same in the dark appearance |
| [03 Expanded](aarch64-apple-darwin/03-expanded.png) | Trip Photos expanded: Beach and café.txt, 6 bytes, right-aligned |
| [04 Option-click](aarch64-apple-darwin/04-option-expand-all.png) | Recursive expansion shows both duplicate readme.txt records, 6 and 10 bytes |
| [05 Hidden items](aarch64-apple-darwin/05-hidden-shown-keeps-expansion.png) | Show Hidden Items on: .private and __MACOSX appear, Trip Photos stays expanded, "11 items, 43 bytes" |
| [06 All columns](aarch64-apple-darwin/06-all-columns.png) | 900 × 480 points. Packed Size, Ratio and Kind after Size, Trip Photos expanded recursively |
| [07 Folders expanded](aarch64-apple-darwin/07-folders-start-expanded-dark.png) | `ExpandFolders` on, dark |
| [08 Narrow](aarch64-apple-darwin/08-narrow.png) | 360 × 300 points. Columns are cut at the right, the summary truncates with an ellipsis, the controls stay whole |
| [09 Encrypted entries](aarch64-apple-darwin/09-encrypted-entries.png) | Lock symbols after Plan.txt and Readme.txt; "3 items, 486 bytes, 2 encrypted" |
| [10 Damaged](aarch64-apple-darwin/10-damaged.png) | Can't Preview This Archive with the core's reason for the truncated ZIP |
| [11 Empty](aarch64-apple-darwin/11-empty.png) | Empty Archive; "0 items" |
| [12 Not an archive](aarch64-apple-darwin/12-not-an-archive-dark.png) | notes.txt: Can't Preview This Archive, dark |
| [13 Partial](aarch64-apple-darwin/13-partial.png) | The first folders and "110 000 items, Zero bytes. Incomplete: 55 000 of 60 000 entries loaded because the preview limit was reached", truncated at the controls |
| [14 Too many](aarch64-apple-darwin/14-too-many-entries.png) | Archive Too Large to Preview, without the core's reason |
| [15 7z](aarch64-apple-darwin/15-7z.png) | Trip expanded recursively: Docs, Photos and four files; "7 items, 6 KB, 1 hidden" |
| [16 RAR 5](aarch64-apple-darwin/16-rar5.png) | 900 × 480 points with all columns: packed sizes and ratios from RAR |
| [17 RAR 4](aarch64-apple-darwin/17-rar4-dark.png) | RAR 4, dark |
| [18 Encrypted names](aarch64-apple-darwin/18-rar-encrypted-names.png) | Encrypted Archive, without the core's reason |
| [19 Volume set](aarch64-apple-darwin/19-rar-volume-set.png) | Outside the sandbox: noise.bin from four volumes, "2 items, 300 KB" |
| [20 TAR](aarch64-apple-darwin/20-tar.png) to [26](aarch64-apple-darwin/26-tar-br.png) | TAR, then gzip, bzip2, XZ, Zstandard (dark), lzip and Brotli TARs, each "7 items, 6 KB, 1 hidden". Trip is expanded one level, recursively in 21 and 24 |
| [27 gzip](aarch64-apple-darwin/27-gzip-stream.png) to [32](aarch64-apple-darwin/32-brotli-stream-dark.png) | Single streams: one Readme.txt row. gzip, Zstandard, LZMA, compress and Brotli say "size unknown"; XZ records "460 bytes". Frame 27 has all columns: dashes for Size and Ratio, 61 bytes packed |
| [33 First volume alone](aarch64-apple-darwin/33-rar-first-volume-alone.png) | Can't Read Archive with the core's reason, naming the missing second volume: the state the sandbox gives a volume set |

## Open gaps

- The Quick Look panel, its title bar, the Finder Space-bar path and the
  Open in ArcForge handoff from the sandbox have no capture.
- The lock symbol in frame 09 sits a little above the name's baseline.
- A long Incomplete summary is cut at the controls (frame 13); its full
  text is in the report, not in a tooltip.
- Kind uses the content type's description, so it reads "folder" and
  "text" where Finder writes "Folder" and "Plain Text Document".
- With all six columns in the default 760-point width, Kind is past the
  right edge (frame 27) until the panel is widened or scrolled.
- A truncated ZIP is reported as unsupported rather than damaged: the core
  reports a ZIP whose end record does not end the file as an unsupported
  layout.
