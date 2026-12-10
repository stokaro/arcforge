# macOS disk image install

Native evidence for the unsigned development disk image of
[#58](https://github.com/stokaro/arcforge/issues/58): the Finder window of the
mounted image, Gatekeeper's verdict on the copied app, the first launch, an
archive opened in the installed app, the CLI through a link, and what Launch
Services and Quick Look register through install, upgrade and uninstall. The
[decision record](../../docs/decisions/macos-dmg.md) explains the choices and
the [release contract](../../docs/release.md#macos-development-disk-image) the
checks; [docs/install-macos.md](../../docs/install-macos.md) is what users
follow.

The disk image exists only for macOS. Windows and Linux bundles, their
installers and their evidence are unaffected by this change, so there are no
Windows or Linux scenes.

## Runs

The evidence comes from probe run
[48437919485](https://github.com/stokaro/arcforge/actions/runs/48437919485), a push
run of `probe/dmg-58-1` at `c452a86b`: `feat/macos-dmg-58` at `0b66088a` plus
`.github/workflows/probe-dmg-58.yml`, a workflow that exists only on that
branch. Later commits on `feat/macos-dmg-58` leave the image, the app and
the check's scenes as they were: they change documentation and comments,
keep macOS-only constants out of the Windows build of xtask, make the check
refuse self-hosted runners, and add the CI job. Two jobs on
the Apple silicon `macos-15` runner packaged that commit
as CI does, one per target, with Xcode 26.3 (macOS 26.2 SDK), and ran

```sh
cargo xtask package --target "$TARGET"
cargo xtask verify-package --target "$TARGET"
cargo xtask verify-dmg --target "$TARGET"
```

The x86_64 job cross-compiles and runs its checks under Rosetta 2, as CI
does. Three install jobs then each took the image for their architecture on
a fresh runner, fetched the app of the latest green `main` CI run to
upgrade from (run [48368188519](https://github.com/stokaro/arcforge/actions/runs/48368188519),
commit `6ff42311`), and ran

```sh
python3 -B scripts/check_macos_dmg_install.py \
  --dmg "$image" --older-app "$OLDER_APP" --output "$RUNNER_TEMP/dmg-install"
```

| Target | Runner | Display | Image SHA-256 |
| --- | --- | --- | --- |
| `aarch64-apple-darwin` | `macos-15`: Apple silicon (arm64), macOS 15.8.2 (24H232), image `macos-15-arm64` 20261130.0572.1 | 1024 × 768 at 1× | `55175135…0114f` |
| `aarch64-apple-darwin` | `macos-26`: Apple silicon (arm64), macOS 26.7.2 (25G332), image `macos-26-arm64` 20261130.0538.1 | 1024 × 768 at 1× | `55175135…0114f` |
| `x86_64-apple-darwin` | `macos-15-intel`: Intel (x86_64), macOS 15.7.9 (24G830), image `macos-15` 20260824.0482.1 | 1920 × 1080 at 1× | `b7e34473…71e29f` |

`report.json` has the full image digests. The images' `BUILD-INFO.json`
and verify-dmg evidence name `c452a86b`, not dirty, `signature: ad-hoc`, minimum macOS 11.0; the x86_64 evidence
records the Apple silicon host with `"translation": "rosetta-2"`. The
package jobs ran on `macos-15-arm64` 20261207.0585.1 (aarch64) and
20261130.0572.1 (x86_64).

Screen recording was already granted to the runner's processes, and the
check did not change it. The
appearance is the default light one, switched to dark for the second window
capture and back. Gatekeeper's assessments were already on; the check would
turn them on otherwise, as it does in a test VM.

## Captures

Each runner's folder,
[`aarch64-apple-darwin/macos-15`](aarch64-apple-darwin/macos-15),
[`aarch64-apple-darwin/macos-26`](aarch64-apple-darwin/macos-26) and
[`x86_64-apple-darwin/macos-15-intel`](x86_64-apple-darwin/macos-15-intel),
holds its captures and `report.json`, the check's full record, with the
older build's run added as `older_build`. Window captures are native
windows with their title bars, taken with `/usr/sbin/screencapture -x -o -l`
by window ID, without the shadow, at the display's 1× scale.

| Capture | Scene and readiness |
| --- | --- |
| `01-dmg-window-light.png` | The image, given the quarantine a browser gives a download, opened with DiskImageMounter; ready when Finder's window titled "ArcForge Unsigned" is on screen and its frame has not moved for 0.15 s |
| `02-dmg-window-dark.png` | The same window after System Events switched the appearance to dark |
| `03-gatekeeper-alert.png` | After Finder copied the app to /Applications and the image was ejected, the app opened with `open`; the alert window of CoreServicesUIAgent once its frame settled, two seconds after it appeared |
| `04-first-launch.png` | After Done closed the alert and the quarantine was removed, so the app may start as after Open Anyway, the app opened again; its first window three seconds after the process started |
| `05-archive-open.png` | `photos.zip` opened with the running app; ready when a window's title names it, plus two seconds |

`report.json` names the captures by their unnumbered names
(`dmg-window-light.png`, `gatekeeper-alert.png`,
`installed-first-launch.png` and so on). The check also took whole-screen
captures while the alert was up, whose recognized text is in
`report.json`; they are not committed.

## Results

All three install jobs exited 0 with no failed requirement. Each
`report.json` has the details; the outcomes were the same on every runner
unless noted.

| Scene | Result |
| --- | --- |
| Baseline | 18 declared content types and one file of each extension: Archive Utility was the default for 11 types and their files; RAR, Zstandard, Zstandard TAR, Brotli, lzip, LZMA and zlib had no app; no ArcForge Quick Look extension registered |
| Clean install | The quarantined image opened in Finder with the window the `.DS_Store` describes: 640 × 400 points, 300 points above the bottom of the screen (at y 68 on the 768-point displays, 380 on the 1080-point one, counted from the top). The volume held exactly the six expected root entries. Finder copied the app to /Applications and the copy kept the download's quarantine; `hdiutil detach` ejected the image |
| Gatekeeper | `spctl -a -t exec` rejected the copy (status 3). Opening it showed "“ArcForge” Not Opened" (03); System Events clicked Done and the alert closed; `open` then reported error -128, canceled by the user |
| First launch | With the quarantine removed, the app started from /Applications as a native process (`arm64` on Apple silicon, `x86_64` on Intel) and showed its empty window (04); `photos.zip` opened in it (05) |
| CLI | Through a link in a private `bin` folder, with only that folder on `PATH`, outside any checkout: the version, then ZIP and 7z archives created, listed, tested and extracted, nine steps, all exit 0, extracted bytes equal |
| Registered | Every one of the 11 defaults unchanged and ArcForge added to the apps for every declared type and file; ArcForge became the default for the seven types no app claimed. One ArcForge Quick Look extension, from /Applications |
| Uninstall | Finder moved the app to the Trash. Already while it was there, Launch Services offered it for no type and no Quick Look extension was registered. After the trashed copy was deleted, every default and app list equaled the baseline. Left in `~/Library`: the Quick Look extension's container and `com.stokaro.arcforge.plist`. The user's archives were unchanged |
| Upgrade | The app of `main` at `6ff42311` (CI run [48368188519](https://github.com/stokaro/arcforge/actions/runs/48368188519)), copied to /Applications with `ditto` and launched with a settings file, was replaced by Finder from the new image. The installed files equaled the image's app (same `app_tree_sha256`), the settings were kept, the new app launched, and one Quick Look extension was registered, the new one |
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
- **Gatekeeper's alert** is macOS's own, captured so that
  [docs/install-macos.md](../../docs/install-macos.md) quotes it exactly.
  macOS 15 puts Done and Move to Trash side by side, macOS 26 stacks Move
  to Trash above Done; Move to Trash is the default button on both.
- **First window and opened archive.** ArcForge's ordinary window, drawn as
  in the other macOS topics; these captures show that the copy in
  /Applications starts and opens an archive, not a new design.

## Test VM runs

Before the runners, the same check ran in disposable test VMs
(`scripts/macos_test_vm.py` of #657, Tart on an Apple silicon Mac), on an
aarch64 image built on a developer Mac from the same app and image code:
macOS 15.7.7 (24G720) and
26.6.2 (25G83), arm64, System Integrity Protection off, Gatekeeper's
assessments off until the check turned them on. Both passed every
requirement. Gatekeeper rejected the app there too, but with SIP off macOS
started it without an alert, which is why the requirement is the verdict
and the alert is recorded where it appears. These runs helped write the
check; they are not the evidence above.

## Limits

- macOS 11 to 14 are not tested: GitHub has no runners for them. The
  minimum rests on the linker's deployment target and the audit in the
  [decision record](../../docs/decisions/macos-dmg.md#minimum-macos).
- Intel is tested on macOS 15 only, the one Intel runner GitHub offers.
- All displays were at 1×, so the background's 2× image and Finder's
  Retina drawing of the window are not shown.
- System Settings' Open Anyway was not clicked: the check removes the
  quarantine instead, which lets the app start without Gatekeeper's own
  override. Open Anyway and the confirmation macOS shows after it are not
  captured.
- CI runs the install check on main only, on Apple silicon macOS 15 with
  the aarch64 image; pull requests skip it (see
  [docs/release.md](../../docs/release.md#macos-development-disk-image)).
  The x86_64 image, macOS 26 and Intel are covered by probe runs like the
  one above, before a release.
- Launch Services keeps records whose path no longer exists, for the
  ejected volume and the emptied Trash. They name no file and open
  nothing; the check requires that no record names an existing copy other
  than the older build's unpacked source.
- The image and its app are unsigned (ad hoc). Signing, notarization and
  the release image are #61.
