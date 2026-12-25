# macOS disk image, installation and file types

Decided 2026-12-09 for [#58](https://github.com/stokaro/arcforge/issues/58),
the unsigned part. Developer ID signing and notarization of the image are
[#61](https://github.com/stokaro/arcforge/issues/61), for the paid direct
download only: on 2026-12-10 the owner decided that the free direct
download stays ad hoc signed and is never notarized
([#61 comment](https://github.com/stokaro/arcforge/issues/61#issuecomment-7581041270)).
The packaging contract
is in [docs/release.md](../release.md#macos-development-disk-image); the
install, upgrade and uninstall routes users follow are in
[docs/install-macos.md](../install-macos.md).

## Summary

| Question | Decision |
| --- | --- |
| Image layout | ArcForge.app and a link to /Applications in a 640 × 400 point icon view, 128-point icons, a background with an arrow and a caption, written as a `.DS_Store` by xtask, never by Finder |
| Image format | HFS+, compressed with LZFSE (`ULFO`), unencrypted, not signed until #61 |
| Architectures | One image per architecture, matching the per-architecture ZIPs, and since #570 a universal image for users who do not know their Mac's processor |
| Minimum macOS | 11.0 on both architectures, published in both Info.plist files and enforced as the linker's deployment target |
| File types | ArcForge declares every type it previews as a document type at rank `Alternate`, so it is offered in Open With where macOS allows it and never displaces another app's default |
| CLI on macOS | Standalone CLI inside the app with optional per-user and system links in the application menu |
| Unsigned status | Said by the image's file name, volume name and window, and checked by the evidence |
| Gatekeeper | The free download and development images are opened with Open Anyway in System Settings, after every download, update included; the install check goes through it up to the administrator prompt |

## Image layout

The window is the familiar drag-to-install layout: the app on the left, the
Applications folder on the right, an arrow between them and the caption
"Drag ArcForge to the Applications folder." The second line, "Unsigned
development build · not notarized by Apple", keeps a development image from
being mistaken for a release. The background is drawn by
[scripts/generate_dmg_background.swift](../../scripts/generate_dmg_background.swift)
on a transparent canvas; it is one TIFF with 1x and 2x images, so it stays
sharp on Retina displays. Finder fills the window under the picture with
the white the `.DS_Store` names, in dark appearance too (macOS 15 and 26),
as for any disk image with a picture background, while the title bar
follows the appearance. The colors are chosen for white: the arrow in the
system gray (3.3:1, enough for a graphic) and the caption in a darker gray
(5.1:1, readable at 11 points). The toolbar, sidebar, path bar and status
bar are hidden. The window opens 300 points above the bottom of the screen,
below the menu bar on a 768-point display. The mounted volume shows the
ArcForge icon.

Finder reads the layout from the volume's `.DS_Store`. The common tools write
it by scripting Finder with AppleScript on the build machine (create-dmg) or
need Python packages (dmgbuild). Scripting Finder needs an interactive
session and privacy approval and leaves Finder's state on the build Mac.
xtask writes the store itself: a buddy-allocated B-tree with the window,
icon view and icon position records, the view settings as binary property
lists, and an alias record for the background picture
([`xtask/src/package/dmg`](../../xtask/src/package/dmg.rs)). The alias names
catalog IDs and dates of the built volume, so the store is written after the
image is attached read-write, without Finder, and `verify-dmg` writes it
again from the attached read-only image and requires the same bytes. The
format was checked against the MIT-licensed Python packages `ds_store` 1.3.4
and `mac_alias` 2.2.4, used only as a local reference; no code was copied.

HFS+ rather than APFS: Finder resolves the background alias by HFS+ catalog
IDs, every supported macOS reads HFS+ images, and the read-only compressed
image gains nothing from APFS. LZFSE (`ULFO`), which macOS has read since
10.11, is the middle ground between size and the time a user waits while
Finder copies the app. Measured on the macOS 15 runners in probe run
48429564807, attaching each format read-only, reading the whole app and
detaching:

| Format | aarch64 image | Read | x86_64 image | Read |
| --- | --- | --- | --- | --- |
| `UDZO` (zlib) | 38.1 MB | 0.34 s | 41.4 MB | 0.65 s |
| `ULFO` (LZFSE) | 35.5 MB | 0.59 s | 37.9 MB | 0.54 s |
| `UDBZ` (bzip2) | 34.5 MB | 2.17 s | 36.4 MB | 4.46 s |
| `ULMO` (LZMA) | 27.7 MB | 1.43 s | 31.2 MB | 2.19 s |

LZMA would save 7 to 8 MB of download and costs one to two seconds more on
every copy and every verification. The owner kept LZFSE on 2026-12-10; the
format is one constant in `xtask/src/package/dmg.rs` if that balance
changes.

`hdiutil` builds and checks the image. macOS 27 marks `hdiutil attach`,
`detach` and `imageinfo` deprecated in favor of `diskutil image` and
`diskutil eject`, and still runs them; macOS 15 and 26 print no warning.
`diskutil image` already exists on macOS 15, the oldest build host, so
moving xtask to it is a follow-up that does not affect users.

The image holds nothing else: no README, licenses or loose CLI. A hidden
`.fseventsd` folder holds only an empty `no_log`: without it fseventsd
wrote its event log onto the build volume when it was detached, on the
GitHub runner (probe run 48420447775). The app
carries its notices in `Contents/Resources`, and the ZIP keeps the portable
layout for those who want it.

## Images per architecture and a universal one

Until #570 there was one image per architecture and no universal app. Now
`cargo xtask package-universal` merges both bundles into one, and it goes
into the same image layout. The per-architecture images stay:

- Each native job builds, tests and verifies its own bundle, and the
  universal one is made from exactly those. It is compared with them slice
  by slice, so their evidence stays meaningful.
- The universal image is about as large as both others together. A user who
  knows the Mac's processor can take the smaller one.

An earlier reason against a universal app is gone: the Quick Look button of
#656 was going to compare the sender's code directory hash with the copy on
disk, and a universal executable has one such hash per architecture. The
button now [opens the file directly](native-preview-hosts.md#open-in-arcforge),
and ArcForge checks no sender. Code that reads a signature later must pick
the running slice.

[docs/release.md](../release.md#universal-macos-bundle) describes the merge
and its checks.

## Minimum macOS

The minimum is 11.0 on both architectures, the oldest macOS that runs on
Apple silicon. It is not a guess:

- the linker records it: `cargo xtask package` builds with
  `MACOSX_DEPLOYMENT_TARGET` from `release/targets.json`, and the packager
  and the release gate require every executable's `LC_BUILD_VERSION` to name
  exactly that version (Rust's own default for x86_64 is 10.12);
- the code needs it: an audit of the AppKit, Foundation, Quick Look and
  UniformTypeIdentifiers calls in `crates/platform-macos`,
  `crates/quicklook-macos`, the desktop app and its macOS dependencies
  against the availability attributes in the macOS 27.2 SDK found no
  unguarded call newer than 11.0. UniformTypeIdentifiers, `UTType`,
  NSSearchToolbarItem, the window toolbar style and NSTableView styles are
  11.0 and are used unguarded; newer calls (the macOS 12 Open With
  query, the macOS 26 and 27 toolbar, icon and menu adjustments) are
  behind `objc2::available!` checks. The Quick Look extension is view-based
  (10.15), not data-based (12.0);
- every library an executable loads is in macOS's own locations
  (`/usr/lib`, `/System/Library`), which the packager checks; the
  location does not tell which release added a framework, so the list
  was checked by hand: the newest frameworks the executables link are
  UniformTypeIdentifiers (macOS 11) and QuickLookThumbnailing (10.15),
  per the load commands recorded in probe run 48429564807.

GitHub offers macOS 15 and 26 runners. The install check ran on macOS 15.8
and 26.7 on Apple silicon and on macOS 15.7 Intel; see
[the evidence](../../screenshots/macos-dmg/README.md). On Apple silicon
macOS 12.5.1, 13.7.4 and 14.8.7, test VMs downloaded the image with
Safari, dragged ArcForge to Applications, opened it with Control-click →
Open and used its Quick Look extension
([#666 evidence](../../screenshots/quicklook-lifecycle/README.md#macos-12-to-14-666)).
Not tested: macOS 11, and Intel before macOS 15. BetterZip
6 requires macOS 13.5 ([macitbetter.com](https://macitbetter.com/)).

## Where the install is checked

The owner decided on 2026-12-10: CI runs the install check on main only,
on one Apple silicon `macos-15` runner with the aarch64 image; pull
requests skip it. The job has to wait for the slowest native leg, so on a
pull request it would add its whole run to every check, and the owner made
the same choice that day for the Quick Look check on macOS 26. Before a
release, a probe workflow runs the check on both images, on Apple silicon
macOS 15 and 26 and on Intel macOS 15, as it did for the evidence of this
decision. [docs/release.md](../release.md#macos-development-disk-image)
describes the job.

## File types and default apps

The app has a `CFBundleDocumentTypes` entry for each content type the Quick
Look extension previews, role `Editor`, rank `Alternate`. It imports the types
macOS does not declare, such as RAR, Zstandard, LHA, ARJ and WIM, so those
files get a type. The list is in
[`quicklook.rs`](../../xtask/src/package/quicklook.rs).

Disk images (ISO, DMG, VHD, VHDX, VMDK, VDI, QCOW2) and MacBinary files are in
Open With only (#1005, #1009). An image can hold a whole system, and Quick Look
and Spotlight would read it whenever somebody selects or copies one. macOS
gives the MacBinary type to every `.bin` file, and most of those are something
else.

Android packages (APK, XAPK, APKS, APKM) are in Open With and Quick Look, and
not in Spotlight (#1053). macOS 27.3 has no type for them. ArcForge imports
two: the one that other archive apps import for APK, and one for the files with
several APK in them.
Neither conforms to the type of ZIP, so Archive Utility and the ZIP previews of
other apps do not take these files.

macOS reserves `.pkg` for Installer on versions with the Launch Services
protection. ArcForge reads flat installer packages opened from its own file
picker. [Suspicious Package documents the Finder restriction](https://www.mothersruin.com/software/SuspiciousPackage/faq.html#finder-open-with).

Launch Services picks a default app by the user's choice first, then by
rank: `Owner`, then `Default`, then `Alternate`. An `Alternate` app is
offered in Finder's Open With menu but is never preferred to an app that
claims the type at `Default` or above, such as Archive Utility for ZIP. A
type no app claims at all (RAR on a clean Mac, where double-clicking shows
"There is no application set to open") gets ArcForge as its only app. That
gives a user who installs ArcForge for RAR files a working double-click
without taking anything another app had. A Linux
desktop entry has no rank, so it leaves out types that another program should
open on a double-click, such as virtual disks.

The install check records, before and after installing, upgrading and
uninstalling, the default app and every app for each declared type and for
one file of each extension. A default another app held must stay the same.
Every declared type must offer the installed app exactly once, with one
exception for installer packages. Launch Services may show Installer alone
if it also did so before installation. Its results per runner are in
[the evidence](../../screenshots/macos-dmg/README.md).

`Owner` or `Default` would make ArcForge the default where Archive Utility
or another archive app is today. Taking a default is the user's choice in
Finder's Get Info, never the installer's.

This delivers the macOS document types of
[#56](https://github.com/stokaro/arcforge/issues/56). Finder actions for
compressing and extracting, the Windows and Linux registrations and the
setup diagnostics stay there.

## The command-line tool

BetterZip's [menu command](https://macitbetter.com/library/betterzip/docs/command-line-helper/)
links a script in `/usr/local/bin` that sends commands to the app through
AppleScript. ArcForge uses the same discoverable menu location but links
the standalone CLI. Jobs need no open window or automation permission.
The direct app also offers a per-user destination, explicit repair and
removal. Neither installing the app nor launching it changes a link.
See [installation and removal](../install-macos.md#use-the-command-line-tool).

For #660 the direct app shows native questions in the application menu
and keeps filesystem work off the main thread. The user chooses
`~/.local/bin` or `/usr/local/bin`. The latter requires an app in
`/Applications` and system authorization for each requested change.
ArcForge asks macOS to run a fixed link operation. It never receives an
administrator password. Location checks, the link receipt and the CLI
are checked again after approval. A cancellation ends the operation.

The receipt is an extended attribute on the symbolic link that records
its inode and birth time. It distinguishes links created here from
manual links, including a manual link to the same executable. A file
system without support for that attribute cannot complete an install.
A link follows upgrades at the same path. A stale target or another
installed copy requires a separate confirmation. On repair the previous
link is moved aside until placement succeeds. If another program takes
the name during repair, the old link stays in the private working folder
and the competing entry is left alone. There is no post-uninstall hook
when Finder moves the app to the Trash.

## Unsigned development images

`cargo xtask package` writes the image only for an unsigned (ad hoc) bundle:
`arcforge-{version}-{target}-unsigned.dmg` (with `-free` after the target for
the [free edition](build-variants.md), which is what CI publishes), volume
"ArcForge Unsigned", and the caption in the window. A `--sign-macos` build writes no image, and
`verify-release --sign-macos` refuses one, so a release can never carry an
unsigned image. Gatekeeper blocks the downloaded app on first launch, as it
does any app it cannot verify: on the runners `spctl` rejected the copy in
/Applications and macOS showed "“ArcForge” Not Opened" with Done and Move
to Trash, Move to Trash as the default button. The user opens it with
System Settings → Privacy & Security → Open Anyway. On macOS 15 and 26
macOS then asks "Open “ArcForge”?" with Move to Trash (the default), Open
Anyway and Done, and after Open Anyway asks for an administrator's name and
password; then the app starts from /Applications.
[docs/install-macos.md](../install-macos.md) says so.

The check drags the app onto Applications with the mouse, as the window
asks. On the runners Finder marks a dragged copy (quarantine flags `0181`)
so that macOS runs it where it is; a copy made by scripting Finder's
`duplicate` was not marked (`0081`), and macOS ran it translocated, from a
random read-only folder, which a user's copy is not.

The drag must not rest on the folder. The check first held the app there
for almost a second, so Finder opened the Applications folder under the
pointer. That went unnoticed until Software Update had volumes with long
names mounted on a runner: the new window's sidebar was then so wide that
the drop landed on its Downloads item, in two of seven runs on Apple
silicon (#570). Nothing in the image causes this. The check now drops at
once and measures the window at the drop point before it does.

The free direct download is the same kind of image: signed ad hoc, never
notarized. Its users take this path on the first install and again after
every update, since each download is a new copy that Apple has not
notarized. The owner accepted that, and that macOS may ask again for
folder access after an update, as the price of a free edition without a
Developer ID. The install check goes through the path up to the
administrator prompt, so a change in macOS's flow up to there fails it. It
cannot answer the prompt: macOS accepts only an administrator with a
SecureToken there, on the runners that is the runner's own account, and
root can neither give a new account a SecureToken nor reset that account's
password without the old one. The check therefore cancels the prompt,
records that administrator authentication was not exercised, and removes
the quarantine as a recorded step. A one-off probe that knew the runner's
password showed the rest: the app starts from /Applications and then
starts without asking.

## What #61 adds

For the paid direct download, signing goes inside out: the CLI, then the
Quick Look extension with its entitlements, then the app (as
`scripts/macos_sign.py` already does), then the image is built from the
signed app, signed with the Developer ID Application identity, notarized
and stapled. That image's volume name, file name and caption change with
it; the layout, the verification and the evidence stay. The free direct
download keeps the ad hoc signed image, so #61 also splits the release
rule in [docs/release.md](../release.md) by edition; how the free
edition's release image is named and captioned is not decided yet.

## Compared with BetterZip 6

| | BetterZip 6 | ArcForge development image |
| --- | --- | --- |
| Download | ZIP of the app | Disk image with the drag-to-install window, universal or per architecture |
| Minimum macOS | 13.5 | 11.0 |
| Command-line tool | Menu item links a script that drives the app | Standalone executable with install, repair and removal in the app menu |
| Open With | Offered for its archive types | Offered for declared archive types wherever macOS allows it, at a rank that leaves defaults alone |
| Signing | Developer ID, notarized | Free download and development images: ad hoc, never notarized, opened with Open Anyway; paid direct download: Developer ID and notarized (#61) |
