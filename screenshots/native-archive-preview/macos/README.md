# Native archive preview on macOS

The macOS [Quick Look extension](../../../crates/quicklook-macos/README.md)
(#96) shows an archive's outline when Finder previews it. This topic has
three kinds of evidence:

- [captures of the Quick Look panel](#quick-look-panel-on-the-ci-runners)
  with its window chrome, from Finder's Space bar and from `qlmanage`, on
  Apple silicon and Intel macOS CI runners;
- what the extension logged for each declared format inside the Quick
  Look sandbox on a shared Mac reached over ssh, whose console session
  reported itself locked, so it could not capture the panel;
- client-area frames of the extension's real view controller, drawn on
  that Mac, for the states and columns the panel captures do not show.

The extension exists only on macOS, so there are no Windows or Linux
scenes; the Explorer preview handler is #97.

## Quick Look panel on the CI runners

The panel captures come from probe run
[48101197739](https://github.com/stokaro/arcforge/actions/runs/48101197739),
which ran the native Quick Look check three times in a row on two fresh
runners per target. It was a push run of `probe/quicklook-96-2` at
`2f39e35d`: `feat/quicklook-96` at `89bcc572` plus
`.github/workflows/quicklook-96-probe.yml`, a workflow that exists only on
that branch. Each job packaged that commit with `cargo xtask package`, as
CI does (`BUILD-INFO.json` names `2f39e35d`, not dirty), signed ad hoc
with hardened runtime, linked against the macOS 26.2 SDK (build 25C58) of
the runner's Xcode 26.3, and ran the CI step's command once per pass:

```sh
python3 -B scripts/check_macos_quicklook.py --app ArcForge.app \
  --output DIR --automation --open-in-app
```

| Target | Runner | Display | Panel |
| --- | --- | --- | --- |
| `aarch64-apple-darwin` | Apple silicon (arm64), macOS 15.8.2 (24H232), image `macos-15-arm64` 20261130.0572.1 | 1024 × 768 at 1× | 770 × 523 points at 1× |
| `x86_64-apple-darwin` | Intel (x86_64), macOS 15.7.9 (24G830), image `macos-15` 20260824.0482.1 | 1920 × 1080 at 1× | 770 × 523 points at 1× |

All four console sessions were unlocked and belonged to the account
running the check; screen recording was already granted, and the check did
not change it. The appearance is the default light one, and the region
formats dates in US English. All 12 passes exited 0.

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
- `reselect-3-next-in-panel-before-key.png` and
  `reselect-3-next-in-panel.png`: the check opens Trip Photos.zip and
  Sample.7z in one qlmanage panel, which shows the first file with arrow
  buttons for the second, captures the panel, presses the right arrow key
  through System Events, waits up to 15 s for the panel's title to name
  Sample.7z, and captures it again. The title is read from each capture
  with Vision text recognition (`capture_macos_window.swift
  --recognize-text`): the panel draws its title, but its window-server
  name is empty and System Events read no text from it. On both runners
  the title read "[DEBUG] Trip Photos.zip" before the key and
  "[DEBUG] Sample.7z" after it; `report.json` keeps every text read.

The committed set, unaltered from the artifacts of runner 1, pass 1,
apart from the two files per target described next, is in
[`aarch64-apple-darwin/panel/`](aarch64-apple-darwin/panel/) and
[`x86_64-apple-darwin/panel/`](x86_64-apple-darwin/panel/): the 29
Finder frames, the four reselect frames, and the check's `report.json`,
which writes the home folder as `~` and names no account. Each committed
image was reviewed at native size: every Finder frame shows ArcForge's
outline or state message for the fixture named in the panel's title, with
the state the extension logged, and none shows another provider's
preview, a blank panel or a loading panel. Dates show in full in the US
English medium style ("Dec 8, 2026 at 4:19 PM"), and the Damaged Archive
reason ends with a period. The `qlmanage-<fixture>.png` captures of the
same 29 previews, the warm-up frames and the other passes are left out,
because a Finder frame covers every state; they stay in the run's
artifacts while GitHub keeps them.

`finder-partial-zip.png` and `report.json` come instead from CI run
[48128966783](https://github.com/stokaro/arcforge/actions/runs/48128966783),
the pull request run for `4e155506`, which writes a size inside a
sentence as a number. It built `2be0408`, GitHub's merge of `4e155506`
into `21f07ccd` from `main`, whose two extra commits (#648 and #649)
change the format support inventory, screenshots and documents, not the
extension or the check. The runners, images and SDK are the ones in the
table above, and the step exited 0 on both. Partial.zip's summary now
reads "110,000 items, 0 bytes. Incomplete: 55,000 of 60,000 entries
loaded because the previe…", cut at the controls. A size standing alone
keeps Finder's form: probe run
[48125828312](https://github.com/stokaro/arcforge/actions/runs/48125828312)
read "Zero bytes" for an empty file in Finder's list view on both
runners, and the Size column writes it the same way. Empty.zip's summary,
"0 items", shows no size; its frame in the CI run shows the same panel,
so it stays from the probe run. That `report.json` describes the whole
CI run, so its timings differ from the probe run's below: its first
warm-up preview showed after 1.68 s on Apple silicon and 10.0 s on Intel,
and the move inside the panel read the same titles.

What the panel evidence now covers for #96, on both architectures:

- Finder's Space bar previews a fixture of every declared format through
  ArcForge's extension: pluginkit listed it once, enabled, from the
  installed copy, no other provider declares any of its 18 content types
  on the runners, and every preview shows its expected state with version
  `0.1.0 (0.1.0)`. The content types and states are the ones in the table
  under [Quick Look sandbox](#quick-look-sandbox), on both runners;
- close and reselect: Escape closes Finder's panel and the extension
  logged "preview closed" for all 29 Finder previews in every pass, and
  each next fixture is a new selection and a new preview; the qlmanage
  reselect check closes one panel and shows another file in a new one;
- the move inside one panel: in the two-file qlmanage panel the right
  arrow key moves from Trip Photos.zip to Sample.7z, read from the panel's
  title in all 12 passes. The extension's log alone cannot show the move:
  Quick Look prepares the neighboring file in a second view controller
  before the panel moves to it, and after the move prepares Trip
  Photos.zip again as the new neighbor. Finder's panel with several
  selected files is not exercised;
- keyboard focus: after every outline load, in Finder and in qlmanage,
  the extension logged `focus outline`: the outline takes the arrow keys
  without a click. Message states log `none (message shown)`.

The qlmanage previews logged "preview closed" for 8 to 16 of 29 previews
per pass on the Apple silicon runners and 22 to 26 on the Intel ones. The
extension logs it when Quick Look takes its view away, which Finder does
when Escape closes the panel. The check ends a qlmanage panel by
terminating qlmanage, and the system then often removes the extension
process without that step, so the check requires the close for Finder
previews and records it without requiring it for qlmanage ones.

### Timing and the warm-up

Before the judged previews, each pass previews a copy of Trip Photos.zip
named Warm Up.zip, once with qlmanage and once in Finder. The check
requires it to show but does not judge it with the fixtures, so the
extension's cold start on a fresh runner is measured and kept apart.
Seconds from qlmanage's start to the extension's log lines, over the six
passes per target:

| Preview | Apple silicon | Intel |
| --- | --- | --- |
| Warm-up, first pass on each fresh runner, to "showing request" | 1.72 and 1.97 | 7.30 and 3.69 |
| Warm-up, later passes, to "showing request" | 0.17 to 0.48 | 0.16 to 0.58 |
| Judged qlmanage previews, to "preparing request" | 0.03 to 1.00 | 0.11 to 1.68 |
| Judged qlmanage previews, to "showing request" | at most 1.57 | at most 8.05 |

Partial.zip is the slowest judged preview in every pass: the extension's
own load of its 60,000 entries took 0.6 to 0.9 s on Apple silicon and 1.2
to 1.7 s on Intel, except 7.6 s in the first pass on one fresh Intel
runner. The check waits up to 60 s for each preview. Finder times are
measured from the moment `osascript` returns after pressing Space, so a
few are slightly negative; the highest was 2.18 s, again Partial.zip in
that first Intel pass. The single pass of CI run 48128966783 took 1.68 s
and 10.0 s for the first warm-up preview, and at most 0.62 s and 1.09 s
to "preparing request" for the judged previews, on Apple silicon and
Intel.

### The stalled qlmanage preview

CI run
[48075685691](https://github.com/stokaro/arcforge/actions/runs/48075685691)
failed on Intel only: its first qlmanage preview, Trip Photos.zip, never
showed. The extension logged nothing in the 60 s wait, the check found no
qlmanage window and fell back to a full-screen capture, and the other 28
qlmanage previews and all 29 Finder previews passed. That run kept no
system log. Probe run
[48095012094](https://github.com/stokaro/arcforge/actions/runs/48095012094),
which ran the check from `af8e0e31` against that CI run's packages, met
the same failure once in 11 passes, on Sample RAR4.rar in the middle of a
pass on Intel, and kept the system log: qlmanage asked for the
extension, launchd started it, the extension passed its sandbox setup,
received Quick Look's request and opened its view connection, and then
both processes logged only idle housekeeping until the check ended
qlmanage a minute later. The extension's main thread kept running its
event loop, so it was waiting for Quick Look, not busy in ArcForge's
code; Quick Look never asked it to prepare the preview. A slow cold start does not explain
either miss, since the slowest cold start measured is 10.0 s, and neither
does a cached or thumbnail path, since no panel window existed. No Finder
preview stalled.

Since `2445127a` the extension logs "building the view" when Quick Look
first asks it for its view, so a preview with no extension line at all
never reached ArcForge's code. Since `89bcc572`, when a qlmanage preview
logs no extension line and qlmanage is still running with no window and
no crash report, the check keeps that attempt's capture and system log
under `-stalled` names, starts the preview once more, and lists the
fixture in `qlmanage_stalls_started_again`. A preview that reached the
extension and then failed still fails the check. Run 48101197739 had no
stall in its 12 passes.

## The shared corpus on Apple silicon and Intel

Run [48713259852](https://github.com/stokaro/arcforge/actions/runs/48713259852)
previewed the 20 archives of the
[shared corpus](../../../docs/native-preview-model.md#one-corpus-for-both-hosts)
(#99) with the product at `2154c421`. Each job packaged ArcForge with
`cargo xtask package` and ran the check with `--automation --open-in-app
--corpus`. Both passed, and the 29 earlier scenes and Open in ArcForge
passed with them.

| Target | Runner | Result | Report |
| --- | --- | --- | --- |
| `aarch64-apple-darwin` | Apple silicon, macOS 26.7.2 (25G332) | 20 of 20 archives, 20 of 20 in one panel | [report.json](aarch64-apple-darwin/corpus/report.json) |
| `x86_64-apple-darwin` | Intel, macOS 15.7.9 (24G830) | 20 of 20 archives, 20 of 20 in one panel | [report.json](x86_64-apple-darwin/corpus/report.json) |

For each archive the check opens `qlmanage -p`, waits until the extension
logs what it shows, compares the state and the number of rows with the
corpus, and captures the panel (`corpus-<archive>.png`). Some to look at:

| Scene | macOS 26 | macOS 15 on Intel |
| --- | --- | --- |
| Names in several scripts, two spellings of one name | [Unicode Names.zip](aarch64-apple-darwin/corpus/corpus-unicode-names-zip.png) | [Unicode Names.zip](x86_64-apple-darwin/corpus/corpus-unicode-names-zip.png) |
| Names that are not valid paths | [Invalid Names.zip](aarch64-apple-darwin/corpus/corpus-invalid-names-zip.png) | [Invalid Names.zip](x86_64-apple-darwin/corpus/corpus-invalid-names-zip.png) |
| Names in a legacy encoding | [Legacy Names.zip](aarch64-apple-darwin/corpus/corpus-legacy-names-zip.png) | [Legacy Names.zip](x86_64-apple-darwin/corpus/corpus-legacy-names-zip.png) |
| Encrypted and unsupported entries | [Encrypted and Unsupported.zip](aarch64-apple-darwin/corpus/corpus-encrypted-and-unsupported-zip.png) | [Encrypted and Unsupported.zip](x86_64-apple-darwin/corpus/corpus-encrypted-and-unsupported-zip.png) |
| A size the data does not back | [Huge Declaration.zip](aarch64-apple-darwin/corpus/corpus-huge-declaration-zip.png) | [Huge Declaration.zip](x86_64-apple-darwin/corpus/corpus-huge-declaration-zip.png) |
| A list of names behind a password | [Locked Headers.rar](aarch64-apple-darwin/corpus/corpus-locked-headers-rar.png) | [Locked Headers.rar](x86_64-apple-darwin/corpus/corpus-locked-headers-rar.png) |
| A damaged directory | [Damaged Directory.zip](aarch64-apple-darwin/corpus/corpus-damaged-directory-zip.png) | [Damaged Directory.zip](x86_64-apple-darwin/corpus/corpus-damaged-directory-zip.png) |

**Quick selection.** One panel gets all 20 archives, and the right arrow
key is pressed for each next one without waiting for the preview. The
panel ends on the last archive
([macOS 26](aarch64-apple-darwin/corpus/corpus-quick-selection.png),
[macOS 15](x86_64-apple-darwin/corpus/corpus-quick-selection.png)). In this
run the extension also drew every archive it passed, so nothing was
dropped. No archive stayed open in the extension after the panel closed.

The check compares the SHA-256 of all 53 fixture files before and after:
none changed, and none was added.

## Open in ArcForge

Since `6c1681a1` the button opens the previewed file itself with
ArcForge, and ArcForge declares no URL scheme
([decision](../../../docs/decisions/native-preview-hosts.md#open-in-arcforge)).
That design was checked in the test VMs with System Integrity Protection
on, below. The hosted runs in this section tested the request URL it
replaced, and stay as that design's record: the clicks, the front
application and the timings carry over, the URL and the forged requests
do not. CI runs the check, without forged requests and with the URL-scheme
check, on every run.

The click on Open in ArcForge in Finder's panel and the forged requests
come from probe run
[48435462977](https://github.com/stokaro/arcforge/actions/runs/48435462977),
a push run of `probe/ql-open-11` at `7400f150`: the change's branch at
`928a0492`, where the URL carries the file's path, plus
`.github/workflows/quicklook-open-probe.yml`, which exists only on that
branch. Each target was packaged once with `cargo xtask package` on an
Apple silicon `macos-15` runner with the Apple silicon toolchain, as CI
packages both since #655 (`BUILD-INFO.json` names `7400f150`, not dirty),
signed ad hoc with hardened runtime, with the Xcode 26.3 macOS 26.2 SDK.
Two fresh runners per leg each ran the CI step's command twice:

```sh
python3 -B scripts/check_macos_quicklook.py --app ArcForge.app \
  --output DIR --automation --open-in-app
```

| Leg | Runner | Display | Cold open | Warm open |
| --- | --- | --- | --- | --- |
| `aarch64-apple-darwin` on macOS 15 | Apple silicon (arm64), macOS 15.8.3 (24H241) and 15.8.2 (24H232), images `macos-15-arm64` 20261207.0585.1 and 20261130.0572.1 | 1024 × 768 at 1× | 1.37 to 2.39 s | 0.97 to 1.25 s |
| `aarch64-apple-darwin` on macOS 26 | Apple silicon (arm64), macOS 26.7.3 (25G342) and 26.7.2 (25G332), images `macos-26-arm64` 20261207.0551.1 and 20261130.0538.1 | 1024 × 768 at 1× | 1.38 to 2.72 s | 1.11 to 1.20 s |
| `x86_64-apple-darwin` on Intel | Intel (x86_64), macOS 15.7.9 (24G830), image `macos-15` 20260824.0482.1 | 1920 × 1080 at 1× | 1.56 to 2.85 s | 1.06 to 1.14 s |
| `x86_64-apple-darwin` under Rosetta 2 | Apple silicon (arm64), macOS 15.8.2 (24H232), image `macos-15-arm64` 20261130.0572.1 | 1024 × 768 at 1× | 7.40 to 12.21 s | 1.06 to 1.45 s |

All 16 passes and all ten jobs passed: four passes per leg, each with a
cold and a warm open. The times run from the click to the moment ArcForge
held the file, without the two seconds it must keep holding it. Each
runner's first cold open was its slowest. A cold open under Rosetta 2
includes translating ArcForge at its first start; CI runs the x86_64 leg
that way since #655.

`csrutil status` reported System Integrity Protection disabled on all
eight runners (`system.txt` next to the captures), and their images grant
screen recording and accessibility in advance. This evidence therefore
says nothing about a Mac with SIP on and no prepared grants, and the
absence of App Data requests in the system logs proves nothing either;
[With System Integrity Protection on](#with-system-integrity-protection-on)
covers that case.
What it does show is the path the button takes: ArcForge no longer reads
the extension's container, which is what App Data protection guards; the
logs have no `lsopen` denial; and the only Apple events checks TCC logged
for the extension came once per extension process at its start, 68 or 69
per runner and none within three seconds of a hand-off. The extension has
no automation entitlement, so the hardened runtime refuses those without
asking, and Launch Services, not the extension, sends ArcForge the URL.

In every pass:

- the click went to the button the accessibility hit test named "Open in
  ArcForge" in the panel's window;
- the extension logged "handed the archive to ArcForge" for both clicks,
  and ArcForge, not a Launch Services alert, was the front application
  afterward;
- cold: ArcForge started once, came to the front, and held Cold Open.zip
  open, matched by device and inode; warm: the same process held Warm
  Open.tar.gz, let go of the ZIP and came to the front;
- the panel stayed on screen after the click and after Finder came back,
  and Escape closed it, with "preview closed" logged;
- the forged request opened nothing: `open` with exactly the URL the
  extension forms for Forged Open.zip, an archive that exists, once while
  ArcForge ran and once after it quit, so that the URL started it.
  ArcForge never held the archive, kept one process and showed no window
  for it (its window still showed Warm Open.tar.gz, and the ArcForge the
  URL started showed Untitled). The URL is the one the button sends, so
  only the sender check refused it;
- ArcForge quit when asked, both times, and nothing was killed.

The committed files, unaltered from runner 1, pass 1 of each leg, are in
[`aarch64-apple-darwin/open-in-arcforge/`](aarch64-apple-darwin/open-in-arcforge/)
(macOS 15),
[`aarch64-apple-darwin/open-in-arcforge-macos-26/`](aarch64-apple-darwin/open-in-arcforge-macos-26/),
[`x86_64-apple-darwin/open-in-arcforge/`](x86_64-apple-darwin/open-in-arcforge/)
(Intel) and
[`x86_64-apple-darwin/open-in-arcforge-rosetta/`](x86_64-apple-darwin/open-in-arcforge-rosetta/):

- `open-in-arcforge-cold-before.png`: the panel window before the click
  (window chrome, no shadow), with Open in ArcForge at the bottom right;
- `open-in-arcforge-cold-after.png`: the whole screen after the cold open:
  ArcForge in front, its menu bar, and its window titled Cold Open.zip with
  the archive's outline;
- `open-in-arcforge-warm-after.png`: the same window after the warm open,
  now Warm Open.tar.gz;
- `open-in-arcforge-cold-finder-again.png`: Finder in front again, with
  the Quick Look panel still showing Cold Open.zip over ArcForge;
- `report.json`, which writes the home folder as `~` and names no account,
  `BUILD-INFO.json` and `system.txt`.

Each image was reviewed at native size. The other passes' captures and
the warm "before" and "finder-again" frames, which show the same panel
for the TAR, stay in the run's artifacts while GitHub keeps them. On
macOS 26 Finder's panel has a capsule Uncompress button, a rounded Open in
ArcForge button and rounder corners, at the same 770 × 523 points, and
ArcForge's window has the macOS 26 toolbar, whose items sit in rounded
groups.

CI runs the same check on every run on macOS 15, in the
`aarch64-apple-darwin` native leg and in the `x86_64-apple-darwin` leg
under Rosetta 2. On main only, it also runs on macOS 26 in the Quick Look
macOS 26 ARM64 job, which takes the Apple silicon leg's package after the
native legs finish; pull requests skip that job.
Probe run
[48421308188](https://github.com/stokaro/arcforge/actions/runs/48421308188)
ran that job's text unchanged on a `macos-26` runner (image 20261130.0538.1)
with a package of `a4189769`; it passed in 9.1 minutes, 8.4 of them in the
check.

### With System Integrity Protection on

On 2026-12-10 the check ran in two disposable Tart clones of the test VM
images (see [macOS test VMs](../../../docs/development.md#macos-test-vms))
after System Integrity Protection was enabled in recoveryOS with full boot
security: macOS 15.7.7 (24G720) and 26.6.2 (25G83), arm64, 1920 × 1080 at
1×, light appearance, widgets hidden, a plain Silver desktop. `csrutil
status` reported SIP enabled before the check, and `bputil -d` in
recoveryOS showed Security Mode Full with SIP, Signed System Volume,
Kernel CTRR and Boot Args Filtering enabled (`recovery-bputil.png`). The
image grants the session that runs the check accessibility, screen
recording, Apple events and Full Disk Access, as the click and the
captures need. ArcForge and its extension held no grant: TCC had no entry
for them before each run. A script closed every notification banner
throughout the runs, so none covers a capture.

The package was built on an Apple silicon Mac from `6c1681a1`, the direct
open with the fix for #685, with `cargo xtask package --target
aarch64-apple-darwin` (`BUILD-INFO.json` names `6c1681a1`, not dirty),
signed ad hoc with hardened runtime, against the macOS 27.2 SDK. The
check ran as the CI step runs it, with `GITHUB_ACTIONS=true` and
`RUNNER_ENVIRONMENT=github-hosted` so that the click helper posts events.

Both VMs passed twice, all 29 Quick Look scenes and the reselect check
included. Cold opens took 1.08 and 1.12 s on macOS 15 and 1.57 and 1.25 s
on macOS 26; warm opens took 0.91 to 0.97 s. The installed ArcForge
declares no URL type, it quit when asked, and the logs have no `lsopen`
denial. No privacy prompt appeared. At its start ArcForge made the
requests in `tcc.log`: Full Disk Access, refused by policy, then Desktop,
Documents and Downloads, and a screen recording check, all answered
without a prompt.

The check's fixtures are in a temporary folder, so the same click also
ran on archives in ~/Downloads, which macOS protects, each from a fresh
install with ArcForge's TCC entries reset (`open-cases-report.json`):

| Case | macOS 15 | macOS 26 |
| --- | --- | --- |
| ZIP in a temporary folder, cold | 1.04 s | 1.23 s |
| gzip TAR in a temporary folder, warm | 0.97 s | 0.95 s |
| ZIP in Downloads, cold | 1.17 s | 1.15 s |
| gzip TAR in Downloads, warm | 0.86 s | 0.98 s |
| ZIP in Downloads, warm | 0.95 s | 0.94 s |
| gzip TAR in Downloads, cold | 1.12 s | 1.13 s |

Every case opened its archive in ArcForge in front, with no prompt and no
TCC entry for ArcForge afterward. Before the fix for #685 the gzip TAR in
Downloads raised "“ArcForge” would like to access files in your Downloads
folder", warm and cold, because ArcForge opened the folder to look for
files beside the archive; the ZIP did not.

Finder opens behave the same (`finder-open-after-report.json`). With
ArcForge as the default application for gzip files, Command-O on a gzip
TAR in Downloads opened it without a prompt, warm and cold, on both
systems. Command-O stands in for a double-click, since a scripted Finder
open fails in these VMs. Before the fix (macOS 15,
`finder-open-before-report.json`) both raised the Downloads prompt, and
the archive still opened after Don't Allow. `open -a ArcForge file` run as
a launchd job in the user's session, whose responsible process
`/usr/bin/open` holds no access to the file, raised the prompt and opened
nothing, before and after the fix. Small probe apps with AppKit's own
open-documents handler did the same, so that is how macOS treats such a
sender. On macOS 26 a new default application has to be confirmed, and
the script chose ArcForge.

The request URL that the direct open replaced passed the same check in
clones of both systems with a package of `5ad23433`: cold opens 1.14 to
1.66 s, warm 0.97 to 1.09 s. On an archive in Downloads (macOS 15) its
first click raised the Downloads prompt, because ArcForge opened the path
from the URL itself; after Don't Allow the archive did not open
("Operation not permitted").

A place pinned in Favorites inside a protected folder raises no prompt at
start either. When Files starts, ArcForge checks each pinned place with
`stat`. In two more clones made the same way (macOS 15.7.7 and 26.6.2),
ArcForge from the package of `6c1681a1` started with no grant and with
`~/Documents/Archives` pinned in its settings, as after a restart. Files
showed Archives below Desktop, Documents and Downloads. No prompt
appeared in 25 seconds, and TCC held no entry for ArcForge afterward
(`favorites-startup-report.json`, its stderr cut to the first line).
The later commits of this pull request do not change that check.

In the same two clones the check passed once more with a package of
`440c8526`, whose extension opens only an ArcForge.app that holds it in
`Contents/PlugIns` and that Launch Services lists under
`com.stokaro.arcforge`: all 29 scenes and the reselect check, cold opens
in 1.08 s (macOS 15) and 1.16 s (macOS 26), warm opens in 0.91 and
0.93 s, no URL type, and ArcForge quit when asked. An earlier build that
read the application's Info.plist from the extension's sandbox instead
failed both cold opens: the click opened nothing in 60 seconds, and the
extension logged no hand-over. These runs are not committed.

The committed files are in
[`aarch64-apple-darwin/open-in-arcforge-sip-on-macos-15/`](aarch64-apple-darwin/open-in-arcforge-sip-on-macos-15/)
and
[`aarch64-apple-darwin/open-in-arcforge-sip-on-macos-26/`](aarch64-apple-darwin/open-in-arcforge-sip-on-macos-26/):

- from the second pass of the check, the same four captures as above,
  `report.json`, `tcc.log` and `system.txt`;
- `open-in-arcforge-downloads-cold-after.png` and
  `open-in-arcforge-downloads-warm-after.png`: ArcForge in front with
  Direct Cold.zip and Direct Warm.tar.gz from Downloads, and no prompt;
- `open-cases-report.json`, the Finder reports and
  `favorites-startup-report.json`, which write the home folder as `~`,
  `BUILD-INFO.json`, and `recovery-bputil.png`, a crop of the recoveryOS
  Terminal.

The PNGs were compressed losslessly with oxipng. In ArcForge's window
Files shows Desktop, Documents and Downloads collapsed, with Downloads
selected: since #671 Files on macOS lists a protected folder only once
the user opens it. On macOS 15 the panel's title bar shows Quick Look's
own "Open with ArcForge" button, because an earlier probe in that clone
made ArcForge the default application for ZIP; on macOS 26 it shows
Archive Utility's Uncompress. Each image was reviewed at native size.

### Earlier runs

Before `928a0492` the extension wrote the path to a one-time request file
in its container and the URL named that file by a random token. Probe
runs of that design passed on the same kinds of runner:
[48338050585](https://github.com/stokaro/arcforge/actions/runs/48338050585)
(12 passes, Apple silicon and Intel),
[48347520575](https://github.com/stokaro/arcforge/actions/runs/48347520575)
(18 passes, adding Rosetta 2),
[48361253794](https://github.com/stokaro/arcforge/actions/runs/48361253794)
(12 passes, with the review's fixes) and
[48410192240](https://github.com/stokaro/arcforge/actions/runs/48410192240)
(six passes on macOS 26.7.2, the first runs of the button on macOS 26).
The design changed because reading another app's container can make App
Data protection ask the user on macOS 14 and later, which none of those
runs could show; see the
[decision](../../../docs/decisions/native-preview-hosts.md#open-in-arcforge).

The redesign was first run in disposable Tart VMs on the shared VM host
(macOS 15.7.7 24G720 and 26.6.2 25G83, arm64, 1920 × 1080), with a
package built from the uncommitted change against the macOS 27.2 SDK. One
pass each passed the cold and warm opens and both forged requests. These
VMs also have SIP off and prepared grants; they shortened the iteration
and are not evidence.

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

Frame 13 comes from `4e155506`, packaged the same way (SHA-256
`bbb5cd6d74f399895a998268540cb3394fae393f632a44a4d8a4b4cb9f2519d8`, also
accepted by `verify-package`) and drawn on the same Mac from a temporary
copy of the extension, removed afterward. That commit changes only how
the summary writes a size. Rendered from it, every other frame is
byte-identical to the committed one, again except frames 09 and 15 to 26,
so they stay as they were.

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
| [13 Partial](aarch64-apple-darwin/13-partial.png) | The first folders and "110 000 items, 0 bytes. Incomplete: 55 000 of 60 000 entries loaded because the preview limit was reached", truncated at the controls; the full line is the summary's expansion tooltip |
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

## Switch between two archives in one Quick Look panel

The free Apple silicon bundle from merged [PR #846](https://github.com/stokaro/arcforge/pull/846)
at `194b69f10` opened the synthetic `Trip Photos.zip` and `Sample.7z`
together through `qlmanage -p`. The shipped replay waits for the first
title, brings Quick Look forward, presses Right Arrow once, and checks
the second title in the same panel. The captures are unaltered 770 × 523
window images at 1× in light appearance. They include the native title
bar and omit its shadow.

| Scene | Quick Look window |
| --- | --- |
| First archive shown | [Trip Photos.zip](aarch64-apple-darwin/macos-15-panel-navigation/before-right-arrow.png) |
| One Right Arrow | [Sample.7z](aarch64-apple-darwin/macos-15-panel-navigation/after-right-arrow.png) |

[The initial main run](https://github.com/stokaro/arcforge/actions/runs/49383728138/job/151990353584)
on ARM64 macOS 15.8.3 (24H241) stayed on the first archive after the
keypress. [A dedicated replay](https://github.com/stokaro/arcforge/actions/runs/49401432086)
used the same package and OS build and switched archives. That replay also
passed all 29 format previews, close and reopen, Open in ArcForge, and
extension cleanup. The initial failure's cause is still undetermined.
[Replay workflow](https://github.com/stokaro/arcforge/blob/f98d4ef45b9a1f2dca67761c73225594a823f6fd/.github/workflows/probe-p2-846-quicklook-main.yml)
· [Report and original captures](https://github.com/stokaro/arcforge/actions/runs/49401432086/artifacts/16814266503)

## Open gaps

- Open in ArcForge is checked with ad hoc signatures only. Notarization
  with the `lsopen` exception has not run yet; it needs a signed release
  build.
- A Quick Look panel stays on screen after Open in ArcForge, behind
  ArcForge, until Escape closes it, as Finder leaves it for other apps'
  buttons.
- Increase Contrast is unverified, as above.
- The qlmanage stall is in Quick Look, not in ArcForge, and is started
  again rather than fixed. It was seen twice on Intel macOS 15 runners and
  once each on Apple silicon macOS 15 and macOS 26 runners, never in
  Finder; a second stall of the same preview still fails the check.
- With SIP on, an archive in a privacy-protected folder, such as
  Downloads, Desktop or Documents, opens from Open in ArcForge and from
  the Finder without a folder prompt, cold and warm; this was checked in
  the macOS 15 and 26 VMs, for ZIP and gzip TAR in Downloads only. An
  archive that needs another file from that folder, such as the next
  volume of a set, makes ArcForge read the folder, and macOS then asks for
  it; that case was not run. `open -a` from a process that holds no access
  to the file, such as a script run from a launchd job, also makes macOS
  ask, as for any application. CI's fixtures are in a temporary folder, so
  CI covers none of this.
- On the macOS 26 runners, ArcForge's toolbar shows dark marks along the
  second and third groups after a click or after Finder came back: dashed
  outlines in the worst frames, mostly in each runner's first pass (see
  [`open-in-arcforge-warm-after.png`](aarch64-apple-darwin/open-in-arcforge-macos-26/open-in-arcforge-warm-after.png)),
  short dark strokes or a few stray pixels in the rest. They are in all 16
  such captures of run 48435462977 and in 21 of 24 of run 48410192240.
  The macOS 15 captures have none, nor do the macOS 26
  [package captures](../../desktop-workspace/macos-26-layout/README.md),
  where a replay script starts ArcForge with portable preferences; those
  recorded other drawing corruption on the same runners. The macOS 26.6.2
  test VM showed none, with a package built against another SDK. The
  cause is not known: it may be how the runner's virtual display draws the
  toolbar's glass groups soon after ArcForge starts, or a fault in
  ArcForge's toolbar. The check does not judge the toolbar's drawing.
- Finder times start when `osascript` returns, not when Space is pressed,
  so they can understate the wait by a fraction of a second.
