# Native archive preview on macOS

The macOS [Quick Look extension](../../../crates/quicklook-macos/README.md)
(#96) shows an archive's outline when Finder previews it. This topic has
two kinds of evidence from one Mac: client-area frames of the extension's
real view controller, and what the extension logged for each declared
format inside the Quick Look sandbox.

No frame shows the Quick Look panel. Over ssh the Mac reported its console
session locked, and `screencapture` and the window capture helper both
failed with "could not create image from display" for every fixture.
Panel captures with window chrome, Finder's Space-bar path and the
in-panel move to the next file come from the CI step "Check the Quick Look
extension natively" on the Apple silicon and Intel macOS runners, whose
sessions are unlocked; until a run of that step has them, they are
unverified and the work is part of #96, not all of it. The extension
exists only on macOS, so there are no Windows or Linux scenes; the
Explorer preview handler is #97.

## Source and host

Both kinds come from `feat/quicklook-96` at `2e49e16f`, on top of
`origin/main` at `added889`, with no local changes, built with the pinned
Rust 1.100.1 toolchain and locked dependencies:

- `cargo xtask package --target aarch64-apple-darwin`, a release bundle
  with SHA-256
  `ea6c87d62fbc62f2da759d970883f195a5f81c9e033c7170fdfe967acd5bc4fc`,
  signed ad hoc with hardened runtime through `scripts/macos_sign.py`,
  linked against the macOS 27.2 SDK (build 26B118, recorded in the
  extension's `DTSDKName` and `DTSDKBuild`), and accepted by
  `cargo xtask verify-package --target aarch64-apple-darwin`;
- `cargo build --locked -p arcforge-quicklook-macos --features
  render-scenes --example render_scenes`, a debug build of the same crate
  source. The later commit `2382dc9c` removes three scenes from the example
  and does not change frames 01 to 33.

The sandbox check ran `scripts/check_macos_quicklook.py` as in
`5e66e81d`, except that it still listed superseded copies of other
providers among the names a failure gives. No other provider declares
these types on this Mac, so the result is the same.

The host is a Mac with Apple silicon (arm64) and macOS 27.2.1 (26B131),
reached over ssh. Its region formats dates as `2. 1. 2024` and groups
digits with a space; the language is English.

## Fixtures

`python3 scripts/check_macos_quicklook.py --app ArcForge.app
--fixtures-only DIR` writes them. `Trip Photos.zip` is decoded from
`tests/fixtures/native-preview.hex` (the ZIP's SHA-256 is
`f5a5e25468fed4d7027f82af4b1357027a59a95db25a5db760ff184879508de6`): a
folder with a duplicate `readme.txt`, `café.txt`, hidden `.private` and
`__MACOSX` entries, an empty folder and `Readme.txt`. `Truncated.zip` lacks
its last 30 bytes, its end record included. `Partial.zip` has 60,000 files
in their own folders, more rows than the model's node bound, and
`Too Many.zip` has 100,001 entries, more than the open budget. The bundled
CLI writes the 7z, RAR 5, RAR 4, encrypted-names RAR, four-volume RAR, TAR
and stream fixtures from a small `Trip` folder with a hidden `.notes`, so
their times and hashes change with each run. `/usr/bin/zip -P` writes
`Encrypted Entries.zip`, Python writes the LZMA stream and
`/usr/bin/compress` the `.Z` stream. `First Part/` holds a copy of the
first RAR volume alone.

## Quick Look sandbox

`python3 scripts/check_macos_quicklook.py --app ArcForge.app --output DIR
--open-in-app` copied the bundle to `~/Applications`, registered it with
LaunchServices and pluginkit, opened each fixture with `qlmanage -p`,
waited for the extension's "showing request" log line, and removed the app
and its registration afterward. It ran without `--automation`, which would
have asked for Automation and Accessibility access on a shared Mac.
[`quicklook-check.json`](aarch64-apple-darwin/quicklook-check.json) is its
report, with the home folder written as `~`. It exited 0:

- pluginkit listed ArcForge's extension once, enabled (`+`), from the
  installed copy, and no other provider declares any of its 18 types on
  this Mac, so every preview below was served by ArcForge, as its own log
  lines show;
- every "preparing request" line names version `0.1.0 (0.1.0)`, the
  installed extension's;
- every outline state logged `focus outline`: the outline holds the
  keyboard after the load; message states log `none (message shown)`;
- the reselect check showed Trip Photos.zip, closed it, and showed
  Sample.7z in a new panel, each Complete with its own request;
- `open -a ArcForge.app "Trip Photos.zip"` started the app with two
  windows, whose titles macOS withholds without screen-recording
  permission, so the check recorded it as skipped. The desktop does not
  handle open-documents events yet, which #56 owns;
- 23 of the 29 closed previews logged "preview closed" before the next
  one started; Quick Look ends the extension process at its own pace.

Every fixture got the content type the extension declares, including the
types the app imports, and showed its exact expected state:

| Fixture | Content type | State logged by the extension |
| --- | --- | --- |
| Trip Photos.zip, Encrypted Entries.zip | `public.zip-archive` | Complete |
| Truncated.zip | `public.zip-archive` | Unavailable(Corrupt) |
| Empty.zip | `public.zip-archive` | Empty |
| Partial.zip | `public.zip-archive` | Partial(Limit(Nodes)) |
| Too Many.zip | `public.zip-archive` | Unavailable(Limit(Source)) |
| Sample.7z | `org.7-zip.7-zip-archive` | Complete |
| Sample RAR5.rar, Sample RAR4.rar | `com.rarlab.rar-archive` | Complete |
| Encrypted Names.rar | `com.rarlab.rar-archive` | Unavailable(PasswordRequired) |
| Volumes.part01.rar, next to its other volumes | `com.rarlab.rar-archive` | Unavailable(VolumesUnavailable) |
| First Part/Volumes.part01.rar | `com.rarlab.rar-archive` | Unavailable(VolumesUnavailable) |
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

The first volume of a set shows Other Volumes Needed next to its other
volumes as well as alone: Quick Look grants the extension the previewed
file only. Outside the sandbox, frame 19 lists the whole set.

## Client-area frames

`render_scenes DIR OUT` draws the extension's controller in a borderless,
inactive window, at 2× with the system appearance set to light or dark,
after the load finishes and expansion animations end. It ran from inside
a copy of the bundle's extension, `ArcForgeQuickLook.appex/Contents/MacOS/`,
so Open in ArcForge is enabled as in the installed extension.
[`render-report.jsonl`](aarch64-apple-darwin/render-report.jsonl) records
each frame's state, rows, summary, message and size. These frames show no
Quick Look panel, window chrome or shadow. Because the window is inactive,
Show Hidden Items is drawn inactive. Where the outline scrolls (frame 13),
the space of the legacy vertical scroller this Mac uses is left blank: the
offscreen drawing does not draw the scroller.

| Frame | What to verify |
| --- | --- |
| [01 Outline](aarch64-apple-darwin/01-outline-light.png) | 760 × 480 points. Name, Date Modified and Size headers; Trip Photos, empty and Readme.txt at the root with folder and text icons; "7 items, 26 bytes, 4 hidden" |
| [02 Dark](aarch64-apple-darwin/02-outline-dark.png) | The same in the dark appearance |
| [03 Expanded](aarch64-apple-darwin/03-expanded.png) | Trip Photos expanded: Beach and café.txt, 6 bytes, right-aligned |
| [04 Option-click](aarch64-apple-darwin/04-option-expand-all.png) | Recursive expansion shows both duplicate readme.txt records, 6 and 10 bytes |
| [05 Hidden items](aarch64-apple-darwin/05-hidden-shown-keeps-expansion.png) | Show Hidden Items on: .private and __MACOSX appear, Trip Photos stays expanded, "11 items, 43 bytes" |
| [06 All columns](aarch64-apple-darwin/06-all-columns.png) | 900 × 480 points. Packed Size, Ratio and Kind after Size; Kind reads Folder and Plain Text Document, as Finder writes them; Name takes the extra width |
| [07 Folders expanded](aarch64-apple-darwin/07-folders-start-expanded-dark.png) | `ExpandFolders` on, dark |
| [08 Narrow](aarch64-apple-darwin/08-narrow.png) | 360 × 300 points. Name narrows and the outline scrolls sideways, with Size cut at the edge; the summary truncates with an ellipsis, the controls stay whole |
| [09 Encrypted entries](aarch64-apple-darwin/09-encrypted-entries.png) | Lock symbols after Plan.txt and Readme.txt, on the names' baseline; "3 items, 486 bytes, 2 encrypted" |
| [10 Damaged](aarch64-apple-darwin/10-damaged.png) | Damaged Archive for the truncated ZIP, with "The end of the ZIP archive is missing" |
| [11 Empty](aarch64-apple-darwin/11-empty.png) | Empty Archive; "0 items" |
| [12 Not an archive](aarch64-apple-darwin/12-not-an-archive-dark.png) | notes.txt: Can't Preview This Archive with the core's reason, dark |
| [13 Partial](aarch64-apple-darwin/13-partial.png) | The first folders and "110 000 items, Zero bytes. Incomplete: 55 000 of 60 000 entries loaded because the preview limit was reached", truncated at the controls; the full line is the summary's expansion tooltip |
| [14 Too many](aarch64-apple-darwin/14-too-many-entries.png) | Archive Too Large to Preview with Open in ArcForge under the message, without the core's reason |
| [15 7z](aarch64-apple-darwin/15-7z.png) | Trip expanded recursively: Docs, Photos and four files; "7 items, 6 KB, 1 hidden" |
| [16 RAR 5](aarch64-apple-darwin/16-rar5.png) | 900 × 480 points with all columns: packed sizes and ratios from RAR, JPEG image and Plain Text Document kinds |
| [17 RAR 4](aarch64-apple-darwin/17-rar4-dark.png) | RAR 4, dark |
| [18 Encrypted names](aarch64-apple-darwin/18-rar-encrypted-names.png) | Encrypted Archive with Open in ArcForge under the message |
| [19 Volume set](aarch64-apple-darwin/19-rar-volume-set.png) | Outside the sandbox: noise.bin from four volumes, "2 items, 300 KB" |
| [20 TAR](aarch64-apple-darwin/20-tar.png) to [26](aarch64-apple-darwin/26-tar-br.png) | TAR, then gzip, bzip2, XZ, Zstandard (dark), lzip and Brotli TARs, each "7 items, 6 KB, 1 hidden": a compressed TAR records every member's size, so the total is exact. Trip is expanded one level, recursively in 21 and 24 |
| [27 gzip](aarch64-apple-darwin/27-gzip-stream.png) to [32](aarch64-apple-darwin/32-brotli-stream-dark.png) | Single streams: one Readme.txt row. gzip, Zstandard, LZMA, compress and Brotli say "size unknown"; XZ records "460 bytes". Frame 27 has all six columns at the default 760 points: Kind reads Plain Text Document in full |
| [33 First volume alone](aarch64-apple-darwin/33-rar-first-volume-alone.png) | Other Volumes Needed, the advice to open the archive in ArcForge, and the enabled Open in ArcForge button: the state the sandbox gives a volume set |

Increase Contrast and larger text are not rendered. AppKit's high-contrast
appearance names are for matching only: asked for one, it returns the
standard appearance with the system's overlay, so a frame shows Increase
Contrast only when the system setting is on, which the harness does not
change on a shared Mac. AppKit has no text size to apply to a view; the
extension uses the system font at its standard size, as Finder's list
does by default.

## Open gaps

- The Quick Look panel and its title bar, Finder's Space-bar path and the
  in-panel move to the next file have no capture from this Mac; the CI
  step records them on both runner architectures.
- Open in ArcForge hands the file URL to the app, which does not open it
  yet: the desktop reads only its command line, and open-documents
  handling is a prerequisite tracked under #56.
- Increase Contrast is unverified, as above.
