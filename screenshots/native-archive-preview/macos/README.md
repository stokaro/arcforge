# Native archive preview on macOS

The macOS [Quick Look extension](../../../crates/quicklook-macos/README.md)
(#96) shows an archive's outline when Finder previews it. This topic has
three kinds of evidence:

- [captures of the Quick Look panel](#quick-look-panel-on-the-ci-runners)
  with its window chrome, from Finder's Space bar and from `qlmanage`, on
  an Apple silicon and an Intel macOS CI runner;
- what the extension logged for each declared format inside the Quick
  Look sandbox on a shared Mac reached over ssh, whose console session
  reported itself locked, so it could not capture the panel;
- client-area frames of the extension's real view controller, drawn on
  that Mac, for the states and columns the panel captures do not show.

The extension exists only on macOS, so there are no Windows or Linux
scenes; the Explorer preview handler is #97.

## Quick Look panel on the CI runners

The step "Check the Quick Look extension natively" of CI run
[48053169307](https://github.com/stokaro/arcforge/actions/runs/48053169307)
ran on both macOS targets of draft PR #650. The run was a pull request run
for `f13bf199`; it built `c2fe7cf6`, GitHub's merge of `f13bf199` into
`added889`, which already contains `added889`, so the tree is the one of
`f13bf199`. Each job packaged ArcForge with `cargo xtask package`, signed
ad hoc with hardened runtime, linked against the runner's macOS 26.2 SDK
(build 25C58), and ran

```sh
python3 -B scripts/check_macos_quicklook.py --app ArcForge.app \
  --output DIR --automation --open-in-app
```

| Target | Runner | Display | Panel |
| --- | --- | --- | --- |
| `aarch64-apple-darwin` | Apple silicon (arm64), macOS 15.8.2 (24H232) | 1024 × 768 at 1× | 770 × 523 points at 1× |
| `x86_64-apple-darwin` | Intel (x86_64), macOS 15.7.9 (24G830) | 1920 × 1080 at 1× | 770 × 523 points at 1× |

Both console sessions were unlocked and belonged to the account running
the check; screen recording was already granted, and the check did not
change it. The appearance is the default light one, and the region
formats dates in US English. The check exited 0 on both runners.

How each capture was made, as `report.json` records it:

- `finder-<fixture>.png`: the check reveals and selects the fixture in
  Finder with `osascript`, waits one second and presses Space, waits for
  the extension's "showing request" log line for that preview, lets it
  draw for one second, and captures the whole screen with
  `/usr/sbin/screencapture`. The frame shows Finder's menu bar, its
  window, the Quick Look panel with Finder's own title bar buttons
  (Uncompress for the types Archive Utility opens, and Share), and the
  Dock. Escape then closes the panel.
- `reselect-1-trip-photos-zip.png` and `reselect-2-sample-7z.png`: the
  check opens Trip Photos.zip with `qlmanage -p`, waits for the "showing
  request" line and one second, captures the panel window with
  `scripts/capture_macos_window.swift` (`/usr/sbin/screencapture -x -o -l`
  with the panel's window ID: window chrome, no shadow), ends qlmanage,
  then does the same for Sample.7z in a new panel. qlmanage adds
  "[DEBUG]" to its panel titles and draws its own toolbar buttons; the
  Finder frames show what users see.

The committed set, unaltered from the run's artifacts, is in
[`aarch64-apple-darwin/panel/`](aarch64-apple-darwin/panel/) and
[`x86_64-apple-darwin/panel/`](x86_64-apple-darwin/panel/): the 29
Finder frames, the two reselect frames, and the check's `report.json`,
which writes the home folder as `~` and names no account. Each committed
image was reviewed at native size: every Finder frame shows ArcForge's outline or
state message for the fixture named in the panel's title, with the state
the extension logged, and none shows another provider's preview, a blank
panel or a loading panel. The `qlmanage-<fixture>.png` captures of the
same 29 previews are left out, because a Finder frame covers every state;
they stay in the run's artifacts while GitHub keeps them. One capture is
dropped on both runners: `reselect-3-next-in-panel.png` should show
Sample.7z after the right arrow key in a two-file qlmanage panel, but it
shows Trip Photos.zip. The run counted that move because the extension
logged a second preview, which Quick Look prepares before the panel moves
to it; `1d6088e0` now counts the move only when the panel's title names
the next file, so the move is unverified until a run shows it.

What the panel evidence now covers for #96, on both architectures:

- Finder's Space bar previews a fixture of every declared format through
  ArcForge's extension: pluginkit listed it once, enabled, from the
  installed copy, no other provider declares any of its 18 content types
  on the runners, and every preview shows its expected state with version
  `0.1.0 (0.1.0)`. The content types and states are the ones in the table
  under [Quick Look sandbox](#quick-look-sandbox), on both runners;
- close and reselect: Escape closes Finder's panel and the extension
  logged "preview closed" for all 29 Finder previews on both runners, and
  each next fixture is a new selection and a new preview; the qlmanage
  reselect check closes one panel and shows another file in a new one;
- keyboard focus: after every outline load, in Finder and in qlmanage,
  the extension logged `focus outline`: the outline takes the arrow keys
  without a click. Message states log `none (message shown)`.

These captures predate `ba3c78cd` and `3b1232a0`, which fix two flaws
they show. In US English the Date Modified column at the panel's default
width cut "Dec 8, 2026 at 12:14 PM" to "Dec 8, 2026 at 12:14 P…"
(Encrypted Entries.zip and the `Trip` folders); the column now starts
wide enough for the medium style and changes between the long, medium
and short styles as it is resized, as Finder's list view does (frames 34
and 35 below). The Damaged Archive reason, "The end of the ZIP archive is
missing", had no closing period; every reason now ends with one. The next
CI run replaces these captures.

The qlmanage previews logged "preview closed" for 8 of 29 previews on the
Apple silicon runner and 23 of 29 on the Intel one. The extension logs it
when Quick Look takes its view away, which Finder does when Escape closes
the panel. The check ends a qlmanage panel by terminating qlmanage, and
the system then often removes the extension process without that step.
That was a check problem, not an extension one: `1d6088e0` requires the
close for Finder previews and records it without requiring it for
qlmanage ones.

## Sandbox run on a shared Mac

The sandbox run and the client-area frames come from `feat/quicklook-96`
at `d2371dab`, on top of `added889` from `main`, with no local changes,
built with the pinned Rust 1.100.1 toolchain and locked dependencies:

- `cargo xtask package --target aarch64-apple-darwin`, a release bundle
  with SHA-256
  `b7d0d2d16622fee665400eaf9afa2798a0c8a52eb7bde903f2d8e2faef023249`,
  signed ad hoc with hardened runtime through `scripts/macos_sign.py`,
  linked against the macOS 27.2 SDK (build 26B118, recorded in the
  extension's `DTSDKName` and `DTSDKBuild`), and accepted by
  `cargo xtask verify-package --target aarch64-apple-darwin`;
- `cargo build --locked -p arcforge-quicklook-macos --features
  render-scenes --example render_scenes`, a debug build of the same crate
  source.

The sandbox check ran `scripts/check_macos_quicklook.py` from the same
commit.

Frames 34 and 35 come from `a4018fc9`, packaged the same way (SHA-256
`7cdb08d6d665430c0c4fb943813b50ae979de221b5702a241b7b61b8da6fd63d`, also
accepted by `verify-package`). Its controller differs from `d2371dab` only
in how columns resize. Rendered from it, the other frames are
byte-identical, except for the recorded times in the fixtures the CLI
writes for each run (frames 09 and 15 to 26).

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
  permission, so the check recorded it as skipped. On the CI runners,
  which allow reading titles, the app showed one window named Untitled:
  the desktop does not open a file handed to it by an open-documents
  event yet;
- 27 of the 29 closed previews logged "preview closed" before the next
  one started; Quick Look ends the extension process at its own pace.

Every fixture got a content type the extension declares, including the
types the app imports, and showed its exact expected state. The fixtures
reach 14 of the 18 declared types: macOS gives `.tar.bz2`, `.tar.xz` and
`.tar.zst` files the stream types and ZIP files `public.zip-archive`, so
`public.tar-bzip2-archive`, `org.tukaani.tar-xz-archive`,
`com.facebook.tar-zst-archive` and `com.pkware.zip-archive` stay declared
for files other apps label that way and were not exercised. The same holds
on the CI runners.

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
offscreen drawing does not draw the scroller. Frames 34 and 35 drag the
divider at Date Modified's right edge through the header view's own mouse
tracking, with mouse events posted to the renderer's own event queue, so
AppKit resizes the columns as it does for a person's drag and the date
style follows through the column-resize notification. Dates follow this
Mac's region, so the medium style reads `2. 1. 2024 at 03:04`; the US
English styles are in the
[crate README](../../../crates/quicklook-macos/README.md).

| Frame | What to verify |
| --- | --- |
| [01 Outline](aarch64-apple-darwin/01-outline-light.png) | 760 × 480 points. Name, Date Modified and Size headers; Trip Photos, empty and Readme.txt at the root with folder and text icons; dates in the medium style at the column's default 170 points; "7 items, 26 bytes, 4 hidden" |
| [02 Dark](aarch64-apple-darwin/02-outline-dark.png) | The same in the dark appearance |
| [03 Expanded](aarch64-apple-darwin/03-expanded.png) | Trip Photos expanded: Beach and café.txt, 6 bytes, right-aligned |
| [04 Option-click](aarch64-apple-darwin/04-option-expand-all.png) | Recursive expansion shows both duplicate readme.txt records, 6 and 10 bytes |
| [05 Hidden items](aarch64-apple-darwin/05-hidden-shown-keeps-expansion.png) | Show Hidden Items on: .private and __MACOSX appear, Trip Photos stays expanded, "11 items, 43 bytes" |
| [06 All columns](aarch64-apple-darwin/06-all-columns.png) | 900 × 480 points. Packed Size, Ratio and Kind after Size; Kind reads Folder and Plain Text Document, as Finder writes them; Name takes the extra width |
| [07 Folders expanded](aarch64-apple-darwin/07-folders-start-expanded-dark.png) | `ExpandFolders` on, dark |
| [08 Narrow](aarch64-apple-darwin/08-narrow.png) | 360 × 300 points. Name narrows and the outline scrolls sideways, with Size cut at the edge; the summary truncates with an ellipsis, the controls stay whole |
| [09 Encrypted entries](aarch64-apple-darwin/09-encrypted-entries.png) | Lock symbols after Plan.txt and Readme.txt, on the names' baseline; "3 items, 486 bytes, 2 encrypted" |
| [10 Damaged](aarch64-apple-darwin/10-damaged.png) | Damaged Archive for the truncated ZIP, with the core's reason as a sentence: "The end of the ZIP archive is missing." |
| [11 Empty](aarch64-apple-darwin/11-empty.png) | Empty Archive; "0 items" |
| [12 Not an archive](aarch64-apple-darwin/12-not-an-archive-dark.png) | notes.txt: Can't Preview This Archive with the core's reason, ending with a period, dark |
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
| [34 Date column wide](aarch64-apple-darwin/34-date-column-wide.png) | 900 × 480 points with all columns, the Date Modified divider dragged 70 points right: Date Modified is 240 points and shows the long style, "2 January 2024 at 03:04"; Kind, the last column, gives up the 70 points and truncates to "Plain Text…"; Name keeps its width and the columns end at the edge |
| [35 Date column narrow](aarch64-apple-darwin/35-date-column-narrow.png) | The divider dragged 45 points left: Date Modified is 125 points and shows the short style, "02.01.2024, 03:04", in full; Size, the last column, takes the 45 points, so no gap opens after it |

### Column widths after a drag

Finder's list view gives a drag's difference to the last column. Its own
window can only be inspected with Accessibility or Automation access, so
the evidence is the list view that the open and save panels share with
Finder, FinderKit's `FI_TListView`. A test program on the shared Mac above
opened an open panel in its own process, in list view, with
`-NSUseRemoteSavePanel NO` in its argument domain, and read the view:
`NSOutlineView` with the first-column-only autoresizing style, Name as
the outline column, and every column both autoresizable and resizable by
the user. Dragging the Date Modified divider 60 points left made Kind,
the last column, 60 points wider and left Name alone, so no gap opened.
A panel resize went to Name. Setting the width directly left a gap until
the next resize, which Name then took up. The extension used to make only
Name autoresizable. With those masks, the same drag in a plain
`NSOutlineView` left a gap that later panel resizes did not close, and
widening a column made the outline scroll sideways. `55310710` adopts
FinderKit's masks.

Increase Contrast and larger text are not rendered. AppKit's high-contrast
appearance names are for matching only: asked for one, it returns the
standard appearance with the system's overlay, so a frame shows Increase
Contrast only when the system setting is on, which the harness does not
change on a shared Mac. AppKit has no text size to apply to a view; the
extension uses the system font at its standard size, as Finder's list
does by default.

## Open gaps

- Open in ArcForge hands the file URL to the app, which starts with an
  Untitled window instead of the archive: the desktop reads only its
  command line. Opening documents from the system needs PR #652; until a
  run shows the archive's window after `open -a`, the handoff is
  unverified.
- The move to the next file inside one Quick Look panel is unverified:
  the one capture of it showed the first file, as above.
- The panel captures from run 48053169307 predate the date style and
  sentence fixes of `ba3c78cd` and `3b1232a0`; the next run replaces
  them.
- Increase Contrast is unverified, as above.
