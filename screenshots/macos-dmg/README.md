# macOS disk image install

Native evidence for the unsigned development disk image of
[#58](https://github.com/stokaro/arcforge/issues/58): the Finder window of the
mounted image, Gatekeeper's verdict on the copied app and the Open Anyway
path a user of the free download takes, the first launch, an archive opened
in the installed app, the CLI through a link, and what Launch Services and
Quick Look register through install, upgrade and uninstall. The free direct
download is the same kind of image, ad hoc signed and never notarized
([owner's decision](https://github.com/stokaro/arcforge/issues/61#issuecomment-7581041270)). The
[decision record](../../docs/decisions/macos-dmg.md) explains the choices and
the [release contract](../../docs/release.md#macos-development-disk-image) the
checks; [docs/install-macos.md](../../docs/install-macos.md) is what users
follow.

The disk image exists only for macOS. Windows and Linux bundles, their
installers and their evidence are unaffected by this change, so there are no
Windows or Linux scenes.

## Runs

The evidence comes from probe run
[48532416541](https://github.com/stokaro/arcforge/actions/runs/48532416541), a
push run of `probe/open-anyway-2` at `d767f7a3`: `main` at `218e8c31` with
this change's check (`scripts/check_macos_dmg_install.py`,
`scripts/macos_install_probe.swift` and their test, as committed) and
`.github/workflows/probe-open-anyway.yml`, a workflow that exists only on
that branch. It did not package: it took both images from CI run
[48498153848](https://github.com/stokaro/arcforge/actions/runs/48498153848)
of PR #658, built from `6f6dad63` (its merge of `d973619d` into `6ff42311`;
the app and image code equal `main` at `218e8c31`), not dirty,
`signature: ad-hoc`. Each of three jobs took the image for its architecture
on a fresh runner, the app of `main` at `6ff42311` (CI run
[48368188519](https://github.com/stokaro/arcforge/actions/runs/48368188519))
to upgrade from, and ran

```sh
python3 -B scripts/check_macos_dmg_install.py \
  --dmg "$image" --older-app "$OLDER_APP" --output "$RUNNER_TEMP/arcforge-dmg-install"
```

| Target | Runner | Display | Image SHA-256 |
| --- | --- | --- | --- |
| `aarch64-apple-darwin` | `macos-15`: Apple silicon (arm64), macOS 15.8.2 (24H232), image `macos-15-arm64` 20261130.0572.1 | 1024 × 768 at 1× | `26f5a087…5aa5ef` |
| `aarch64-apple-darwin` | `macos-26`: Apple silicon (arm64), macOS 26.7.2 (25G332), image `macos-26-arm64` 20261130.0538.1 | 1024 × 768 at 1× | `26f5a087…5aa5ef` |
| `x86_64-apple-darwin` | `macos-15-intel`: Intel (x86_64), macOS 15.7.9 (24G830), image `macos-15` 20260824.0482.1 | 1920 × 1080 at 1× | `b1d36bd0…80c510` |

`report.json` has the full image digests. Screen recording and
Accessibility were already granted to the runner's processes, and the
check did not change them. The appearance is the default light one,
switched to dark for the second window capture and back. Gatekeeper's
assessments were already on ("App Store & Known Developers"); the check
would turn them on otherwise, as it does in a test VM. The runner account
`runner` is an administrator that logs in automatically and holds the
volume's SecureToken; the check does not know its password (see Results and
Limits).

## Captures

Each runner's folder,
[`aarch64-apple-darwin/macos-15`](aarch64-apple-darwin/macos-15),
[`aarch64-apple-darwin/macos-26`](aarch64-apple-darwin/macos-26) and
[`x86_64-apple-darwin/macos-15-intel`](x86_64-apple-darwin/macos-15-intel),
holds its captures and `report.json`, the check's full record, including the
Accessibility text of every window met. Window captures are native windows
with their title bars, taken with `/usr/sbin/screencapture -x -o -l` by
window ID, without the shadow, at the display's 1× scale.

| Capture | Scene and readiness |
| --- | --- |
| `01-dmg-window-light.png` | The image, given the quarantine a browser gives a download, opened with DiskImageMounter; ready when Finder's window titled "ArcForge Unsigned" is on screen and its frame has not moved for 0.15 s |
| `02-dmg-window-dark.png` | The same window after System Events switched the appearance to dark |
| `03-gatekeeper-alert.png` | After the app was dragged onto Applications with the mouse and the image was ejected, the app opened with `open`; the alert window of CoreServicesUIAgent once its frame settled, two seconds after it appeared |
| `04-open-anyway-settings.png` | After Done, System Settings opened at Privacy & Security and the Open Anyway button scrolled into the middle of the pane; two seconds after it was there |
| `05-open-anyway-alert.png` | After Open Anyway was pressed, the alert of CoreServicesUIAgent, one second after it appeared |
| `06-open-anyway-password.png` | After Open Anyway was pressed in that alert, the prompt of `coreautha`, as it appeared, before anything was typed |
| `07-first-launch.png` | After the prompt was cancelled and the quarantine removed (see Results), the app opened; its first window three seconds after it appeared |
| `08-archive-open.png` | `photos.zip` opened with the running app; ready when a window's title names it, plus two seconds |
| `09-upgrade-replace.png` | In the upgrade, after the app was dragged from the new image onto Applications over the older build; Finder's question, one second after it appeared |
| `10-upgrade-gatekeeper-alert.png` | The upgraded copy opened with `open`; Gatekeeper's alert again, as in 03 |

`report.json` names the captures by their unnumbered names
(`dmg-window-light.png`, `gatekeeper-alert.png`, `open-anyway-settings.png`,
`installed-first-launch.png` and so on). The check also captured the whole
screen while each alert and the password prompt were up, the screen when
the prompt was cancelled, and the upgrade's Privacy & Security pane, alert
and prompt, which match 04 to 06; their recognized text is in
`report.json`, and they are not committed.

## Results

All three install jobs exited 0 with no failed requirement. Each
`report.json` has the details; the outcomes were the same on every runner
unless noted.

| Scene | Result |
| --- | --- |
| Baseline | 18 declared content types and one file of each extension: Archive Utility was the default for 11 types and their files; RAR, Zstandard, Zstandard TAR, Brotli, lzip, LZMA and zlib had no app; no ArcForge Quick Look extension registered |
| Clean install | The quarantined image opened in Finder with the window the `.DS_Store` describes: 640 × 400 points, 300 points above the bottom of the screen. The volume held exactly the six expected root entries. A mouse drag from the ArcForge icon to the Applications icon made Finder copy the app; the copy kept the download's quarantine with Finder's mark for a moved app (`0181`); `hdiutil detach` ejected the image |
| Gatekeeper | `spctl -a -t exec` rejected the copy (status 3). Opening it showed "“ArcForge” Not Opened" (03), Done and Move to Trash, Move to Trash the default; System Events clicked Done and the alert closed |
| Open Anyway | Privacy & Security showed "“ArcForge” was blocked to protect your Mac." with Open Anyway under "Allow applications from: App Store & Known Developers" (04). Pressing it showed "Open “ArcForge”?" with Move to Trash (the default), Open Anyway and Done (05). Open Anyway there brought `coreautha`'s prompt, 18 to 28 s after the check opened System Settings: "You are attempting to open an app that may cause harm to your Mac or compromise your privacy. Enter an administrator’s username and password to allow this.", with `runner` filled in, an empty password field, Cancel and OK (06); no Touch ID. The check does not know the runner's password and could not set one: `sudo sysadminctl -resetPasswordFor runner -newPassword -` answered "Operation is not permitted without secure token unlock.", and `dscl`'s `passwd`, as root, asked for the old password (`eDSAuthFailed`). The check pressed Cancel, recorded "administrator authentication not exercised", and removed the quarantine, which it records as its fallback. The account's SecureToken and the login keychain were unchanged afterwards |
| First launch | With the quarantine removed, the app started without any alert from /Applications, not translocated, as a native process (`arm64` on Apple silicon, `x86_64` on Intel), and showed its empty window (07); `photos.zip` opened in it (08) |
| CLI | Through a link in a private `bin` folder, with only that folder on `PATH`, outside any checkout: the version, then ZIP and 7z archives created, listed, tested and extracted, nine steps, all exit 0, extracted bytes equal |
| Registered | Every one of the 11 defaults unchanged and ArcForge added to the apps for every declared type and file; ArcForge became the default for the seven types no app claimed. One ArcForge Quick Look extension, from /Applications |
| Uninstall | Finder moved the app to the Trash. Already while it was there, Launch Services offered it for no type and no Quick Look extension was registered. After the trashed copy was deleted, every default and app list equaled the baseline. Left in `~/Library`: the Quick Look extension's folders in `Containers` and `Application Scripts`, and `com.stokaro.arcforge.plist`. The user's archives were unchanged |
| Upgrade | The app of `main` at `6ff42311`, copied to /Applications with `ditto` and launched with a settings file, was replaced by dragging ArcForge from the new image: Finder asked "A newer item named “ArcForge” already exists in this location. Do you want to replace it with the older one you’re copying?" (09; "newer" because `ditto` gave the older build the time it was unpacked), and Replace was pressed. The new copy was quarantined again (`0181`), and macOS refused it again (10). The same Open Anyway path, alert and password prompt followed, and the check again cancelled the prompt and removed the quarantine; the app then started. The installed files equaled the image's app (same `app_tree_sha256`), the settings were kept, and one Quick Look extension was registered, the new one |
| Upgrade uninstall | As Uninstall; `~/Library/Application Support/ArcForge` also stays, holding the settings file the check wrote for the older build. [docs/install-macos.md](../../docs/install-macos.md#uninstall) lists all of these |

## Design review

Each capture was inspected at its native size.

- **Window and chrome.** Finder's own window, titled "ArcForge Unsigned"
  with the ArcForge volume icon as its proxy icon. macOS 15 centers the
  title and macOS 26 leads with it beside larger window buttons; both are
  the system's. No toolbar, sidebar, path bar or status bar competes with
  the two icons. The frame is 640 × 400 points on every runner, as the
  `.DS_Store` says.
- **Proportions.** The two 128-point icons sit on one row, 150 points left
  and right of the center line, with the arrow between them and the two
  caption lines centered below. Nothing is clipped, and the margins match
  on both sides.
- **Typography.** Finder draws the icon labels in the system font at
  13 points, Finder's default. The caption is the system font at 13 points
  and the status line at 11 points, drawn into the background. They are
  crisp at the runners' 1× scale; the background also carries a 2× image,
  which no capture here shows (see Limits).
- **Contrast.** On white, the caption (#6E6E73) has 5.1:1, the status line
  the same color, and the arrow (#8E8E93) 3.3:1, enough for a graphic.
- **Dark appearance.** The title bar turns dark and the content stays
  white: Finder fills a window with a picture background with the
  `.DS_Store`'s background color in both appearances, as for every disk
  image with a picture background. A `.DS_Store` holds one picture, so
  there is no dark variant to offer; the colors are chosen for white.
- **Applications.** Finder draws the Applications folder with its alias
  arrow; on macOS 26 it is the new folder artwork.
- **Gatekeeper's alerts, System Settings and the password prompt** are
  macOS's own, captured so that
  [docs/install-macos.md](../../docs/install-macos.md) quotes them exactly.
  In the first alert macOS 15 puts Done and Move to Trash side by side and
  macOS 26 stacks Move to Trash above Done; in "Open “ArcForge”?" both
  stack Move to Trash, Open Anyway and Done. Move to Trash is the default
  button in both alerts, which is why the guide names the button to choose
  at each step. The Settings captures show the Security section scrolled
  into view, as a user sees it after scrolling.
- **First window and opened archive.** ArcForge's ordinary window, drawn as
  in the other macOS topics; these captures show that the copy in
  /Applications starts and opens an archive, not a new design.

## Test VM runs

Before the runners, the check ran in disposable test VMs
(`scripts/macos_test_vm.py` of #657, Tart on an Apple silicon Mac), macOS
15.7.7 (24G720) and 26.6.2 (25G83), arm64, System Integrity Protection off,
Gatekeeper's assessments off until the check turned them on. Gatekeeper
rejected the app there too, but with SIP off macOS started it without an
alert, so Open Anyway cannot be exercised in them; the check records that
and skips the path. The VMs served to read System Settings' Accessibility
tree, to find that it accepts AXScrollToVisible without scrolling (the
probe moves the pane's scroll bar instead), and to compare a mouse drag
with Finder scripting. They are not the evidence above.

## Limits

- macOS 11 to 14 are not tested: GitHub has no runners for them. The
  minimum rests on the linker's deployment target and the audit in the
  [decision record](../../docs/decisions/macos-dmg.md#minimum-macos).
- Intel is tested on macOS 15 only, the one Intel runner GitHub offers.
- All displays were at 1×, so the background's 2× image and Finder's
  Retina drawing of the window are not shown.
- Administrator authentication is not exercised. The prompt accepts only
  an administrator with a SecureToken: a probe that created a second
  administrator (runs 48524985017 and 48527098229) was rejected with
  LocalAuthentication's "OD password verification returned … Code=5100",
  and an earlier probe (run
  [48522364485](https://github.com/stokaro/arcforge/actions/runs/48522364485))
  that typed the runner's own password, which the check here does not have,
  saw the app start from /Applications 26 to 37 s after the check opened
  System Settings, not translocated, with the quarantine flags then `01c1`,
  start again without asking, and the upgraded copy, although the same
  build, ask again and pass the same way. That run's code is not in the
  repository.
- The runners have no Touch ID. Whether a Mac with Touch ID offers it in
  place of the password at step 06 is not tested.
- Finder scripting is not a user's copy. On the runners Finder's
  `duplicate` command gave the copy no mark for a moved app (`0081`), and
  after Open Anyway macOS ran it translocated, from a random read-only
  folder, so an earlier probe run failed. The check drags with the mouse
  instead and requires a launch from /Applications.
- The Open Anyway button stays for about an hour after a refused launch,
  as Apple's guide says; the check presses it within seconds and does not
  test the limit.
- CI runs the install check on main only, on macOS 15: with the aarch64
  image on Apple silicon, and since #570 with the universal image on Apple
  silicon and on Intel. Pull requests skip it (see
  [docs/release.md](../../docs/release.md#macos-development-disk-image)).
  The x86_64 image and macOS 26 are covered by probe runs like the one
  above, before a release.
- Launch Services keeps records whose path no longer exists, for the
  ejected volume and the emptied Trash. They name no file and open
  nothing; the check requires that no record names an existing copy other
  than the older build's unpacked source.
- The image and its app are unsigned (ad hoc), as the free download will
  stay. The paid direct download's Developer ID signature, notarization
  and its image are #61, and its install is not tested here.
