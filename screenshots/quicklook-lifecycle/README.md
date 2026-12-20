# Quick Look extension lifecycle on macOS

Native evidence for the macOS half of
[#98](https://github.com/stokaro/arcforge/issues/98): what macOS does with
ArcForge's Quick Look extension when the free disk image is installed,
installed again, switched off and on in System Settings, broken by an
interrupted copy or a changed executable and repaired, upgraded and
uninstalled, while a test-only extension for ZIP and 7z competes with it.
[macOS 12 to 14](#macos-12-to-14-666) follows the user's route of the
manual test #666 on releases GitHub has no runners for.
The [release contract](../../docs/release.md#quick-look-extension-lifecycle)
states the lifecycle every edition must show, and
[docs/install-macos.md](../../docs/install-macos.md#quick-look) is the
user's route.

These captures show System Settings' own sheet, not ArcForge's interface;
ArcForge draws nothing in this flow. The Quick Look extension exists only
on macOS: the Windows preview handler's lifecycle is the Windows half of
#98, and Linux has no preview extension, so there are no Windows or Linux
scenes here.

## Runs

The evidence comes from probe run
[48551393592](https://github.com/stokaro/arcforge/actions/runs/48551393592),
a push run of `probe/pv98-quicklook-lifecycle` at `2ff99cda`: this change at
`b4940404` plus `.github/workflows/probe-quicklook-lifecycle.yml`, a
workflow that exists only on that branch. It did not package: it took both
disk images from CI run
[48509217304](https://github.com/stokaro/arcforge/actions/runs/48509217304)
(push to `main` at `218e8c31`; this change adds no app or extension
code, and the extension's code and the package layout are unchanged on
`main` since), and the app to upgrade from from CI run
[48508240692](https://github.com/stokaro/arcforge/actions/runs/48508240692)
(`main` at `b5802301`), which was built before the disk image (#58) and
declares no document types. Each job took the image for its architecture
on a fresh runner and ran

```sh
python3 -B scripts/check_macos_quicklook_lifecycle.py \
  --dmg "$image" --older-app "$OLDER_APP" --output "$RUNNER_TEMP/evidence/lifecycle"
```

| Target | Runner | Desktop | Image SHA-256 |
| --- | --- | --- | --- |
| `aarch64-apple-darwin` | `macos-15`: Apple silicon (arm64), macOS 15.8.2 (24H232), image `macos15` 20261130.0572.1 | 1024 × 768 at 1× | `1c545be3…00a6ee` |
| `aarch64-apple-darwin` | `macos-26`: Apple silicon (arm64), macOS 26.7.3 (25G342), image `macos26` 20261207.0551.1 | 1024 × 768 at 1× | `1c545be3…00a6ee` |
| `x86_64-apple-darwin` | `macos-15-intel`: Intel (x86_64), macOS 15.7.9 (24G830), image `macos15` 20260824.0482.1 | 1920 × 1080 at 1× | `ec0d3bb4…72434b0` |

All three jobs exited 0 with no failed requirement. The appearance was the
default light one. Gatekeeper's assessments were already on, so the check
did not change them. An earlier run of the same check at `37ded0fb`
([48547861385](https://github.com/stokaro/arcforge/actions/runs/48547861385))
failed one requirement on every runner: it expected Open With to offer the
older app, which declares no document types. `b4940404` expects that only
of a build that declares them; every other requirement passed there too,
and its choices of extension are in the selection table below.

## Captures

Each runner's folder holds four captures of System Settings and
`report.json`, the check's full record:
[`aarch64-apple-darwin/macos-15`](aarch64-apple-darwin/macos-15),
[`aarch64-apple-darwin/macos-26`](aarch64-apple-darwin/macos-26) and
[`x86_64-apple-darwin/macos-15-intel`](x86_64-apple-darwin/macos-15-intel).
The captures are the System Settings window with its title bar, taken with `/usr/sbin/screencapture -x -o -l` by window ID, without the
shadow, at the display's 1× scale, while the Quick Look sheet was open:
General → Login Items & Extensions → Extensions, By Category on macOS 26,
then the info button of the Quick Look row.

| Capture | Scene and readiness |
| --- | --- |
| `01-settings-before-off.png` | The sheet as it opened in the disable scene, ArcForge at the default election; ready when the ArcForge switch was found through Accessibility |
| `02-settings-off.png` | The same sheet after the switch was pressed: once on macOS 26; on macOS 15, where the switch showed off at the default, twice (on, then off) |
| `03-settings-before-on.png` | The sheet as it opened in the enable scene, ArcForge switched off (`-`) |
| `04-settings-on.png` | The same sheet after the switch was pressed once; ArcForge on (`+`) |

`report.json` names them `disable-settings-before.png`,
`disable-settings-after.png`, `enable-settings-before.png` and
`enable-settings-after.png`. The check also captured the screen once
Gatekeeper's alert came up and after the first open; the alert is the one in
[the disk image evidence](../macos-dmg/README.md), and the second shows only
the desktop (on Intel still with that alert, which the check answered
later), so neither is committed. No notification of the added extension
was on screen in those captures.

## Results

The outcomes were the same on every runner unless noted. "Served" means
the Quick Look host launched that extension (RunningBoard's line in the
host's log) and the extension logged that it showed the file; for
ArcForge's, `lsof` also showed the process running the installed
executable's inode.

| Scene | Result |
| --- | --- |
| Baseline | No ArcForge registration. The test competitor, registered from `~/Applications`, served ZIP and 7z |
| Clean install | Finder copied the app from the quarantined image. Before the app was opened: no registration, and the TAR got the generic preview. The first open brought Gatekeeper's "“ArcForge” Not Opened" alert; Done was pressed, and still no registration. On Intel a "Verifying “ArcForge”…" window came first; the check at `b4940404` took it for the alert, so that report records the app as running at that moment and the alert as answered during the next preview. The check now waits past that window. With the quarantine removed, as Open Anyway leaves it, the app was opened once: one registration, from `/Applications/ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex`, version 0.1.0, default election. ArcForge served the TAR. Other Quick Look extensions unchanged; the default app of every format another app opened unchanged, and ArcForge the default for the seven formats no app opened; Open With offered the installed copy only |
| Install twice | Finder's Replace dropped the registration: none until the app was opened, then one, from /Applications. The TAR ran the new copy's executable (a new inode) |
| Disable | The System Settings switch turned ArcForge off (`-`); `pluginkit -e ignore` then left `-` as well. The TAR got no extension at all; the competitor served ZIP and 7z. Replacing the app while it was off kept `-` |
| Enable | The switch turned it on (`+`), `pluginkit -e use` left `+`; ArcForge served the TAR again |
| Interrupted copy | The installed app replaced by a copy without the extension's executable and without the app's seal: the registration stayed, pointing at the missing executable, on Apple silicon; on Intel, and on all three runners in the earlier run, there was none at all. `codesign --verify --deep --strict` reported "invalid resource directory"; Quick Look launched nothing for the TAR. Replace from the image and one open: one registration, `codesign` valid, ArcForge served the TAR |
| Damaged extension | One byte of the extension's executable changed: the registration stayed, `codesign` reported "invalid signature (code or signature have been modified)" in the subcomponent `ArcForgeQuickLook.appex`, and Quick Look launched nothing. The same repair recovered it |
| Upgrade | The older app, copied with `ditto` and opened, had one registration and served the TAR from its own executable; Open With offered it for nothing, since it declares no document types. Replace from the image: no registration until the new app was opened, then one, version 0.1.0, the new executable; Open With offered the installed copy |
| Uninstall | Finder moved the app to the Trash; already while it was there no registration was left. After the Trash was emptied: no registration, other extensions as in the competitor's baseline, default apps as in the first baseline, and Open With offered no copy. On Apple silicon, Launch Services kept one record of a translocated mirror from the refused first open, under `/private/var/folders/…/AppTranslocation/`; that path no longer exists, and the check records such records without failing |
| Install and uninstall again | The election `+` chosen in Enable was still there on reinstall: macOS keeps it by identifier. Uninstall as before |
| Competitor removed | Every Quick Look extension as in the first baseline |

## Which extension served ZIP and 7z

Both extensions on, at the elections the scene left: what the host
launched for `Lifecycle.zip` in `qlmanage`. 7z and Finder's Space on the
ZIP gave the same answer in every case but the one marked on macOS 12,
where Finder launched neither extension. "Off" is the competitor switched
off with `pluginkit -e ignore`, a required scene; "default" is the
competitor set back to the default election after it.

| Run | Clean install | Install twice | After enable (`+`) | Competitor re-registered | Competitor off | Competitor default |
| --- | --- | --- | --- | --- | --- | --- |
| 48551393592 macOS 15 arm64 | competitor | competitor | competitor | competitor | ArcForge | competitor |
| 48551393592 macOS 26 arm64 | competitor | competitor | competitor | competitor | ArcForge | competitor |
| 48551393592 macOS 15 Intel | competitor | competitor | ArcForge | ArcForge | ArcForge | competitor |
| 48547861385 macOS 15 arm64 | ArcForge | ArcForge | competitor | competitor | ArcForge | ArcForge |
| 48547861385 macOS 26 arm64 | competitor | competitor | competitor | competitor | ArcForge | competitor |
| 48547861385 macOS 15 Intel | competitor | competitor | competitor | competitor | ArcForge | competitor |
| Test VM macOS 15.7.7 (run 2) | competitor | competitor | competitor | competitor | ArcForge | competitor |
| Test VM macOS 15.7.7 (run 3) | competitor | competitor | ArcForge | ArcForge | ArcForge | competitor |
| Test VM macOS 26.6.2 (run 2) | ArcForge | competitor | competitor | competitor | ArcForge | ArcForge |
| Test VM macOS 12.5.1 | ArcForge | competitor | competitor | ArcForge (Finder: neither) | ArcForge | ArcForge |
| Test VM macOS 13.7.4 | ArcForge | ArcForge | ArcForge | competitor | ArcForge | ArcForge |
| Test VM macOS 14.8.7 | competitor | ArcForge | ArcForge | competitor | ArcForge | competitor |

Neither install order, registration time, ArcForge's own `+` nor
re-registering the competitor decided the choice on every machine.
Switching the other extension off gave both formats to ArcForge
everywhere, which is what the install guide tells a user to do.

## Test VM runs

Before the runners, the check ran in disposable test VMs
(`scripts/macos_test_vm.py` of #657), macOS 15.7.7 (24G720) and 26.6.2
(25G83), arm64, 1920 × 1080, with an aarch64 image built locally from this
branch (the app as on `218e8c31`) and that build's own app as the older
one. The VMs start with Gatekeeper's assessments off, and then macOS ran
the quarantined copy translocated, without an alert, and Finder could not
replace the running copy. That is why the check turns the assessments on
and requires the app to start from /Applications. With them on, macOS
refused the first open with the same alert as on the runners, and the
translocated Launch Services record it leaves showed up there first; the
check records such a record, whose path no longer exists, without failing.
The VMs served to find the System Settings route through Accessibility
(By Category on macOS 26, the switch at the default on 15, AXPress rather
than a click) and to compare the two routes. The last macOS 15 run, with
the check of `d5384530`, passed; the macOS 26 run used the check before the
translocation fix and failed only on that record. Their screen captures
show the host's desktop widgets and are not committed. Turning Gatekeeper
back off at the end failed on both (`spctl --master-disable` returned 1),
which the report records.

## macOS 12 to 14 (#666)

The manual test [#666](https://github.com/stokaro/arcforge/issues/666)
gives the user's route on the releases GitHub has no runners for. It ran in
disposable test VMs (`scripts/macos_test_vm.py`) on Apple silicon, one
fresh clone per release, with `scripts/check_macos_quicklook_user_route.py`.
That script follows the issue's ten steps as a user does: Safari, Finder,
Gatekeeper's alert and System Settings or System Preferences, through
Accessibility actions and posted mouse events. It runs the issue's commands
and saves their output under the issue's file names, with the home folder
written as `~`.

The image was the free development disk image
`arcforge-0.1.0-dev-aarch64-apple-darwin-free-unsigned.dmg` (SHA-256
`f8946219…3d804f`), from the artifact `arcforge-aarch64-apple-darwin` of
CI run [50488198367](https://github.com/stokaro/arcforge/actions/runs/50488198367),
a push to `main` at `6f9b7e79`. Each run was

```sh
python3 scripts/macos_test_vm.py run 14 \
  --put arcforge-0.1.0-dev-aarch64-apple-darwin-free-unsigned.dmg:dist \
  --put scripts --get out -- \
  'ARCFORGE_DISPOSABLE_MAC=1 python3 -B scripts/check_macos_quicklook_user_route.py \
     --dmg dist/arcforge-0.1.0-dev-aarch64-apple-darwin-free-unsigned.dmg --output out'
```

| Folder | macOS | Python | Result |
| --- | --- | --- | --- |
| [`aarch64-apple-darwin/macos-12`](aarch64-apple-darwin/macos-12) | 12.5.1 (21G83), arm64 | 3.8.9 | every expectation met |
| [`aarch64-apple-darwin/macos-13`](aarch64-apple-darwin/macos-13) | 13.7.4 (22H420), arm64 | 3.13.7 | every expectation met |
| [`aarch64-apple-darwin/macos-14`](aarch64-apple-darwin/macos-14) | 14.8.7 (23J520), arm64 | 3.14.7 | every expectation met |

The VMs had a 1920 × 1080 display at 1× in the light appearance, System
Integrity Protection off and Gatekeeper's assessments on (`spctl --status`:
"assessments enabled"), which is the default. The runs took 3.5 to 4.5
minutes each.

How the image got its quarantine: GitHub serves an artifact only to a
signed-in user, and the VMs are not signed in. The script therefore made a
ZIP of the image with `ditto -c -k --sequesterRsrc`, as an artifact is a
ZIP, served it with Python's `http.server` on 127.0.0.1 and opened its URL
in Safari. Safari asked "Do you want to allow downloads on “127.0.0.1”?";
the script chose Allow. Safari unpacked the ZIP itself, since "Open “safe”
files after downloading" is on by default, within 4 seconds. In an earlier
macOS 14 run the image stayed for about 100 seconds inside Safari's
`.download` folder before it appeared; the script waits up to 5 minutes.
The image in Downloads carried
`com.apple.quarantine` `0083;…;Safari;…`, and Launch Services' quarantine
database had that event with the agent `com.apple.Safari`
(`step-02-quarantine.txt`). The page came from 127.0.0.1, not from
github.com, which the alerts do not show: they name Safari only.

The script dragged ArcForge onto Applications in the image's Finder window
with posted mouse events, and the installed copy carried `0183;…;Safari;…`.
An AppleScript copy by Finder, tried while preparing the script, kept
`0083`; macOS then ran that copy translocated, and a translocated app
registers no Quick Look extension. For Control-click → Open the script
opened ArcForge's context menu in the Applications window with
Accessibility's AXShowMenu, the menu a Control-click shows, and pressed
Open. The issue's `log show` runs as `/usr/bin/log`, because `log` is a
shell builtin in zsh.

### Results on macOS 12 to 14

| Step | #666 expects | macOS 12.5.1 | macOS 13.7.4 | macOS 14.8.7 |
| --- | --- | --- | --- | --- |
| 3. Before the first open | No registration, generic preview | As expected | As expected | As expected |
| 4. Control-click → Open | Gatekeeper's alert; Open | "macOS cannot verify the developer of “ArcForge”. Are you sure you want to open it?", Open and Cancel, Cancel the default; Open chosen. The app ran from /Applications | Same | Same |
| 5. After the first open | One registration from /Applications, the app's version; ArcForge's outline; a `showing request` line | One, no mark, 0.1.0, `/Applications/ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex`; the outline of `sample.tar`; one line; `codesign` valid | Same | Same |
| 6. Off | `-`, generic preview, no new line | System Preferences → Extensions → Quick Look; the check box was on at the default; one press; `-`; as expected | System Settings → Privacy & Security → Extensions → Quick Look, which read "Not Enabled"; the check box was clear at the default while Quick Look used ArcForge, so it was selected and cleared; `-`; as expected | The same route as 13; the check box was on at the default; one press; `-`; as expected |
| 7. On | `+`, ArcForge's preview | `+`; outline and a new line | Same | Same |
| 8. Install again | One registration after the open, from /Applications; ArcForge's preview | Finder asked to replace (“…with the one you’re moving?”); Replace. No registration before the open. The open asked only "“ArcForge” is an app downloaded from the Internet. Are you sure you want to open it?"; Open. Then one registration, `+`, and the outline | Same, the question ending “…you’re copying?” | Same as 13 |
| 9. Uninstall | No registration, generic preview, no change to other extensions | As expected; `diff baseline.txt after.txt` empty | Same | Same |
| 10. Reinstall, uninstall | Record the mark | `+` remained; the second uninstall as in 9 | Same | Same |
| Notification | Record it, or that there was none | None from ArcForge 6 seconds after each open | None from ArcForge; the screen showed the Tart guest agent's "Background Items Added" | None |

While Gatekeeper's alert of step 4 was up, `ps` already listed ArcForge's
process from /Applications; after Open the same process ran on.

| Capture | What it shows |
| --- | --- |
| `step-03-preview.png`, `step-06-preview.png`, `step-09-preview.png` | Finder's Quick Look panel with the generic preview |
| `step-05-preview.png`, `step-07-preview.png`, `step-08-preview.png` | The panel with ArcForge's outline of `sample.tar` |
| `step-04-alert.png`, `step-08-alert.png` | Gatekeeper's alert of the first open, and the question of the open after Replace |
| `step-04-notification.png`, `step-08-notification.png`, `step-10-notification.png` | The top right corner of the screen 6 seconds after each open |
| `step-06-extensions.png` | The Extensions list before Quick Look was chosen |
| `step-06-settings-before.png`, `step-06-settings-after.png` | ArcForge's check box before and after step 6; on macOS 13 also `step-06-settings-between.png`, selected |
| `step-07-settings-before.png`, `step-07-settings-after.png` | The same for step 7 |
| `step-08-replace.png` | Finder's question before it replaced the installed app |

The window captures were taken with `screencapture -x -o -l` by window ID,
without the shadow; the notification corner with `screencapture -R`. The
Quick Look panel is Finder's window, so its captures have no title bar.
`summary.json` records what each step observed beside what the issue
expects.

[The install guide](../../docs/install-macos.md#quick-look) now gives
these routes for macOS 12 to 14. The first macOS 13 run pressed nothing
in step 6, because the check box was already clear, and failed there:
Quick Look kept using ArcForge. That is how the macOS 13 default was
found; the script and the guide now select the check box before clearing
it.

### The lifecycle check on macOS 12 to 14

`scripts/check_macos_quicklook_lifecycle.py` now also knows the Extensions
list of macOS 12 to 14, and ran once per release in fresh clones on the
same image, without an older app to upgrade from:

```sh
python3 scripts/macos_test_vm.py run 13 \
  --put arcforge-0.1.0-dev-aarch64-apple-darwin-free-unsigned.dmg:dist \
  --put scripts --get out -- \
  'ARCFORGE_DISPOSABLE_MAC=1 python3 -B scripts/check_macos_quicklook_lifecycle.py \
     --dmg dist/arcforge-0.1.0-dev-aarch64-apple-darwin-free-unsigned.dmg --output out'
```

All three exited 0 with no failed requirement, in 8.5 to 9.5 minutes each;
on macOS 12 under Apple's Python 3.8.9. Each folder holds `report.json`
and the four captures of the Quick Look list named as for macOS 15 and 26
(`01-settings-before-off.png` to `04-settings-on.png`), with the
competitor's check box beside ArcForge's. Where the outcome differed from
the table of the runners above:

- Clean install: the check opens the app the way a double-click does, and
  macOS 12 to 14 refused it with "“ArcForge” cannot be opened because it
  is from an unidentified developer." and "macOS cannot verify that this
  app is free from malware.", with OK only; the check pressed OK. No
  registration followed until the quarantine was removed and the app
  opened.
- Disable: on macOS 13 the check box was clear at the default election,
  as for the competitor, so the check pressed it twice (on, then off); on
  12 and 14 once.
- Interrupted copy: the registration stayed, pointing at the missing
  executable, on 13 and 14; on 12 there was none, as on Intel.
- Uninstall: on macOS 14 Launch Services kept one record of a translocated
  mirror from the refused first open, as on Apple silicon macOS 15 and 26;
  12 and 13 kept none.
- `afc quicklook status` in the disabled state told the user to turn the
  extension on in System Settings > General > Login Items & Extensions,
  with only a hint for 13 and 14. That build predates the fix that names
  System Preferences > Extensions > Quick Look for macOS 11 and 12.

## Limits

- Only the free edition's ad hoc signed disk image was installed. The
  Developer ID signed and notarized direct download (#61) and the Mac App
  Store edition (#635) have no native run: their activation, update and
  removal are not verified. The release contract lists what each must
  show, and the manual tests #667 and #668 give the steps for when those
  editions exist.
- Which of two enabled extensions macOS uses for a shared type is
  recorded, not predicted: the runs show no rule that holds on every
  runner. Only the remedy, switching the other extension off, is required.
- The competitor is a minimal test extension, not a real archive app such
  as BetterZip; another app's extension might differ in what it declares.
  The manual test #669 checks one.
- macOS 12 to 14 ran in test VMs with System Integrity Protection off,
  not on a Mac with it on, and an Accessibility action stood in for each
  click and the Control-click. The image came from a local server, not
  from github.com.
- macOS 11 was not run: Apple's Virtualization framework runs macOS
  guests from 12 on, and no Intel Mac was available, so neither macOS 11
  nor any Intel route of #666 has a run. The install guide's macOS 11
  route follows Apple's documentation.
- The notification corner was captured once, 6 seconds after each open;
  a notification that came later would not be in it.
- The check stands in for Open Anyway by removing the quarantine, so the
  first open of each copy is not the free edition's full route;
  [the disk image check](../macos-dmg/README.md) covers that route.
- The interrupted copy is made by the check (a copy without the
  extension's executable and the app's seal), not by stopping a real
  Finder copy, and the damaged extension by changing one byte.
- The older app and the image are both version 0.1.0, so the upgrade
  tells the copies apart by their executables' inodes, not by version.
- No notification of the added extension was captured on the runners;
  the install guide says macOS "may" show it, from the test VMs, where it
  appeared for the test extension.
- CI runs the check on main only, on Apple silicon macOS 15 with the
  aarch64 image; macOS 26 and Intel are covered by probe runs like this
  one, before a release.
- Captures are at 1× on the runners; no 2× capture was taken.
