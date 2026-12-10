# Quick Look extension lifecycle on macOS

Native evidence for the macOS half of
[#98](https://github.com/stokaro/arcforge/issues/98): what macOS does with
ArcForge's Quick Look extension when the free disk image is installed,
installed again, switched off and on in System Settings, broken by an
interrupted copy or a changed executable and repaired, upgraded and
uninstalled, while a test-only extension for ZIP and 7z competes with it.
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
ZIP gave the same answer in every case. "Off" is the competitor switched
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
- macOS 11 to 14 were not run: GitHub has no runners for them and the test
  VMs run 15 and 26. The install guide's route for them follows Apple's
  documentation, not a capture; the manual test #666 checks it.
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
