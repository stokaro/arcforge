# Release bundle contract

ArcForge builds portable development archives for six primary native targets. Ordinary local and pull-request builds carry no Developer ID signature; the macOS bundle is signed ad hoc, see [Quick Look extension](#quick-look-extension). Version-tag releases require the macOS application and CLI to be signed with V-Media's Developer ID and accepted by Apple's notarization service. Under the owner's decision of 2026-12-10 ([#61](https://github.com/stokaro/arcforge/issues/61#issuecomment-7581041270)) that rule belongs to the paid editions, the Mac App Store edition and the paid direct download; the free direct download stays ad hoc signed and is never notarized, and its users open it with Open Anyway ([installing on macOS](install-macos.md)). Splitting the tag workflow by edition is #61. Windows and Linux remain unsigned. This contract covers build inputs, delivered files, and evidence. macOS also gets an unsigned development disk image, whose install, upgrade and uninstall behavior is checked natively ([below](#macos-development-disk-image)), and Windows an MSI installer per architecture ([Windows installer](#windows-installer)); the other installers and native GUI interaction remain separate work in [issue #1](https://github.com/stokaro/arcforge/issues/1).

## macOS distribution channels

The [owner's distribution decision](decisions/macos-distribution.md) has four
macOS products: ArcForge and ArcForge Unpacker in the Mac App Store, the
paid direct download from the owner's site and the free GitHub build. The free
build is the ad hoc signed artifact of the CI run, packaged as the
[free variant](#free-variant). The release workflow signs both macOS targets of
the full variant with Developer ID, keeps them as Actions artifacts for the
direct download and attaches Linux files and the Windows SDK to the public GitHub
release. Whether a release also gets the free build, and the site's delivery, is
#641. All six targets build and pass the complete verification gate in both
cases.
The universal bundle uses the same edition as its two per-architecture inputs.

The Mac App Store products are separate, explicitly selected build variants under
[#571](https://github.com/stokaro/arcforge/issues/571): the
[App Store variant](#app-store-variant) and the
[Unpacker variant](#unpacker-variant). App Sandbox, store-only
file-access changes and feature restrictions must not affect ordinary builds.
The development packager builds ad hoc Store bundles. Signed submission packaging is tracked in [#636](https://github.com/stokaro/arcforge/issues/636).
That flavor's Quick Look extension must carry no temporary exception and
show no Open in ArcForge button; see
[Quick Look extension](#quick-look-extension).
See [credential setup](mac-app-store-setup.md) and
[submission materials](../appstore/README.md) for the prepared inputs.

## One target manifest

[`release/targets.json`](../release/targets.json) is the source of target triples, GitHub native runner labels, archive types, and executable locations. Each Windows row names its installer (`"installer": "msi"`), and each macOS row its disk image (`"disk_image": "dmg"`) and its minimum macOS (`"minimum_macos"`); no row carries another platform's keys. Beside the six rows, `"universal"` names the macOS bundle that is merged from the two macOS rows, with the GitHub runner that checks each architecture natively; its layout and minimum macOS are those of the rows, which must agree. The packager and release verifier read the same file, schema version 3. `cargo xtask ci-universal-matrix` prints the runners of the universal bundle. `cargo xtask ci-matrix` emits its validated CI matrix as a single JSON object; the CI workflow consumes that output instead of maintaining another target list.

The required platforms remain macOS, Windows, and GNU/Linux on x86-64 and ARM64. Changing target coverage requires an explicit contract change and review of the packaging layout, native prerequisites, and evidence. A missing job or artifact is a failure, not a reduced release matrix.

The [FreeBSD guest check](freebsd.md) runs separately. It builds the core
and CLI from source and publishes no release archive.

## Package and inspect on the native target

The direct package check runs the shipped CLI against both versions of the
[compound storage fixtures](compound-storage.md#reproducing-the-reference-files)
and the [merge module](compound-storage.md#installer-fixtures) as data.
It verifies the complete listing, the unverified integrity result and the
extracted directory tree against independent file sizes and SHA-256 values.

```sh
cargo xtask package --target x86_64-unknown-linux-gnu
cargo xtask verify-package --target x86_64-unknown-linux-gnu
```

Packaging always uses the release profile. Each archive has one root directory named `arcforge-{version}-{target}`. Direct packages contain the GUI and CLI in the manifest's locations (Windows archives also carry the Explorer preview handler `arcforge_preview.dll` beside them, unregistered there, checked for its PE machine and COM exports, and `arcforge-sfx.exe`, the console program ArcForge copies into each [self-extracting 7z](sevenz.md#self-extracting-archives-for-windows) it creates. The Arm64 package also includes `arcforge-sfx-x64.exe` from the `x86_64-pc-windows-msvc` target. Install the Rust standard library for that target and the x64 MSVC tools on the Arm64 builder. The packager builds each extraction program in its own Cargo invocation to isolate its features and checks its PE machine, console subsystem and static runtime; the release check runs it bare and expects it to refuse with exit code 2), development documentation, licenses, dependency inventory, and `BUILD-INFO.json`. That metadata records the product, the [build variant and intended distribution channel](decisions/build-variants.md#what-keeps-the-variants-apart), the version, target, source commit, dirty-tree state, and target-manifest hash. The macOS application bundle retains its notices when moved away from the surrounding directory.

For macOS, select Xcode 26 or newer before packaging. The macOS CI jobs select Xcode 26.3 on GitHub's macOS 15 Apple silicon runner. The x86_64 job runs there too: it cross-compiles with the Apple silicon Rust toolchain and runs its x86_64 tests, packaged executables, native command verification and captures under Rosetta 2. Its native evidence records the Apple silicon host and `"translation": "rosetta-2"`; the release gate accepts that pair only for x86_64 macOS. The tests do not run on Intel hardware: the Intel runners had reached the job's 90-minute limit, an x86_64 toolchain under Rosetta was slower still, and Intel Macs are near the end of macOS support. The packaged x86_64 code does run on an Intel Mac, on main, in the check of the [universal bundle](#universal-macos-bundle). The packaged GUI's Mach-O header must record a macOS SDK version of at least 26, so AppKit can draw its current toolbar on supported systems. The deployment target is independent of the linked SDK. The packager sets `MACOSX_DEPLOYMENT_TARGET` to the product minimum. The packager and release gate check the minimum of each executable, including the Quick Look extension, and restrict load paths to the system locations `/usr/lib` and `/System/Library`. Both Info.plist files publish the minimum as `LSMinimumSystemVersion`. The default is 11.0 on both architectures. [ArcForge with StoreKit](#app-store-variant) uses 12.0. The optional [Shortcuts extension](#shortcuts-actions) in direct builds requires 15.0. The [disk image decision](decisions/macos-dmg.md#minimum-macos) records why 11.0 is the real minimum. [Apple's AppKit toolbar guidance](https://developer.apple.com/videos/play/wwdc2025/310/)

### Application identity

The macOS application's `CFBundleIdentifier` is `com.stokaro.arcforge`, matching
its Apple Developer App ID under V-Media's team `G663WAP3L2`. The signing smoke
probe uses the separate `com.stokaro.arcforge.signing-probe` identifier.
Linux desktop integration retains `org.stokaro.arcforge`; stored-password
service names and internal native-control identifiers are independent of the
macOS bundle ID.

### Desktop requirements

| Platform | Starting point for the published builds |
| --- | --- |
| macOS | [macOS 11](decisions/macos-dmg.md#minimum-macos) on Intel or Apple silicon. The [Shortcuts extension](#shortcuts-actions) requires macOS 15. Only ArcForge with [StoreKit purchases](../crates/store-macos/README.md) needs macOS 12. ArcForge Unpacker still supports macOS 11. |
| Windows | [Windows 10 version 1809](#windows-installer) or later on x64 or ARM64. The desktop needs OpenGL 2.0. |
| Linux | Use glibc 2.39 or later and libgcc on x86-64 or ARM64 for the portable builds. The desktop also needs X11 or Wayland, a graphics driver, GTK 4 and libadwaita for the helper. See [file panels](development.md#linux-native-file-panels-at-runtime) and [tested desktop sessions](verification/desktop-feasibility.md) for GNOME, Plasma and Openbox. |

The oldest glibc tested without loader warnings on **both** architectures
was 2.39. On Debian 12 (2.36), the ARM64 loader refused both executables.
The x86-64 build ran with a weak version warning. Inspect the version
requirements with `readelf --version-info` on `afc` and `arcforge`.
The `GLIBC_2.39` requirement is weak only on x86-64.

On Ubuntu 24.04.5 (2.39) and Debian 13 (2.41), both
[portable packages](https://github.com/stokaro/arcforge/actions/runs/50700574917)
from build `289a377c2` passed `arcforge --version` and `afc --version`
in clean containers as an unprivileged user without network access.
For ZIP, 7z, TAR and TAR.GZ, `afc` created and listed an archive, tested it
and extracted it with `--preserve-metadata`. The extracted file matched the
input byte for byte. The CLI reported restoring the two modification
times in all four formats and restoring the two POSIX modes in ZIP,
TAR and TAR.GZ only. Plain TAR reported exit 11 because the entries
had no data checksums. These runs exercised the loader and CLI.
See the linked desktop replays for window behavior.

### Linux development DEB

On a native Ubuntu 24.04 build machine with `dpkg-dev` and the Linux
[build prerequisites](development.md), run:

```sh
cargo xtask package
cargo xtask package-deb
```

`package-deb` checks the portable bundle against the current source checkout
and target manifest. It uses Ubuntu's shared-library dependency records and
adds the runtime-loaded display libraries and desktop tools. It emits the
development DEB, its checksum, and a record binding it to the input bundle in
`dist/debian/arcforge_<version>_<architecture>/`. The two GNU targets map to
Debian's `amd64` and `arm64`. A development version such as `0.1.0-dev` becomes
`0.1.0~dev-1` so dpkg can upgrade it to the corresponding final release. The
portable tarballs remain the Linux assets in the tag release.

The package installs the GUI, CLI, and GTK helper together in `/usr/bin`.
For [read-only archive folders](automation.md#read-an-archive-as-a-folder-on-linux),
both DEB and RPM require the distribution's `fuse3` tools. The portable
tarball and the AppImage (`--cli mount`) use the host's `fusermount3`
program. Install `fuse3` on [Debian](https://packages.debian.org/trixie/amd64/fuse3/filelist),
[Ubuntu](https://packages.ubuntu.com/noble/amd64/fuse3/filelist) or
[Fedora](https://packages.fedoraproject.org/pkgs/fuse3/fuse3/fedora-44.html)
for this command. The device `/dev/fuse` must be available to your user.
Listing or extracting an archive with `afc` still works without the
device. With `afc mount` the process stays in the foreground. With
**File › Open as Folder**, the desktop starts its sibling `afc` and
the folder can stay open after the window closes. [Unlocking a folder](automation.md#choose-whether-to-share-protected-files)
needs an explicit choice and a fresh password for that mount. Keep the
desktop and its CLI together so the helper can check the requested view
before exposing names or data.

ArcForge does not ship a Flatpak or Snap. At runtime the desktop and CLI
recognize [Flatpak](https://docs.flatpak.org/en/latest/flatpak-command-reference.html)
by `/.flatpak-info` or `FLATPAK_ID`. A Flatpak has no supported host
mount channel today. The desktop disables **Open as Folder** with a reason.
For [Snap](https://snapcraft.io/docs/reference/development/environment-variables/)
(`SNAP` and `SNAP_NAME` together), it omits the folder commands.
The [CLI test](../apps/arcforge-cli/tests/cli.rs) checks that neither
environment starts a mount or reads the mount table. The
[Flatpak decision](../research/linux-archive-folder/flatpak.md) and the
[decision against a host service](decisions/flatpak-host-service.md)
keep browsing, editing and extraction independent of mount support.
A [confined test installation](../research/linux-archive-folder/flatpak.md#confined-test-installation)
verified those operations in a disposable Flatpak without host device
access. Snap coverage uses simulated package flags.

Both packages install the desktop launchers and icons under `/usr/share`,
and the build record, dependency inventory and documentation under
`/usr/share/doc/arcforge`. The regular **ArcForge** entry handles the
[archive types listed below](#application-icon). It sends
all selected local paths together. The AppImage carries this entry for
desktop integration tools.

The installed packages also provide **ArcForge (as Folder)** under
**Open With** for one local archive at a time. It stays out of the
application grid. Plasma uses the **Open as Folder with ArcForge**
Dolphin action instead, keeping a single ArcForge candidate for the
default handler there. Neither package chooses a default application.
[File manager examples](../screenshots/linux-archive-folder/README.md#from-the-file-manager)
cover both entry points.

The package keeps the notices and the licenses they link to under
`/usr/share/arcforge` so they remain available on systems that omit optional
documentation. The desktop session supplies the portal backend
and graphics drivers it uses. The package uses the same
[native file-panel fallback](development.md#linux-native-file-panels-at-runtime)
as the portable bundle. Package installation and removal let dpkg manage the
system files and desktop cache triggers. The package has no maintainer
scripts that write user settings, MIME defaults, or archives.

Use `sudo apt install /absolute/path/to/arcforge_<version>_<architecture>.deb`
and `sudo apt purge arcforge` on a disposable native system. The
[lifecycle probe](../scripts/check_linux_deb_install.sh) installs an earlier
package revision, upgrades it, creates and extracts ZIP, 7z, and TAR with the
installed CLI and an empty tool search path, then removes the package. The
earlier revision uses the same application binaries and an additional
package-owned file to exercise dpkg's upgrade cleanup. The probe checks the
user's original archive, settings, and file association across the upgrade
and removal.

| Delivery | Architecture | Runtime exercised | Result |
|---|---|---|---|
| DEB | amd64 | Ubuntu 24.04.5 LTS, glibc 2.39 | Container install, upgrade, archive operations, and removal |
| DEB | arm64 | Ubuntu 24.04.5 LTS, glibc 2.39 | Container install, upgrade, archive operations, and removal |
| RPM | x86_64 | Fedora 44, glibc 2.43 | Container install, upgrade, archive operations, and removal |
| RPM | aarch64 | Fedora 44, glibc 2.43 | Container install, upgrade, archive operations, and removal |
| AppImage | x86_64 | Ubuntu 24.04.5 LTS, glibc 2.39 | Launch without FUSE, ZIP/7z/TAR operations, X11 chooser flows and 2× Wayland chooser flows |
| AppImage | aarch64 | Ubuntu 24.04.5 LTS, glibc 2.39 | Container extraction and launch without FUSE, ZIP/7z/TAR operations |

The installation tests used the portable binaries from `d5b92dade`. Ubuntu
installed libadwaita 1.5.0, libwayland-client 1.22.0, libX11 1.8.7, and
libxkbcommon 1.6.0. Fedora installed libadwaita 1.9.4, libwayland-client 1.26.0,
libX11 1.8.13, and libxkbcommon 1.13.1.
These are observed runtime versions. On Fedora x86_64, the installed RPM
opened a ZIP with spaces, Unicode, and a leading hyphen in its name through
the desktop launcher under Xvfb. It also presented a window for the archive
and submitted a surface buffer to headless Weston 15.0.2 through Wayland.
The [desktop requirements](#desktop-requirements) above include separate
checks of the portable binaries on older distributions.
[Portable build evidence](https://github.com/stokaro/arcforge/actions/runs/49161609078)

### Linux development RPM

On native Fedora 44, install `rpm-build` and use the checkout that supplied the
portable Linux bundle. Pass that bundle's directory to the packaging command:

```sh
cargo xtask package-rpm --directory /path/to/portable-bundle
```

RPM's ELF dependency generator records requirements from the three inspected
executables. The [spec](../release/linux/arcforge.spec) adds the desktop tools
and libraries loaded at runtime. Before publishing, the packager compares the
RPM SHA-256 digest of every staged file with its source. This includes the
executables, launchers, scalable icons and all fixed sizes of the app and MIME
icons. It writes the RPM, checksum, and input build
record to `dist/rpm/arcforge-<version>-1.<architecture>/`. The user can install
it with `sudo dnf install /absolute/path/to/arcforge-<version>-1.<architecture>.rpm`.
The package owns the application, GTK helper, desktop entry, icons, and
documentation in the system directories. Notices live in
`/usr/share/licenses/arcforge`. The Linux code, linked dependencies and
embedded assets carry the terms recorded in the spec and shipped notices.

On the build machine, run the [predecessor builder](../scripts/make_linux_rpm_predecessor.sh)
with the current RPM and a new output directory. It needs `cpio` and
`diffutils`. It builds release 0 with the same executable bytes and a retired
icon. Transfer the two RPMs and their checksums to a disposable native Fedora
system. Install `diffutils` and `util-linux` there and run the
[lifecycle probe](../scripts/check_linux_rpm_install.sh) as root with the
predecessor and current RPM paths, in that order. The probe checks package
ownership, CLI archive operations, settings, and the user's ZIP default. It checks
that each packaged icon belongs to ArcForge after the upgrade and that removal
leaves no file or dangling link at any of those paths.

### Linux development AppImage

The development AppImage uses the same inspected GNU Linux payload as the
DEB and RPM. The [runtime builder](../scripts/build_appimage_runtime.sh)
produces the loader and its relinking kit on native Alpine 3.22 for either
`x86_64` or `aarch64`. It expects the package versions checked in the script
and these build tools in a disposable Alpine environment:

```sh
apk add bash curl git alpine-sdk autoconf automake libtool xz eudev-dev \
    gettext-dev linux-headers meson zstd-dev zstd-static zlib-dev zlib-static \
    musl-dev mimalloc-dev ca-certificates binutils tar
bash scripts/build_appimage_runtime.sh /path/to/new-runtime-kit
```

On the matching native Ubuntu architecture, use `desktop-file-utils` and
`squashfs-tools` to assemble and verify the image:

```sh
cargo xtask package-appimage --appimage-inputs /path/to/runtime-kit \
    --directory /path/to/portable-bundle
```

The packager checks the [pinned runtime and kit digests](../release/linux/appimage-runtime-digests.json),
appends the SquashFS image to the exact loader bytes, and compares the
extracted filesystem to the staged AppDir. The output under `dist/appimage/`
contains the executable, its SHA-256, source-build records, and the relinking
kit. The same kit and visible notices are inside the AppImage under
`usr/share/arcforge/appimage-runtime/`.

Run the image directly for the desktop app. Pass `--cli` before an ArcForge
CLI command to use the included CLI. The loader uses FUSE when the host
provides a suitable mount helper and device. The
[AppImage probe](../scripts/check_linux_appimage.sh) uses
`APPIMAGE_EXTRACT_AND_RUN=1` and the explicit `--appimage-extract-and-run`
option. On both architectures it verifies archive operations without
programs on PATH, separate extraction directories with mode 0700 for
concurrent launches, and cleanup after ordinary completion. Both runtime
kits built byte for byte twice on their native architectures.

The host provides glibc, graphics and display libraries, GTK and libadwaita
for the bundled helper, and any desktop portal backend. The image contains
the ArcForge desktop entry and icon for environments that integrate AppImages.

On Ubuntu 24.04.5 x86_64 with Xvfb and Openbox, the same image opened a ZIP
through the bundled GTK chooser without the desktop portal. A staged
filename change was saved as a new ZIP through that chooser. The extraction
folder chooser then passed its selected directory to ArcForge, and the
extracted file matched the original bytes. This replay used GTK 4.14.5 and
libadwaita 1.5.0 at ordinary X11 scale.

The same x86_64 AppImage, packaged from `d5b92dade`, passed the three
chooser flows in Sway 1.9 on Ubuntu 24.04.5 with XWayland disabled. The
output measured 2560 × 1600 physical pixels and 1280 × 800 logical pixels
at 2×. ArcForge received the 2× scale over Wayland. With the desktop portal
absent, the bundled GTK helper handled opening a ZIP, saving a staged
rename to a new ZIP, and choosing the extraction directory. The saved
entry and extracted file matched the fixture bytes, and the original ZIP
was unchanged. Both desktop replays used extract-and-run mode. The ARM64
desktop chooser flows remain unverified.

Separate [x86_64](https://github.com/stokaro/arcforge/actions/runs/50748786113/job/156600659308)
and [ARM64](https://github.com/stokaro/arcforge/actions/runs/50748786113/job/156600659074)
runs on Ubuntu 24.04.5 tested ordinary FUSE startup. The
[replay](https://github.com/stokaro/arcforge/blob/a1c2eb890229d0157ce1becd2d30d68d8b73a5d1/scripts/check_x11_folders_in_appimage.py)
checked that the running executable was inside a mounted AppDir. It
opened a ZIP as a folder in GNOME Files, reopened the same folder and
unmounted it from ArcForge. After mounting again and closing ArcForge,
the launcher exited with status 0. The archive folder remained readable.
A separate `afc` verified the mount, unmounted it and checked that it
disappeared. The source ZIP was unchanged.

### Free variant

`cargo xtask package --target {aarch64,x86_64}-apple-darwin --variant free` builds
the free edition of the macOS application
([decision](decisions/build-variants.md#what-the-free-edition-has)). Its ZIP and
its disk image go to `dist-free/` with `-free` after the target in their names,
and `BUILD-INFO.json` records `"variant": "free"`. The files in the bundle, the
signature and the checks are those of the full bundle: `verify-package`,
`verify-dmg` and `bench-package` take `--variant free`. `--sign-macos` is refused
with it, and so is every target but the two of macOS.

The native macOS legs of CI build and test the full variant like the other
targets, and package the free one, so the `arcforge-*-apple-darwin` artifacts are
the free edition. The job **Full edition macOS ARM64** (`macos-full`) packages the
full variant with its ad hoc signature and disk image and runs `verify-package`
and `verify-dmg` on them. It also runs Clippy and the tests of the code that asks
for the variant with the cfg of the free one. The job runs on main and on
pull requests labeled `ci-screenshots`. Only the evidence is uploaded.

The direct desktop checks read the variant from the bundle. Free has four
archive and file buttons. Its single file action must be named View in
the toolbar and customization palette. Full keeps the Files group.
Check each whole group that leaves the toolbar
against the More menu, including its enabled states. Check that Free can
copy to Finder but cannot cut or paste into an open ZIP. It must omit New
Folder and quit from the Dock with the archive unchanged. The separate
`macos-full-controls` reports require the eight Full buttons, overflow at
1,050 and 900 points, the unsaved changes prompt, and a move between two
archives with independently verified bytes after saving. Each direct check
has its own temporary directory so that recovery from an earlier editor
session cannot interrupt the next check. Both processes in the transfer
check share one directory. All three editions must still list `kept.txt`
after a refused paste into a TAR, with the original TAR bytes unchanged.

In a run with `sign_macos`, as for a version tag, the native legs package the
full variant and sign it. The free edition is not part of that run, and its
macOS packages are uploaded
[only encrypted](#signed-packages-in-a-public-repository).

### App Store variant

`cargo xtask package --variant app-store` builds the sandboxed Mac App Store
application ([decision](decisions/build-variants.md)). Its ZIP goes to
`dist-app-store/`, so it is never among the release assets in `dist/`. It
differs from the macOS bundle described here in this:

- The package contains the application and its Quick Look extension.
  Both are signed ad hoc with the entitlements in
  [`release/app-store`](../release/app-store). The app has read-write access
  to user-selected files and the extension has read-only access. The reasons
  are in [its capabilities](mac-app-store-capabilities.md#entitlements).
- `verify-package --variant app-store` checks the exact ZIP inventory, app
  and extension architecture, signatures, and entitlements. CI runs native
  tests separately with the sandbox and its own Library container.

CI packages and checks it in **App Store variant macOS ARM64** on main and
pull requests labeled `ci-screenshots`. The native replay jobs each start
from that verified package, with a separate Finder session and sandbox
container for TextEdit, Open Recent, and Quick Look. The purchase replay runs
on macOS 15 and 27 against the [Xcode test store](../crates/store-macos/test-store).
It checks the trial deadline, both refund orders, Ask to Buy, a purchase
on another device and offline startup with and without a purchase. It
checks Restore Purchases on a fresh direct Ultimate purchase and on an
[empty account](https://developer.apple.com/documentation/storekit/testing-restoring-purchases-in-xcode).
The independent test host checks that the transaction count remains one
and zero respectively. The [account checks](../appstore/review-notes.md)
cover the separate sandbox and TestFlight requirements. Store distribution
signing, packaging, and upload are tracked in #636.

#### Universal App Store development candidates

For a universal development package, build both architectures of one
Store variant from the same clean source revision with the same SDK. Run
`cargo xtask package-universal --variant app-store` in the same checkout.
The assembler reads the Intel and Apple silicon ZIPs from `dist-app-store/`,
joins the app and Quick Look executables, and signs the result ad hoc.
`cargo xtask verify-package --target universal-apple-darwin --variant app-store`
checks the resulting bundle against both inputs and verifies the entitlements
and signatures of each architecture.

The same commands with `--variant unpacker-free` use `dist-unpacker-free/`.
The universal Unpacker package contains its own app, with the same dependency
and executable exclusions checked for both architectures. Both Store variants
retain the input ZIP digests in their build records. The universal ZIPs are
development artifacts for testing the sandbox and layout. The
**Mac App Store development candidates** workflow builds both thin ZIPs for
each product and stores the verified universal ZIP as an Actions artifact.
The workflow runs on relevant pull requests and can also be started manually.
It also records the [Installer rehearsal](mac-app-store-setup.md#rehearse-the-installer-package-locally)
for each product, using the same three input ZIPs.

#### Repeat builds of the ARM64 Store packages

On December 16, 2026, two jobs built each development ZIP independently
([#61](https://github.com/stokaro/arcforge/issues/61)). In each pair, the
ZIPs matched byte for byte, including the executables and their ad hoc
signatures. The two checksum files also matched.

| Product | Build jobs | ZIP entries | Bytes | SHA-256 of both product ZIPs |
| --- | --- | ---: | ---: | --- |
| ArcForge | [CI](https://github.com/stokaro/arcforge/actions/runs/49691844594/job/153067258522) · [packaging](https://github.com/stokaro/arcforge/actions/runs/49691844549/job/153067257158) | 200 | 72,657,632 | `d0c63b28c6d152c0c616f441c04dd7e1b57d1a404c82ab2e2c303911f3e1018f` |
| Unpacker | [CI](https://github.com/stokaro/arcforge/actions/runs/49691844594/job/153067258436) · [packaging](https://github.com/stokaro/arcforge/actions/runs/49691844549/job/153067256762) | 196 | 47,971,653 | `6ea06331fe08bd7d83656b028a8f66bc122a3bfd11cf8bd3c4f167613b974300` |

All four jobs checked out the clean test merge
`b01ca857d4ea1e9fe9be93fd9cbeae6f2ccadbc3` (same tree as
[dbe03b353](https://github.com/stokaro/arcforge/commit/dbe03b35331e2a02490ca03c9f67176089e4e2da)).
Each reported a Rust cache miss and compiled ArcForge in release mode.
The build inputs included the pinned lockfile, Rust 1.100.1, Xcode 26.3
with the macOS 26.2 SDK and the `macos-15-arm64` runner image
`20261207.0585.1` (macOS 15.8.3, build 24H241).

To repeat, run `cargo xtask package` and `cargo xtask verify-package`
in two fresh checkouts with `--target aarch64-apple-darwin` and the same
`--variant app-store` or `--variant unpacker-free` in both. For the hosted
jobs, verify each Actions artifact against its own digest and unpack it to
a separate directory. These outer ZIPs differ in timestamps and, for
Unpacker, entry order. In each directory, run `shasum -a 256 -c *.zip.sha256`
and compare the enclosed product ZIP and sidecar with their counterparts
using `cmp`. Each product ZIP also passed its entry CRC checks. This sample
does not measure Intel or universal builds, distribution signatures,
timestamp services or installer packages.

### Unpacker variant

`cargo xtask package --variant unpacker-free` builds ArcForge Unpacker
([what it is](unpacker.md), [how it is built](decisions/build-variants.md#arcforge-unpacker))
into `dist-unpacker-free/`. Its root folder has the notices, the documents and
`ArcForge Unpacker.app`, and nothing else:

- The application is the only executable. It has no CLI, inside or beside it,
  and no Quick Look extension.
- Its Info.plist has the bundle ID `com.stokaro.arcforge.unpacker`, the name
  ArcForge Unpacker, the icon `ArcForgeUnpackerFree` from
  [`assets/brand/unpacker`](../assets/brand/unpacker), made by
  `python3 scripts/generate_app_icons.py --unpacker-only`, and the document types
  ZIP, TAR in gzip and Android packages as a viewer.
- It is signed ad hoc with [Unpacker's sandbox entitlements](../release/app-store/ArcForgeUnpackerFree.entitlements).
- Packaging and `verify-package --variant unpacker-free` fail when the
  application's dependency graph or executable has code of a package or module
  it leaves out ([exclusions](../xtask/src/release/exclusions.rs)). Neither
  starts the application.

The **Unpacker variant macOS ARM64** job packages and tests it on
pushes to main and on pull requests labeled `ci-screenshots`. Those pull
requests also capture the packaged application's workspace and menus.

### Quick Look extension

The macOS application contains a Quick Look preview extension (#96) at
`ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex`, with bundle ID
`com.stokaro.arcforge.quicklook`, for every archive format the core opens
by path. Its executable is built from `crates/quicklook-macos` for the
bundle's architecture, and its Info.plist is written by the packager, with
the macOS SDK it was linked against (`DTSDKName`, `DTSDKBuild`, from `xcrun
--show-sdk-version` and `--show-sdk-build-version`). The
application's Info.plist imports the content types macOS does not declare
(such as RAR, Zstandard, LZ4 and lzip), so files with those suffixes get
a type the extension can name. Android packages (APK, XAPK, APKS, APKM) get
types too, which Quick Look previews and Spotlight does not read. It declares
the same types as document types at rank `Alternate`: ArcForge is offered in
Finder's Open With menu and never displaces another app's default
([decision](decisions/macos-dmg.md#file-types-and-default-apps)). The [extension README](../crates/quicklook-macos/README.md)
records the extension's contract.

The native Quick Look check reads the verified bundle's `BUILD-INFO.json`.
The Free edition shows ten of the 30 sample archives. For each of the
other twenty, the extension must log that the format exceeds its level.
The full edition runs all 30 previews and the shared corpus in the direct
package job. Only the report and synthetic captures from that check are
uploaded. A missing Finder result fails either job when automation is
requested.

An app extension must run in App Sandbox, and the entitlement is part of
the code signature, so the development bundle is signed ad hoc without
credentials by `scripts/macos_sign.py ad-hoc`, the path Developer ID
signing takes, with hardened runtime: the embedded CLI, then the extension
with `crates/quicklook-macos/ArcForgeQuickLook.entitlements`, then the
application. The standalone CLI is copied from the signed embedded CLI.
This adds `_CodeSignature/CodeResources` to the extension and to the
application; a Developer ID bundle has the same layout plus its ticket and
report. The [Developer ID entitlements](../release/developer-id) give the
app and its extension a shared App Group for the Not Archives list. The
app writes only the normalized list to the shared container. Native
`verify-package` compares the extension's Info.plist
with the contract, checks its architecture, runs `codesign --verify --deep
--strict` on the application and `codesign --verify --strict` on the
extension, and requires the extension's signed entitlements to equal the
committed file, App Sandbox included. An ad hoc signature identifies no developer; Gatekeeper treats
the bundle as unsigned when it is downloaded.

The committed entitlements carry one temporary exception,
`com.apple.security.temporary-exception.sbpl` with the string
`(allow lsopen)`, so that Open in ArcForge can open the previewed file with
ArcForge through Launch Services
([decision](decisions/native-preview-hosts.md#open-in-arcforge)).
Signing and `verify-package` require exactly that exception, as one string,
and fail on any other temporary exception. It belongs to the full
variant only. The application's Info.plist declares no URL scheme
(`CFBundleURLTypes`).
Notarization does not judge sandbox exceptions. The extension of the App Store variant has no
exception, and the code of the button is not compiled into it, because `sbpl`
is not a documented entitlement and App Review asks for a justification of
every temporary exception.

Each macOS package identifies the extension as a component of its own
(#98). Native `verify-package` writes it into the native evidence as a
`preview_extensions` record: component `quicklook-preview-extension`,
extension point `com.apple.quicklook.preview`, the bundle and executable
paths, the bundle ID, version and build, the architecture (from the
executable's Mach-O CPU type; `universal` for the merged bundle), the
minimum macOS, the executable's
SHA-256, the declared content types, the license of its own code (PolyForm Strict,
[licensing](decisions/licensing.md)) and the notices that cover it (the app's
`Contents/Resources/LICENSE`, `NOTICE`, `THIRD_PARTY_NOTICES.md`, `licenses`
and `licenses/PolyForm-Strict-1.0.0.txt`), the signature (`ad-hoc`, or
`developer-id` when the bundle carries the notarization report) and the
evidence classes below. The record does not depend on the edition: the
extension's identifier is the app's plus `.quicklook` in every edition,
and the Mac App Store edition (#635) adds only its signature. Before it writes the record, the extension's
version and build must equal the app's, its minimum macOS must equal the
app's and the manifest's, and its executable must hold exactly the
target's architectures, each with that minimum: a thin Mach-O file, or two
slices in the universal bundle. `verify-dmg`
checks the image's copy the same way. `verify-release` computes the record
again from the delivered ZIP on any host and requires the evidence to name
exactly it; the evidence of a Linux bundle names none.

A Windows bundle's record names its Explorer preview handler in the same
shape: component `explorer-preview-handler`, the extension point
`{8895b1c6-b41f-4c1c-a562-0d564250836f}`, the DLL and its SHA-256, its class,
the bundle's version, the architecture, Windows 10 version 1809 as the minimum,
the license and the notices. The DLL must be complete, built for the target's
architecture and export the COM entry points Explorer's preview host calls.
The extensions are those of the formats the bundle's CLI lists, so the record
names none. The ZIP carries the DLL unregistered; the
[installer lifecycle check](#installer-lifecycle-evidence) covers its
registration.

| Evidence class | What shows it | Status |
| --- | --- | --- |
| Declaration | The extension's Info.plist equals the contract (types, extension point, sandbox entitlement) | Written by `package`; checked by `verify-package`, `verify-dmg` and `verify-release` |
| Build | Architecture, minimum macOS, system libraries, version agreement with the app, `codesign --verify` of the ad hoc signature | Checked by `verify-package` and `verify-dmg` on a Mac; `verify-release` repeats all but `codesign` on any host |
| Ad hoc activation (free GitHub build) | Quick Look runs the installed extension, through install, election, recovery and uninstall | [Lifecycle check](#quick-look-extension-lifecycle) on disposable Macs |
| Developer ID activation (paid direct download) | The same with the Developer ID signed and notarized bundle | Not verified (#61) |
| App Store activation | The same through the store's install, update and deletion | Not verified (#635) |

A declaration is never taken as activation: that macOS chose ArcForge's
extension for a file comes only from the Quick Look host.

### Spotlight importer

The direct-download variants, full and free, also contain the Spotlight
importer (#104) at
`ArcForge.app/Contents/PlugIns/ArcForgeSpotlight.mdimporter`, bundle ID
`com.stokaro.arcforge.spotlight`. Its executable, `ArcForgeSpotlight`, is the
`arcforge-spotlight-macos` library, a CFPlugIn whose install name names no
build folder. The packager writes its Info.plist: the factory and importer
type of the CFPlugIn contract, the archive types it claims (those ArcForge
opens, without the six macOS's own importer indexes) and the types the
application imports. Spotlight does not load it from there; the user copies
it to `~/Library/Spotlight` from the ArcForge menu
([decision](decisions/spotlight-importer.md)). Signing seals it after the
Quick Look extension and before the application, without entitlements and
with hardened runtime. `verify-package` compares its Info.plist with the
contract and checks the library's architectures, deployment target and the
factory it exports; the deep signature check of the application covers it. The App Store variants
have no importer, and signing them refuses a bundle that has one.
`scripts/macos_spotlight_check.py` checks a packaged app against real
Spotlight searches. Read the variant from the bundle. Free uses TAR.XZ
as the positive control and requires `--creator` with a Full CLI to
prepare and check the additional formats. Only Full should return entry names
from the 7z and RAR fixtures. Both skip protected and temporary copies.
The Full check looks up the last member of a 20,001-file 7z. A second
archive contains the same files under a longer folder name. Reading
its header exceeds the 2 MiB background budget, so neither edition
should return names for that archive.
Before indexing, the fixture check compares both complete member sets
using `afc list --csv` with 16 MiB and requires a structured
`memory_needed` refusal for the longer paths at 2 MiB. The foreground
reader counts memory differently. Use the actual Spotlight lookup for
the short paths.

### Share extension

The direct-download variants also contain the Share extension (#645) at
`ArcForge.app/Contents/PlugIns/ArcForgeShare.appex`, bundle ID
`com.stokaro.arcforge.share`, principal class `ArcForgeShareViewController`.
Its executable, `arcforge-share`, is built from `arcforge-share-macos`. The
packager writes its Info.plist: the `com.apple.share-services` extension
point, an activation rule that offers it for items with a file URL, the
display name ArcForge and the SDK that built it. Signing seals it after the
Spotlight importer and before the application, with hardened runtime and the
one entitlement in
[`ArcForgeShare.entitlements`](../crates/share-macos/ArcForgeShare.entitlements),
the App Sandbox, in every signature. `verify-package` compares its Info.plist
with the contract and checks the executable's architectures and deployment
target; the signature check compares its entitlements with the committed
file. The App Store variants have no Share extension, and signing them
refuses a bundle that has one
([decision](decisions/share-extension.md)). For a direct package run
the [I17 replay](verification/macos-workspace.md#regression-cases)
with an open document and with the app closed.

### Shortcuts actions

The direct-download variants also contain the App Intents extension of the
Shortcuts actions (#73) at
`ArcForge.app/Contents/Extensions/ArcForgeShortcuts.appex`, bundle ID
`com.stokaro.arcforge.shortcuts`. Its executable, `arcforge-shortcuts`, is the
Swift code of `crates/shortcuts-macos/swift` linked with that crate's static
library; the packager compiles it with the selected Xcode's `swiftc` and
writes `Contents/Resources/Metadata.appintents` with
`appintentsmetadataprocessor`, both with deterministic Swift hashing so that
the metadata is byte-identical across builds and architectures. Its Info.plist
names the `com.apple.appintents-extension` extension point, the SDK that built
it and its own minimum, macOS 15.0; its executable records that deployment
target, and the app keeps 11.0. Signing seals it after the Share extension and
before the application, with hardened runtime and the entitlements in
[`ArcForgeShortcuts.entitlements`](../crates/shortcuts-macos/ArcForgeShortcuts.entitlements):
the App Sandbox, read and write access to the files the user passes, and a
read-only temporary exception for `~/Library/Application Support/ArcForge`.
`verify-package` compares its Info.plist with the contract, checks the
executable's architectures, deployment target, system libraries and variant
marker, and requires the three actions in the metadata; the signature check
compares its entitlements with the committed file. The App Store variants and
Unpacker have no Shortcuts extension, and signing them refuses a bundle
that has one ([decision](decisions/shortcuts.md)).

### Application icon

The macOS bundle declares the `ArcForge` catalog icon and its
multi-resolution ICNS fallback in its Info.plist. The Windows
executable embeds the same 17 sizes as the bundled `ArcForge.ico` for
Explorer and shortcuts. Linux bundles include the desktop entry and scalable
color icon in `share/`, plus a symbolic icon for themes such as GNOME High
Contrast. Desktop integration uses the existing `org.stokaro.arcforge` app ID.
An installation can put the executable on `PATH` and install the contents of
`share/` under an XDG data directory such as `~/.local/share`. The portable
archive does not install these files on extraction.

The installed Linux desktop entry offers ArcForge in **Open With** for:

- archives: ZIP, 7z, RAR, TAR and compressed TAR, CAB, WIM, LHA, CPIO, XAR
  and `ar`;
- single compressed files: gzip, bzip2, XZ, Zstandard, LZ4, Brotli, lzip,
  LZMA, zlib and compress;
- DEB and RPM packages, ISO discs and DMG disk images.

The entry leaves out readable types that mainly belong to another kind of
program: mail messages, virtual machine disks, raw partition images, cue
sheets and Windows installers. If ArcForge were the only program for such a
type, a double-click would open it there. **File > Open** and the command
line read them all. ArcForge installs no icon for packages and disc images,
which keep the icon of the desktop.

The file manager passes the
selected local paths together after the option separator. Installing the
entry keeps the user's existing default handler preference. Plasma and GNOME
have their own lists of default programs, and these win as well. A desktop
without a list may choose any registered program until the user does.
[Freedesktop desktop entry specification](https://specifications.freedesktop.org/desktop-entry/latest/exec-variables.html)

On KDE Dolphin, the DEB and RPM install **Compress with ArcForge…** for
local files and folders. The selected paths go into the normal **New
Archive** dialog of the running ArcForge. The dialog lets you review the
inputs and choose where to save, or confirm a destination supplied by the
default preset. For a single local archive of the types above,
the packages also install **Extract with ArcForge…** and **Test with ArcForge**.
**Open as Folder with ArcForge** appears for ZIP, 7z, TAR and compressed TAR,
the types that ArcForge can [show as a folder](automation.md#read-an-archive-as-a-folder-on-linux).
The installed service entries are removed on uninstall. Dolphin lets you
disable these actions in its context-menu settings. A custom XDG install can
put the service entries from `share/kio/servicemenus/` in the corresponding
user directory and mark them executable.
[Dolphin service menus](https://develop.kde.org/docs/apps/dolphin/service-menus/)

The direct-download macOS bundles register three native Finder **Services**
commands in their application bundle. Finder hands ArcForge the selected
local file URLs. The commands can be enabled or disabled under
**System Settings > Keyboard > Keyboard Shortcuts > Services**. The app
bundle owns the registrations and removing it removes the commands. The
Mac App Store bundles continue to use Open With and the in-app commands.
[AppKit service registration](https://developer.apple.com/library/archive/documentation/Cocoa/Conceptual/SysServices/Articles/properties.html)

The [ArcForge brand assets](../assets/brand/README.md) supply a closed
orange pangolin for the main application and an awake teal companion for
ArcForge Unpacker. macOS uses the same bundle artwork in Finder,
the Dock and Cmd+Tab. Keep the layered Icon Composer sources, asset catalogs
and ten ICNS representations in sync. The previous [Thaw and Crystal Clear
captures](../screenshots/application-icon/README.md#thaw-in-finder-and-crystal-clear-while-running)
document the old behavior.

The macOS document declarations reference format-specific ICNS files.
On Windows the MSI uses stable icon group identifiers in the executable
for file associations. The main executable retains the first icon group.
The [Windows file icon styles](design/icons.md#windows-file-explorer) occupy
groups 101–156 (documents) and 201–256 (zipped folders, the default).
Each pair has the same 17 sizes, from 16 to 256 px. The per-user MSI
retains a document choice across upgrades. Check both resource families,
a first installation and upgrades with and without a previous style choice.
The Linux package installs MIME artwork with the application icons in
`hicolor`. Active desktop themes take precedence. These assets do not
override the user's application choices. TAR.BZ2 uses the same artwork for
the current MIME name `application/x-bzip2-compressed-tar` and the alias
`application/x-bzip-compressed-tar`.

Before compiling, `cargo xtask package` checks the icon files for its target.
It checks all ten macOS representations by slot, decodes the Linux PNGs at
the dimensions in their installation paths and checks the 17 Windows
sizes from 16 to 256 px in each registered group. Group 1 must match
`ArcForge.ico`. The [document manifest](../assets/brand/documents.txt)
assigns the other resource IDs.

To regenerate checked-in assets, run `node scripts/generate_app_icons.mjs`
with Node 24, `rsvg-convert`, `iconutil`, Xcode 27.2's `actool`, and `llvm-rc`.
Pass `--llvm-rc` when LLVM is outside `PATH`. Normal builds use the committed
outputs. The [web assets](../assets/brand/guide/index.html) and their Onest
font are for the guide and website. The desktop uses platform fonts.

The packager checks executable architecture and completeness before archiving. For direct packages, it runs the staged CLI's backend check when the host can execute the target. `verify-package` reads the produced archive and its SHA-256 sidecar, extracts to a fresh isolated temporary directory, checks the exact file inventory/metadata and binary architecture again, and runs the delivered executables there. It rejects unsafe paths, duplicate entries, inconsistent ZIP headers, links/special files, and extraction beyond its configured bounds. This validator accepts ArcForge's generated development layout; it is not the application's general-purpose archive provider.

The current limits are 512 MiB for the archive or any individual file, 2 GiB for the expanded stream/content, and 10,000 entries. ZIP uses stored regular files and a classic bounded central directory; ZIP64 is outside these development-bundle limits. TAR permits regular files and bounded GNU long-name records (up to 1,200 bytes), rejecting PAX, links, and other special records before their payloads can be expanded into metadata buffers. Increasing package size or changing the writer's format requires an explicit matching verifier change.

Native verification runs these twenty-four commands from the unpacked bundle and checks their exit and output contracts.

| Executable | Arguments | Evidence |
| --- | --- | --- |
| CLI | `--version` | Expected application/version output |
| CLI | `commands --json` | Valid command catalog: program `afc` and the path of every command this system has |
| CLI | `doctor --json` | Valid capability report for the compiled archive providers |
| GUI | `--version` | Expected version output without opening a window |
| CLI | `list arcforge-smoke.zip --json` | Expected entries and metadata from the independent ZIP fixture |
| CLI | `preview arcforge-smoke.zip --entry 1 --json` | Expected Deflate entry bytes and verified CRC32 |
| CLI | `extract arcforge-smoke.zip --output arcforge-smoke-output --json` | Completed report, exact contents of both files, and unchanged source fixture |
| CLI | `delete arcforge-smoke.zip --entry 0 --output arcforge-smoke-edited.zip --json` | One removed record, one retained record, CRC verification |
| CLI | `preview arcforge-smoke-edited.zip --entry 0 --json` | The saved copy has the original Deflate entry at ID 0 and returns the expected bytes |
| CLI | `rename arcforge-smoke.zip --entry 1 --name renamed.txt --output arcforge-smoke-renamed.zip --json` | One renamed record, both payloads verified |
| CLI | `list arcforge-smoke-renamed.zip --json` | New `folder/renamed.txt` path and stable entry order |
| CLI | `preview arcforge-smoke-renamed.zip --entry 1 --json` | Original Deflate text and verified CRC under the new name |
| CLI | `test arcforge-smoke.zip --json` | Complete data verification of both entry IDs |
| CLI | `hash arcforge-smoke.zip --entry 0 --expect DIGEST --json` | SHA-256 of the Stored entry matches the known digest and the CRC is verified |
| CLI | `list arcforge-smoke.zip --csv` | UTF-8 CSV with exact entry IDs, sizes, names, raw bytes and shared revision |
| CLI | `create --compression stored --json -- arcforge-smoke-created.zip arcforge-smoke-create.txt` | Created ZIP from the disk fixture |
| CLI | `preview arcforge-smoke-created.zip --entry 0 --json` | Exact created payload, verified CRC, and unchanged disk input |
| CLI | `create --format 7z --level 5 --json -- arcforge-smoke-created.7z "ArcForge Привет.txt"` | Level-5 creation returns an archive with the 7z signature, using an empty `PATH` |
| CLI | `test arcforge-smoke-created.7z --json` | Whole-archive verification of the Unicode-named entry with an empty `PATH` |
| CLI | `extract arcforge-smoke-created.7z --output arcforge-smoke-7z-output --json` | Exact extracted filename and bytes with an empty `PATH`, with both the archive and its input unchanged |
| CLI | `list arcforge-smoke-reference.7z --json` | Exact entry names, kinds, and sizes in the independently produced solid 7z archive, using an empty `PATH` |
| CLI | `preview arcforge-smoke-reference.7z --entry 4 --json` | Exact bytes and verified CRC32 of the second file in the solid block, using an empty `PATH` |
| CLI | `test arcforge-smoke-reference.7z --json` | Verified result for all five entries, using an empty `PATH` |
| CLI | `extract arcforge-smoke-reference.7z --output arcforge-smoke-reference-7z-output --json` | Exact extracted bytes, both directories, the zero-byte file, and an unchanged source fixture, using an empty `PATH` |

The ZIP commands use `arcforge-smoke.zip`, materialized in the isolated verification directory from the committed [Python zipfile fixture](../tests/fixtures/python-zipfile.hex). It contains independently generated Stored and Deflate entries. The default package checks use the committed bytes. The optional [fixture generator](../scripts/generate_zip_fixture.py) and packaged ZIP conformance checks use Python.

The reference 7z archive is materialized from the committed [solid LZMA2 fixture](../tests/fixtures/7zip-26.06-solid.hex), produced by 7-Zip 26.06 on macOS ARM64. Its [provenance and contents](sevenz.md) are recorded with the provider contract. The packaged verifier consumes the committed bytes without installing 7-Zip.

The verifier removes previous evidence before a new attempt and writes a sidecar after every check passes. The record (schema version 2) binds the artifact name and hash, build metadata, native host target, twenty-four successful command records, including which commands ran with an empty `PATH`, the backend check with its injected faults, and the packaged provider conformance cases. The evidence class **`native-command-smoke`** covers packaged command execution on the recorded target. x86_64 macOS evidence may instead record an `aarch64-apple-darwin` host with `"translation": "rosetta-2"`: its executables ran under Rosetta 2 on Apple silicon. No other target or translation is accepted. A macOS record also names the bundle's Quick Look extension (`preview_extensions`, see [Quick Look extension](#quick-look-extension)).

CI also passes `--zip-write-evidence NEW_DIR` to exercise the unpacked CLI
with the independent ZIP reader. The resulting `bundle-evidence.json` is a
workflow artifact with its own package provenance. Add `--large-zip64` to
exercise the materialized offsets and exact entry counts. See the [ZIP64 verification procedure](zip64-verification.md#packaged-conformance).

CI passes `--sevenz-write-evidence NEW_DIR` to validate the 7z that the
unpacked CLI creates with an empty `PATH`. The independent 7-Zip reader
extracts the named Unicode member to standard output. Verification checks its
exact bytes and confirms that the reader did not modify the archive. The
`bundle-evidence.json` records the reader version and command, named member,
content and created-archive digests, and the delivered package's provenance.
The workflow artifact includes the generated archive for independent replay. This optional
development check uses `7zz` on macOS and `7z` on Linux. On Windows it looks
for the installed 7-Zip under Program Files, then on `PATH`. ArcForge itself
uses its bundled backend.

On Windows the same option also proves the packaged
[self-extracting 7z](sevenz.md#self-extracting-archives-for-windows): the
unpacked CLI writes one from a small tree (text, a Cyrillic name, a
compressible and a random file, an empty file and an empty folder) with the
bundle's own `arcforge-sfx.exe`. The report must match the name, processor,
size and SHA-256. Before launching the archive, the verifier compares its
prefix with the bundled program. The `.exe` runs with `-y -o` into a new folder. Every
file it extracts must match the input by SHA-256, and a second run must
extract beside the first instead of overwriting it. Finally
`C:\Program Files\7-Zip\7z.exe` lists it with `l -slt`, which must read a
7z at the program's length with the same entries, and tests it with `t`.
Without 7-Zip there, the check fails and names the path. The result is the
`self_extracting` object of `bundle-evidence.json`. On Windows 11 on Arm
the verifier repeats this check with `--self-extracting=x64` in a separate
directory and records it under `self_extracting.compatible_x64`. The
Arm64 verification host must support x64 emulation.

### Backend check and injected faults

Before any archive command, `verify-package` fails early on a bundle whose
backends are missing or broken, with a message that names the part and
says to rebuild with `cargo xtask package --target TARGET`:

- Every executable and library ArcForge loads is present, a regular file,
  built for the target, and complete: the file holds every byte its ELF,
  Mach-O or PE headers place in it. These are the CLI, the GUI, the Linux
  alert helper, the Windows preview DLL and the macOS Quick Look extension.
- Each of them loads only what every supported system provides. On Linux
  that is glibc and libgcc, plus the GTK 4 and libadwaita libraries for
  the alert helper ([prerequisites](development.md)), with no RPATH or
  RUNPATH. On macOS it is system libraries under `/usr/lib` and
  `/System/Library`. On Windows, the static C runtime: no Visual C++ runtime DLL.
- The Linux helper starts.
- The unpacked CLI, with an empty `PATH`, reports through `doctor --json`
  that every codec library passed its self-check and the CLI is ready for
  archive operations, and the providers it registered and through `formats --json` each bundled
  provider record. Each provider built for the target must be available.
  Each provider opened by signature must be registered. A registered
  provider must have a record, with the same version. Each crate a record
  names must match `Cargo.lock` at this revision and the bundle's
  `DEPENDENCIES.json`. A mismatch is reported as version drift.

`verify-package` then proves that these checks catch real faults. It copies
parts of the verified bundle into fresh temporary folders and damages each
copy in one way:

| Fault | What the copy has |
| --- | --- |
| `missing-component` | No helper, DLL or Quick Look executable |
| `truncated-component` | That component cut to half its length |
| `wrong-architecture` | A CLI that claims the other CPU |
| `runtime-dependency-gap` | A CLI that loads a library the system does not provide: `libzstd.so.1` on Linux, `/opt/lib/libSystem.B.dylib` on macOS, `MSVCR120.dll` on Windows |
| `unexpected-license-input` | An extra file under `licenses/` in the unpacked bundle |
| `tar-backend-not-compiled-in` | A `doctor` report without tar-rs |
| `rar-backend-not-compiled-in` | A `doctor` report without rars |
| `provider-version-drift` | A `formats` report whose stream-rs crate differs from `Cargo.lock` |
| `codec-library-failed` | A `doctor` report whose first codec library failed its self-check |

Every copy must fail with the expected message. The evidence records the
providers and crates, and each fault with its message. `verify-release`
requires all nine faults to be detected.

### Packaged provider conformance

`verify-package` also runs provider conformance cases for TAR, the
compressed streams, RAR, package formats, and CAB from the unpacked bundle.
Every command runs with an empty `PATH`. ZIP and 7z use the smoke
commands above and their write evidence.

- **Reads.** The CLI lists, tests and extracts archives that other programs
  wrote:
  - the [TAR reference corpus](../tests/fixtures/tar-reference-corpus.txt):
    GNU, USTAR and PAX layouts and an XZ-compressed TAR, from GNU tar
    1.35, bsdtar 3.5.3 and XZ Utils;
  - one file per stream format from the
    [stream corpus](../tests/fixtures/stream-corpus.txt), including explicit
    `--open-as` reads of raw Deflate and raw LZMA2;
  - two RAR archives: field notes from RAR 6.24 and a solid RAR 7.23
    archive;
  - the AR, CPIO, CPGZ, DEB, RPM, XAR, and PKG cases from the
    [package corpus](../tests/fixtures/package-corpus.txt) that the
    [conformance manifest](../tests/fixtures/conformance-manifest.json) names;
  - a standalone cabinet and a set for each of Stored, MSZIP, and LZX
    from the [CAB corpus](../tests/fixtures/cab-corpus.txt). Each set
    opens from its second cabinet. The case input digest covers the names
    and bytes of every cabinet in the set.

  Each listing and test result must match the recorded members. Extraction
  compares file sizes and SHA-256 digests with the independent reference
  data and checks the output paths. It preserves AppleDouble files as bytes
  and selects regular files when the fixture has symbolic links or special
  files, so it works without permission to create those entries. Hard-link
  members must have the expected bytes whether the filesystem links or copies
  them. Every source fixture must be unchanged afterward.
- **Writes.** The CLI creates every TAR wrapper (`tar`, `tar.gz`, `tar.zz`,
  `tar.bz2`, `tar.xz`, `tar.lz`, `tar.zst`, `tar.br`), every stream format
  it writes, RAR 5, a standalone stored CAB, and a WIM. It then lists, tests
  and extracts each result.
- **Tests with unchecked data.** The cases check exit 11 and the outcome
  `unverified` when the fixture has entries without a checksum ArcForge can
  verify. The expected outcome for each package and cabinet fixture comes
  from the conformance manifest.

Each case records:

- an id `<format>/<label>/<operation>`. The label is the fixture's label in
  the provider conformance manifest, for example `tar-pax/pax.tar/list` or
  `rar/rar-6.24-field-notes/test`. A write is labeled `packaged-inputs`,
  with the compression for a compressed TAR, for example
  `tar-pax/packaged-inputs-xz/create`;
- the provider and format record ids from `formats --json`;
- the operation name from the support matrix;
- the fixture as `path#member`;
- the input digest, and a digest of the case's definition (`case_sha256`);
- the creator's name and version;
- the arguments;
- the exit code and a digest of the output;
- the elapsed time.

The core conformance harness, `arcforge.conformance-report`, uses the same
ids and fields, so a packaged case and the library case for the same
fixture share an id.

`--conformance-evidence NEW_DIR` copies each created archive into
`NEW_DIR`. [`scripts/verify_packaged_writes.py`](../scripts/verify_packaged_writes.py)
then reads each copy with a reader that shares no code with ArcForge:

| Archive | Reader |
| --- | --- |
| TAR | CPython's `tarfile` |
| gzip, zlib, bzip2, xz | CPython's `gzip`, `zlib`, `bz2` and `lzma` |
| lzip | raw LZMA1 in `lzma`, inside the lzip framing |
| Zstandard | Python 3.14's `compression.zstd`, Node.js or `zstd` |
| Brotli | Node.js or `brotli` |
| RAR | the official UnRAR from `ARCFORGE_UNRAR` |
| CAB | 7-Zip |

The members it reports must match what the CLI was asked to write. The
reader must leave the archive unchanged. `NEW_DIR/bundle-evidence.json`
keeps the archives, the request and the reader report for replay.

`verify-release` requires an independent reader that `passed`, with its name
and version, for every write case. The one exception is RAR on Linux ARM64,
for which RARLAB publishes no UnRAR: there the case carries `unavailable` with
the reason. The exception is in `reader_exceptions` of the
[conformance manifest](conformance.md#the-manifest), which the packaged and the
core evidence share. `verify-package --conformance-evidence` fails at once when
a reader is missing and not excepted, or when `ARCFORGE_UNRAR` names no file.

### Provider conformance reports

Each native CI leg also runs the provider conformance harness,
`cargo test -p arcforge-core --lib conformance`, with
`ARCFORGE_CONFORMANCE_REPORT` set, and uploads `TARGET.json`
([`arcforge.conformance-report`](conformance.md)) as the workflow
artifact `conformance-TARGET`, as the job's last step, so only from a leg
that passed every step. These reports are not release
assets: the asset set stays as listed below. `verify-release
--conformance-reports DIR` reads `DIR/TARGET.json` for every target. Each
report must:

- come from the release commit, from a checkout without changes;
- have run this revision's `tests/fixtures/conformance-manifest.json`;
- be made for its target. Only the x86_64 macOS report may say that it ran
  under `rosetta-2`;
- have exactly the cases that the manifest gives, each once, with the
  manifest's provider, format, operation, fixture, input digest and
  `case_sha256`. `verify-release` derives them from the manifest itself, so a
  shortened report fails;
- have passed every case;
- have an independent reader that passed, with its name and version, for every
  write, except where `reader_exceptions` says that the target has none.

In CI (`CI=true`) `verify-release` refuses to run without
`--conformance-reports`. The bundles job and the release workflow pass it. A
local run may omit the option and reports that the reports were not checked.

The same reports record support evidence, as
[Recording evidence again](conformance.md#recording-evidence-again)
describes. A run dispatched with `record_evidence` sets
`ARCFORGE_RECORDING_EVIDENCE=1` on every native leg. Push and pull request
runs never set it. After all six legs and the bundles job pass, its
`support-evidence` job writes `evidence.json` from the six reports with
`scripts/update_support_evidence.py`. It checks the result with `--check`
and uploads it as the `support-evidence` artifact. The job does not push.
Main does not record evidence: a recording run there would let stale
evidence through on every push.

### Performance report

`cargo xtask bench-package --report NEW_DIR` unpacks the verified package
and generates a fixed corpus: 1,002 files, about 14 MiB, made of many small
text notes, one incompressible file and one large table. The packaged CLI,
with an empty `PATH`, creates a ZIP, 7z, `tar.gz`, `tar.zst` and RAR archive
from it once each. For each archive it then measures:

- the index, with `list`;
- a selective read of one note in the middle, with `preview`;
- whole-archive throughput, with `test` and `extract`;
- the peak memory of one more extraction, read from BSD `time -l` on macOS
  or GNU `time -v` on Linux. Windows has no such program and records none.

Each timing is run three times, except creation. One more case measures
cancellation latency. `test` reads a 2 GiB bzip2 stream of zeros (32
copies of one 79-byte stream) with `--time-limit-seconds 1`. The report
records how long after the deadline the command exited.

`report.json` (`arcforge.package-performance` version 1) keeps every
sample, with the minimum, the median and the throughput. It also records:

- the runner's environment, OS, architecture, image and image version;
- the CPU model, logical CPUs and memory;
- the OS version;
- whether the CLI ran under Rosetta 2;
- what it did not measure: temporary disk use.

`summary.md` holds the same figures for the job summary.

Hosted runners differ too much between runs and machines for a timing
threshold, so the report gates nothing except a 120-second ceiling per
command. A command over the ceiling fails the step as a hang or a gross
regression. Hosted-runner results are accepted as they are. Measurements on
pinned hardware, and temporary disk use, are a manual check: see
[#673](https://github.com/stokaro/arcforge/issues/673).
The [command-line baseline](verification/cli-baseline/README.md) holds the
first such measurement, on one Linux x86_64 and one macOS arm64 machine.
The [workspace replay](verification/workspace-response.md) runs alongside
scheduled ZIP64 checks on Linux x64. It sets regression budgets for the
first visible rows, indexing, navigation, selection and cancellation.
Transfer times and process memory are reported separately.

Local packages may record a dirty source tree for development. Such a package cannot satisfy the release gate. Run native verification only for a bundle you intentionally built from trusted source: executing its binaries is part of the command.

## Windows installer

On Windows, `cargo xtask package` also builds
`arcforge-{version}-{target}.msi` from the staged bundle, with its `.sha256`
file. The [installer decision](decisions/windows-installer.md) records the
choices and the rejected alternatives. Packaging needs the .NET 8 SDK or
later; `dotnet tool restore` installs WiX 5.0.2 from
[`.config/dotnet-tools.json`](../.config/dotnet-tools.json), and the packager
checks the NuGet package's SHA-256 and runs WiX's ICE validation. Before
publishing the installer, the packaged CLI must recognize it as MSI and
list one copy each of `arcforge.exe` and `afc.exe` under Files at the staged
sizes. This also covers packages with an unpadded final data sector.
Equal numeric file versions participate in replacement so Restart Manager
can close a running development build before the upgrade removes it.
The MSI installs the bundle's files except `DEVELOPMENT-BUNDLE.txt`, so
the native `arcforge-sfx.exe` lands beside `arcforge.exe` and `afc.exe`.
The Arm64 MSI also installs `arcforge-sfx-x64.exe` there. The MSI check
compares each file with the bundle and verifies the machine type and
console subsystem of each extraction program.

| Requirement | Value |
| --- | --- |
| Windows | Windows 10 version 1809 (build 17763) or later, x64 or ARM64; CI runs Windows Server 2025 x64 and Windows 11 ARM64 |
| Runtime | None: the C runtime is linked statically |
| Desktop graphics | OpenGL 2.0 from the graphics driver. On ARM64 without a native OpenGL driver, the OpenCL, OpenGL, and Vulkan Compatibility Pack from the Microsoft Store. The CLI needs neither. |

```sh
msiexec /i arcforge-0.1.0-x86_64-pc-windows-msvc.msi                          # current user, no elevation
msiexec /i arcforge-0.1.0-x86_64-pc-windows-msvc.msi MSIINSTALLPERUSER=""     # all users, as administrator
msiexec /i arcforge-0.1.0-x86_64-pc-windows-msvc.msi INSTALLFOLDER="D:\Tools\ArcForge"
msiexec /i arcforge-0.1.0-x86_64-pc-windows-msvc.msi /qn START_MENU_SHORTCUT=0 DESKTOP_SHORTCUT=1
msiexec /i arcforge-0.1.0-x86_64-pc-windows-msvc.msi ADD_CLI_TO_PATH=1         # afc on PATH
msiexec /i arcforge-0.1.0-x86_64-pc-windows-msvc.msi ADDLOCAL=ArcForge         # install without archive previews in File Explorer
msiexec /i arcforge-0.1.0-x86_64-pc-windows-msvc.msi REMOVE=ExplorerPreview    # turn the previews of an installed ArcForge off
msiexec /i arcforge-0.1.0-x86_64-pc-windows-msvc.msi ADDLOCAL=ExplorerPreview  # and on again
msiexec /x arcforge-0.1.0-x86_64-pc-windows-msvc.msi                          # remove
```

| | Per user (default) | Per machine |
| --- | --- | --- |
| Files | `%LOCALAPPDATA%\Programs\ArcForge` | `%ProgramFiles%\ArcForge` |
| Start menu (default on) | the user's Programs folder | all users' Programs folder |
| Desktop (default off) | the user's desktop | public desktop |
| Registry | HKCU | HKLM |
| PATH, with `ADD_CLI_TO_PATH=1` | user PATH | system PATH |

Interactive setup offers both shortcuts and remembers either choice across
upgrades. On the first successful installation, **Choose file types** opens
Windows Settings for ArcForge. Choose the extensions there or select **Close**
to leave defaults alone. Later, run `arcforge --choose-file-types` to return.
The MSI and Explorer preview DLL both skip the
[reserved extensions](../release/windows/reserved-types.txt), including
Windows Installer packages, executables and Windows disk images.

The registry entries are ArcForge's ProgID for each eligible archive format and one
for Android packages, an `OpenWithProgids` value for each extension that has
no default program, the name, icon and types under
`Applications\arcforge.exe` (without an open command: Windows uses that key
for a portable copy too), `App Paths`, `Software\Stokaro\ArcForge` with its
`Capabilities`, the `RegisteredApplications` value, and the Explorer preview
handler: its class, its line in Windows' list of preview handlers and, under
`SystemFileAssociations`, one value per extension. An extension that another
program's handler previews stays with that program, also when it took the
extension after the installation. The package never changes an extension's
default or the user's choice. A type that Windows or another program opens
by default keeps that program, its name and its icon, and Open with offers
ArcForge beside it. A type without a default, such as `.lz`, opens in
ArcForge.

The MSI also installs File Explorer actions for a single selected item.
**Compress with ArcForge…** opens the normal creation review for a file or
folder. **Extract with ArcForge…** and **Test with ArcForge** appear for
the archive types with those shipped operations. They use the normal destination
review and archive test. **Open as folder with ArcForge** opens one
supported ZIP, 7z or TAR as a [read-only folder](automation.md#read-an-archive-as-a-folder-on-windows).
On Windows 11 the classic actions appear under **Show more options**.
The actions are registered separately from default programs and are
removed with the MSI. The optional [Windows 11 identity package](decisions/windows-installer.md#archive-folders)
is built and verified separately. It is outside the MSI and portable ZIP.
[Windows Application Registration](https://learn.microsoft.com/en-us/windows/win32/shell/app-registration)

Uninstallation removes every file, key, value and shortcut it added;
settings in `%APPDATA%\ArcForge` and user archives stay, and those types
open as before. The ZIP stays the portable mode and registers nothing.

An upgrade keeps the installation folder, the PATH choice and whether File
Explorer's previews are on without properties on its command line. Per-user and per-machine installations are
separate to Windows Installer, and an upgrade finds only the one of its own
context: upgrade a per-machine installation with `MSIINSTALLPERUSER=""`
again. Without it the installer stops and says so, instead of installing a
second copy for the current user. A per-machine installation does not look
for per-user ones, which may belong to other users. To switch contexts,
uninstall first. No property that chooses the folder is Secure: in a
restricted elevated installation, such as one under
`AlwaysInstallElevated`, a standard user's command line cannot point the
per-machine folder at a folder of their own.

### Installer lifecycle evidence

```sh
cargo xtask verify-msi --target x86_64-pc-windows-msvc --msi-evidence NEW_DIR --opengl MESA_OPENGL32_DLL
```

`verify-msi` changes the machine it runs on: it installs and removes the
package, edits file associations, PATH and local accounts. It runs only on a
disposable native machine of the MSI's own architecture: a GitHub-hosted
runner (`RUNNER_ENVIRONMENT=github-hosted`), or a throwaway container or
virtual machine that sets `ARCFORGE_MSI_DISPOSABLE=1`. ARM64 is never
checked under emulation. CI skips the step on a self-hosted Windows runner,
so such a run has no MSI evidence and `verify-release` fails for it. The keys the check changes itself are exported
first, and ArcForge's own per-user state (its settings and its recovery
folder `%TEMP%\arcforge-sessions`) is set aside, so an earlier ArcForge on
the machine cannot change what a first launch shows. Both are put back at
the end, also after a failure.
ArcForge itself starts with a `PATH` of the Windows folder alone, so no
developer tool or archiver of the runner can help it.
`--opengl` places a software OpenGL 2.0 driver beside the installed
application for the window checks; without it they use the machine's own
driver. `--no-desktop` skips the window checks, for a machine without an
interactive desktop, and writes no evidence. It builds two test packages from the delivered
bundle, an older version with an extra file and a version whose last step
fails, and runs [check_windows_msi.ps1](../scripts/check_windows_msi.ps1).
In order, the checks are:

1. The only executable action launches the installed ArcForge with a
   fixed argument from the first setup's finish button. The package has
   no scheduled executable action, embeds no helper binaries, defaults to
   per user, writes no extension default, `UserChoice` or `FileExts` key, no
   open command under `Applications\arcforge.exe`, makes no property that
   chooses the folder Secure, and targets this architecture.
2. A competing application becomes the user's handler for `.zip`, beside the
   `.zip` entries already there.
3. The unpacked ZIP runs from a folder with spaces and Cyrillic: its CLI
   passes check 7 and its desktop opens an archive. Afterward no registry
   entry, association, shortcut or PATH entry is left.
4. A failing installation rolls back completely. Here and in the other
   checks, a shortcut that another program has open may wait for the next
   restart, if Windows has it on its list.
5. A desktop-only installation keeps its choices across upgrade and
   removes the link on uninstall. The effective `.msi` handler stays intact.
   A per-user installation, at the full UI level a double click uses,
   installs exactly the bundle's files, the shortcut and the HKCU entries,
   and changes no default or user choice. Every type that had a program
   keeps it with its type name and icon; the types without one open in
   ArcForge, and the report lists them.
6. Open with lists ArcForge for every registered extension. A default that
   `.lz` gets later survives a repair, which takes ArcForge out of that
   type's list, and the next repair without it puts ArcForge back.
7. The installed CLI creates, lists, tests and extracts an archive with a
   non-ASCII name and returns 2 for a usage error and 4 for a missing file.
8. Without OpenGL 2.0 the installed application shows its startup failure
   dialog; a machine with OpenGL 2.0 records this check as skipped.
9. The Start menu shortcut starts ArcForge without a console window, and the
   unchanged window lets a logoff go on.
10. The Windows Shell opens the non-ASCII ZIP through the installed
    ArcForge ProgID. The competing default remains in place.
11. The Open with dialog offers ArcForge, read through UI Automation, and is
    captured.
12. Uninstallation removes everything and keeps the competitor, the archives
    and the settings.
13. The Explorer preview handler the package registers is the one `regsvr32`
    registers: the same class, the same list entry and the same extensions.
14. `REMOVE=ExplorerPreview` and `ADDLOCAL=ExplorerPreview` turn the
    previews off and on, an upgrade and a repair keep them off, and the DLL
    stays installed.
15. Another program's preview handler keeps its extension through an
    installation, an upgrade, a repair and the uninstallation, for the user
    and for the machine, also when it took the extension from ArcForge.
16. File Explorer previews the fixtures with the installed handler, loaded
    in `prevhost.exe`, and goes on after an upgrade that arrives while a
    preview is on the screen.
17. An older version is refused.
18. A failing upgrade rolls back to the older version.
19. An upgrade closes the running older version through Restart Manager,
    removes its obsolete file, keeps settings and starts ArcForge again.
20. `ADD_CLI_TO_PATH=1` and `ADD_CLI_TO_PATH=0` with a reinstallation add
    and remove the PATH entry.
21. Uninstallation removes a PATH entry.
22. The older version installed with `ADD_CLI_TO_PATH=1` and a non-ASCII
    `INSTALLFOLDER` upgrades without properties; the new version keeps the
    folder and a single PATH entry.
23. The same per machine, with `MSIINSTALLPERUSER=""` on both command lines.
24. A portable copy's `Applications\arcforge.exe` open command survives
    installation and uninstallation.
25. A per-machine installation uses Program Files, HKLM and the all-users
    shortcut, and nothing of the user's, and File Explorer previews with it.
26. Beside the older version installed per machine, a per-user installation
    of this version stops with a message that names `MSIINSTALLPERUSER=""`,
    and leaves nothing.
27. An installation folder with spaces, Cyrillic and Chinese works.
28. A standard account installs and removes the package without elevation.
    Windows Server refuses that by default (`DisableMSI`); on a server the
    check applies the Windows client rule and restores the policy.
29. Every type opens as it did with the competitor in place; then the saved
    keys are restored and every type opens as before the run.

The command writes `arcforge-{version}-{target}.msi.evidence.json` beside the
MSI. It records the MSI and bundle digests, the build metadata, WiX version,
package platform, the operating system and the result of each check, and the
installed inventory. `verify-release` requires every check to pass, except
check 8 with its single accepted reason, and the inventory to match the
bundle. The full report, logs, registry states and screenshots go to
`NEW_DIR`, which CI uploads as `msi-lifecycle-{target}`.

## macOS development disk image

`cargo xtask package --target {aarch64,x86_64}-apple-darwin` without
`--sign-macos` also writes `dist/arcforge-{version}-{target}-unsigned.dmg`
and its `.sha256` sidecar; with `--variant free` it is
`dist-free/arcforge-{version}-{target}-free-unsigned.dmg`, the image that CI
publishes and checks. The image holds the ad hoc signed `ArcForge.app`
from the ZIP, a link to `/Applications`, the window background in a hidden
`.background` folder, the volume icon, an empty `.fseventsd/no_log` that
keeps fseventsd from writing its event log into the image while it is
built, and the `.DS_Store` that lays out the window: a 640 × 400 point icon view without toolbar or sidebar, the app at
(170, 185) and Applications at (470, 185), 128-point icons. The volume is
HFS+, named "ArcForge Unsigned", compressed with LZFSE (`ULFO`) and not
encrypted. Only `hdiutil`, `xattr` and the system's file tools build it; it
attaches the read-write image with `-nobrowse -noautoopen` at a mount point
in a private temporary folder, so Finder never sees it, and Finder is never
scripted. Every file of the app gets the mode its ZIP entry records, and the
image carries no extended attributes but the volume's Finder info (a build
on a desktop Mac may also carry `com.apple.provenance`; see below). Before
compressing, `package` attaches the finished image read-only and checks its
root entries, since fseventsd writes only when a volume is detached. A `--sign-macos` build writes no
image: the paid direct download's notarized image is part of
[#61](https://github.com/stokaro/arcforge/issues/61). The free edition has an ad
hoc image and is never notarized. The
[decision record](decisions/macos-dmg.md) explains the layout, the format,
the images per architecture, the minimum macOS, the file types and the CLI
route, and compares them with BetterZip 6. User instructions are in
[docs/install-macos.md](install-macos.md).

```sh
cargo xtask package --target aarch64-apple-darwin
cargo xtask verify-package --target aarch64-apple-darwin
cargo xtask verify-dmg --target aarch64-apple-darwin
```

`verify-dmg` runs on a Mac, after `verify-package`'s checks of the ZIP,
which it repeats. It requires the image's checksum sidecar to match,
`hdiutil verify` to pass and `hdiutil imageinfo` to report an unencrypted,
checksummed `ULFO` image. It attaches the image read-only, hidden from
Finder, and requires:

- a read-only HFS+ volume named "ArcForge Unsigned" holding exactly
  `.DS_Store`, `.VolumeIcon.icns`, `.background` (only `background.tiff`),
  `.fseventsd` (only an empty `no_log`), `Applications` (a link to
  `/Applications`) and `ArcForge.app`;
- the background and volume icon to be the committed
  `assets/brand/macos/dmg/background-unsigned.tiff` and
  `assets/brand/ArcForge.icns`, and the volume's custom icon flag set;
- the `.DS_Store` to equal the one written again from the attached
  volume's catalog IDs and dates;
- the app's files, with their modes, to be exactly the ZIP's app, and
  `codesign --verify --deep --strict` and the extension's entitlements to
  pass on the copy in the image;
- every executable in the app to be built for the target, record the
  manifest's minimum macOS and load only libraries from macOS's own
  locations;
- no extended attribute but the volume's Finder info (the custom icon
  flag), apart from `com.apple.provenance`, which the kernel adds to files
  a provenance-tracked process writes, such as a build started from some
  terminal apps, and which a CI build does not have;
- the bundled CLI to print its version when started from the image with an
  empty `PATH`.

It then writes `{image}.evidence.json`, evidence class
**`native-disk-image`**: the image's and the ZIP's names and SHA-256, the
build metadata, the host target (and `"translation": "rosetta-2"` for
x86_64 on Apple silicon, as for the ZIP), the format, file system, volume
name and root entries, the minimum macOS, `"signature": "ad-hoc"`, the
digest of the app's files (`app_tree_sha256`: each file's path, mode and
SHA-256 in path order) and the SHA-256 of the CLI's version output. A
failing attempt removes earlier evidence first. `verify-release` checks the
sidecar and this evidence on any host, and computes `app_tree_sha256` again
from the ZIP's app, so the image's app must be the delivered ZIP's.

[scripts/check_macos_dmg_install.py](../scripts/check_macos_dmg_install.py)
checks the install itself. It changes the Mac it runs on: it installs into
`/Applications`, turns Gatekeeper's assessments on if they are off, and
scripts Finder. So it runs only on a GitHub-hosted runner
(`GITHUB_ACTIONS=true` with `RUNNER_ENVIRONMENT=github-hosted`) or a test
VM started with `ARCFORGE_DISPOSABLE_MAC=1`, and refuses to run anywhere
else, a self-hosted runner included.

The image is opened with Finder as a quarantined download and Finder must
open the window the `.DS_Store` describes; the app is dragged onto
Applications in that window with the mouse, as a user does; Gatekeeper must
reject the quarantined copy; the app is opened, the alert answered with
Done, and the app allowed the way a user of the free edition does: System
Settings → Privacy & Security → Open Anyway, Open Anyway in the alert that
follows, and an administrator's name and password. macOS fills in the name
of the account the check runs as. The check does not know that account's
password, so on the disposable runner it first sets a new random one, with
`sysadminctl -resetPasswordFor` or, if that is refused or the prompt does
not accept it, with `dscl`'s `passwd`; the password reaches them and the
prompt only through standard input or the environment and is never recorded.
Each window is captured and its text read through Accessibility and from the
capture. Once the prompt is answered, the app must start from
`/Applications`, not translocated, and start again without asking. If macOS
refuses both resets, as it does on GitHub's runners, where the account holds
the volume's SecureToken, or the prompt accepts neither password, the check
presses Cancel, records that administrator authentication was not exercised,
and goes on without failing. The upgrade's copy, dragged over the older app
with Finder's Replace, goes through the same path. If Open Anyway fails, the
check fails and says so. In both cases it removes the quarantine, and
records that it did, so that the later scenes still run. The app opens an
archive, the CLI runs through a link with nothing else on `PATH`, Launch
Services' default apps are compared before and after, the Quick Look
extension's registration is followed through upgrade and uninstall, and
Finder moves the app to the Trash. A step that Finder or `hdiutil` refuses
fails the check; where it falls back to go on, the fallback is recorded and
the check still fails.

The drag ends with a prompt drop. Finder opens a folder that a drag rests
on, and a drop then goes to whatever the new window has under the pointer.
So right before the drop the check requires that the image's own window is
still at the drop point. If it is not, the check cancels the drag and fails
with the windows it found there. It never drags twice. Whenever the app does
not arrive in Applications, the report also says where it went, and the
screen before and after the drag is kept.

CI runs it on main only; pull requests skip it. The **Disk image install
macOS 15 ARM64** job (`macos-dmg-install`) takes the aarch64 image the
native leg built to a fresh Apple silicon `macos-15` runner. It runs on
pushes to main and on runs started by hand on main, and not for a signed
build, which has no development image. It waits for the slowest native
leg, so on a pull request it would add its whole run to every check. The
upgrade scene starts from the
app of the latest green push to main; when no such app can be fetched with
the workflow's token (none yet, or its artifact expired after 14 days), the
job skips that scene with a notice and records the reason in `older.json`,
and this alone never fails it. The job uploads `report.json`, the captures
and `older.json` as `dmg-install-evidence-aarch64-apple-darwin`. Before a
release, the probe workflow runs the same check on both images. For #58,
all three jobs in run `48532416541` verified installation, the CLI archive
round trip, Finder replacement of an older app, retention of settings and
archives, and removal of the app's registrations. The committed reports
record Apple silicon on macOS 15 and 26 and native Intel on macOS 15.
Those jobs canceled the administrator prompt and removed quarantine to
continue. A separate three-runner probe passed Open Anyway with
authentication. These are development-image checks. The universal image
gets a separate install check on Apple silicon and Intel without the
upgrade scene.
[Install and upgrade reports](../screenshots/macos-dmg/README.md) ·
[Authenticated Open Anyway probe](https://github.com/stokaro/arcforge/actions/runs/48522364485).

On `main` at `4e613aa0e`, all three macOS 15.8.3 reports recorded an
installed launch, a nine-command ZIP and 7z CLI check, and removal of the
app's registrations while preserving the sample archive. The native
Apple silicon image also replaced an older install and preserved its
settings. The universal image was checked on both architectures,
including on an Intel host without Rosetta.
[Apple silicon image](https://github.com/stokaro/arcforge/actions/runs/49114960390/job/151110664240) ·
[Universal image on Apple silicon](https://github.com/stokaro/arcforge/actions/runs/49114960390/job/151111691903) ·
[Universal image on Intel](https://github.com/stokaro/arcforge/actions/runs/49114960390/job/151111691918).

### Quick Look extension lifecycle

The extension has no installer of its own in any edition: it is installed,
updated and removed with the app, and macOS registers it. Each edition must
show the same lifecycle, through its own install route:

1. **Install.** After the app is installed and opened once, `pluginkit -m
   -v -i com.stokaro.arcforge.quicklook` lists exactly one registration,
   from the installed app, with the app's version, and Quick Look runs that
   copy's executable for an archive only ArcForge previews. Other Quick
   Look extensions and the default apps of other apps' formats are
   unchanged.
2. **Install again and update.** The same, with the new copy's executable;
   no registration of the replaced copy remains.
3. **Disable and enable.** The System Settings switch and `pluginkit -e
   ignore|use` set the same election; with the extension off, Quick Look
   never launches it.
4. **Failed update.** A copy that stopped midway or a changed executable
   leaves a state `codesign --verify` reports and the user's route (install
   the app again) recovers, with one registration and no orphan.
5. **Uninstall.** Once the app is gone, no registration and no Launch
   Services record of an existing copy remain, and other extensions and
   default apps are as before the install.
6. **Another app's extension.** Which extension serves a shared type comes
   from the Quick Look host, never from declarations, and switching the
   other extension off gives the type to ArcForge.

| Edition | Install, update, uninstall | Status |
| --- | --- | --- |
| Free GitHub build, ad hoc signed | Disk image, Finder copy and Replace, Trash | Checked natively, below |
| Paid direct download, Developer ID and notarized | The same disk image route; Gatekeeper opens the app without Open Anyway | Not verified (#61): run the check below on the notarized image, and the manual test #667 on a real install: the first open registers the extension without a Gatekeeper alert |
| Mac App Store, reduced (no Open in ArcForge, no sandbox exception) | The App Store installs into `/Applications` and updates in place; deletion from `/Applications` or Launchpad | Not verified (#635), manual test #668: the six points above through the store's install, an update the store applies, and deletion from Launchpad and from Finder; that the store's update keeps the user's election; and that the extension carries no temporary sandbox exception |

[scripts/check_macos_quicklook_lifecycle.py](../scripts/check_macos_quicklook_lifecycle.py)
checks the free build's disk image, the build a test Mac can install. Like
the install check it changes the Mac it runs on and runs only on a
GitHub-hosted runner or a test VM started with `ARCFORGE_DISPOSABLE_MAC=1`.
It turns Gatekeeper's assessments on if they are off, and tries to turn
them back off at the end; macOS 15 and 26 refuse that from the command
line, and the report records it. It builds and registers a test-only competing extension for ZIP and
7z (`scripts/macos_quicklook_competitor.swift`, signed ad hoc, identifier
`test.arcforge.quicklook-competitor.preview`) from `~/Applications`, and
removes it at the end. Each scene records ArcForge's registration as
`pluginkit -m -v` prints it, every Quick Look extension with its election,
the default apps of ArcForge's types and fixture files, and Quick Look
previews in `qlmanage` (and, for ZIP, Finder's Space): which extension the
host launched, from RunningBoard's lines in the host's log, which one
showed the preview, from the extensions' own log lines, and, for
ArcForge's, the inode of the executable the extension process runs
(`lsof`), which must be the installed file's. The scenes are listed in the
script; the System Settings route is automated where the check finds the
switch, and `pluginkit -e` repeats each change, so the two routes are
compared on every run.

A launch in the host log can precede the first request to the extension.
For an expected preview, the check restarts `qlmanage` once only if the
host was still running without any window, no extension logged a request
or even built its view, and no alert, crash or competing launch was seen.
The first observation remains in `stalled_attempt`. The second attempt
must show the expected preview and pass the same executable checks.
Finder and disabled-provider observations never restart.

The **Quick Look lifecycle macOS 15 ARM64** job (`macos-quicklook-lifecycle`)
runs it on main only, like the disk image job, on the aarch64 image of the
same run and with the app of the latest green main build to upgrade from,
and uploads `report.json` and the captures as
`quicklook-lifecycle-evidence-aarch64-apple-darwin`. Before a release, a
probe workflow runs it on both images, on Apple silicon macOS 15 and 26 and
on Intel macOS 15; [its evidence](../screenshots/quicklook-lifecycle/README.md)
records such a run and what macOS did. The user's route of the manual
test #666 ran in test VMs on Apple silicon macOS 12, 13 and 14, recorded in
the same evidence. What no runner or test VM can show stays a manual test:
macOS 11 and Intel Macs before macOS 15 (#666), and another archive app's
extension beside ArcForge's (#669).

## Universal macOS bundle

The universal bundle holds the Apple silicon and the Intel code in one
application, so a user need not know which Mac they have (#570). It is
merged from the two macOS bundles of one revision, and the per-architecture
bundles stay part of the release. Nothing is compiled again: the code in it
is the code each native job built, tested and packaged.

```sh
cargo xtask package --target aarch64-apple-darwin
cargo xtask package --target x86_64-apple-darwin
cargo xtask package-universal
cargo xtask verify-package --target universal-apple-darwin
cargo xtask verify-dmg --target universal-apple-darwin
```

`package-universal` runs on a Mac, takes both ZIPs and their checksums from
`dist` (or `--directory DIR`) and writes
`arcforge-{version}-universal-apple-darwin.zip`, its `.sha256` and the
unsigned disk image beside them. It needs no credentials; like every
development bundle, the result is signed ad hoc and its image is labeled
unsigned. The steps are:

1. Both ZIPs pass the release gate's inspection against the checkout: the
   commit, version, clean state and manifest in `BUILD-INFO.json`, the
   exact file list, the licenses and the executables. A difference names
   the field.
2. `lipo -create` joins each Mach-O file: the application, the embedded and
   the standalone CLI and the Quick Look extension. A Mach-O file is
   recognized by its content, so a new executable is joined too.
3. Every other file must exist in both bundles with the same bytes. Only
   the files that name the target or belong to a signature are left out and
   written again: `BUILD-INFO.json`, `DEPENDENCIES.json`,
   `DEVELOPMENT-BUNDLE.txt`, the resource seals and, in a signed build, the
   signing report and the ticket. Both package inventories must be equal
   apart from the target they name.
4. The bundle is signed last, because a signature seals what merging
   changes. `--sign-macos` then signs with the Developer ID and notarizes
   the merged application through the same helper as the per-architecture
   bundles ([signing](#macos-developer-id-signing)).

`BUILD-INFO.json` has the fields of every bundle, with the target
`universal-apple-darwin`, and `merged_from`: the name and SHA-256 of the
two archives. A per-architecture bundle that is packaged again makes the
universal one stale, and the release gate refuses it.

`verify-package` and `verify-release` need the two per-architecture ZIPs
beside the universal one and compare them. Every Mach-O file must hold exactly
one x86_64 and one arm64 slice; a missing slice, a third one, arm64e,
overlapping slices or data after the last one fails. Each slice must be the
file it was merged from. Signing again replaces the code signature, which ends
the slice, and with it three numbers: the signature's size in
`LC_CODE_SIGNATURE` and the file and memory size of the `__LINKEDIT` segment.
The comparison leaves out the signature and these numbers, and every other
byte must be equal. The comparison reads the files itself, so the gate runs on
any host. The minimum macOS and the system libraries are checked for each
slice, and the signed entitlements of the extension too: `codesign --verify`
covers all slices, but `codesign --display` shows one unless it is told which.

Both architectures share a product minimum (12.0 for ArcForge with
purchases, 11.0 for the other variants), so `LSMinimumSystemVersion`
states it for the whole bundle. The manifest is refused if the two rows
ever differ: the bundle would then need
`LSMinimumSystemVersionByArchitecture`, which the packager does not write.
Launch Services reads the key before anything runs: on macOS 15, a copy of
the bundle that asks for a newer system fails with -10825 and the system's
own alert on both architectures, and no process starts.

The native checks run on each kind of Mac. `verify-package` and
`verify-dmg` write one evidence file per architecture, such as
`…-universal-apple-darwin.x86_64.evidence.json`, with the hardware and
system in `machine`, and in the package's evidence the size and code
digest of every slice in `slices`. An x86_64 toolchain on Apple silicon is
refused, and so is evidence that names Rosetta 2, so Intel evidence always
comes from an Intel Mac. The CLI must also report the architecture it was
expected to run.

In CI the **Universal macOS bundle** job merges the packages of the native
legs on an Apple silicon runner, and **Universal bundle on {target}** checks
the result on `macos-15` and on `macos-15-intel`: the package check with
its archive commands and conformance cases, the disk image, and then the
[install check](#macos-development-disk-image) without the upgrade scene.
They wait for the native legs, so they run on main and in a signed build
only.

Times of the macOS jobs in unsigned CI runs on 2026-12-11. The run without
the universal bundle is a pull request's,
[48737076829](https://github.com/stokaro/arcforge/actions/runs/48737076829);
the run with it is a rehearsal on a branch,
[48803985968](https://github.com/stokaro/arcforge/actions/runs/48803985968).

| Job | Without | With the universal bundle | Limit |
| --- | --- | --- | --- |
| Native aarch64-apple-darwin | 34:28 | 56:12 | 60 min |
| Native x86_64-apple-darwin | 72:18 | 68:27 | 90 min |
| Universal macOS bundle | | 4:02, 3:45 | 30 min |
| Universal bundle on aarch64-apple-darwin | | 7:20, 7:36 | 45 min |
| Universal bundle on x86_64-apple-darwin | | 11:37, 14:42 | 45 min |

The universal jobs ran twice, because the Windows ARM64 leg had to be
repeated. The merge and the slower of the two checks add 16 to 19 minutes
between the last native leg and the complete bundle set, plus any wait for a
macOS runner. The universal bundle adds no step to the native legs. The
aarch64 leg was also slow without it: 50:12 in
[48766904759](https://github.com/stokaro/arcforge/actions/runs/48766904759),
where the tests and the release build took longer too, so its limit leaves
little room. A signed build also waits for Apple in the merge job, whose
limit is then 90 minutes; that wait has not been measured.

For unsigned Apple silicon builds, the source job runs `cargo xtask check`
alongside the native packaging job. The complete bundle set requires both
jobs to pass. Signed builds keep the source check in the native job.
The source job uses its own Rust cache, and the native job retains package
verification, Quick Look, and its desktop checks.

Before the split, ten green Apple silicon legs on December 12 and 13 took
43.18 to 74.03 minutes, with a median of 53.21 minutes. In the slowest leg,
source checks took 30.45 minutes, packaging 14.83 minutes, Quick Look
8.10 minutes, and GUI capture 7.03 minutes. Issue #816 tracks the target
of keeping the slowest of ten green runs under 45 minutes.
[Slowest measured job](https://github.com/stokaro/arcforge/actions/runs/49084099168/job/150985788265).

Ten unsigned runs with this split passed all six native targets and the
complete bundle set. Both Apple silicon jobs ran for less than 45 minutes
in each run. The slowest source check took 28:31 and the slowest native
package job took 41:15.

| Commit | Apple silicon source checks | Apple silicon native package | Complete bundle set |
|---|---:|---:|---|
| `3c9b2e994` | [28:31](https://github.com/stokaro/arcforge/actions/runs/49098766035/job/151032202791) | [31:21](https://github.com/stokaro/arcforge/actions/runs/49098766035/job/151032202884) | [Passed](https://github.com/stokaro/arcforge/actions/runs/49098766035/job/151058726935) |
| `43fd3cb69` | [26:43](https://github.com/stokaro/arcforge/actions/runs/49108533080/job/151063009891) | [35:28](https://github.com/stokaro/arcforge/actions/runs/49108533080/job/151063010025) | [Passed](https://github.com/stokaro/arcforge/actions/runs/49108533080/job/151088324231) |
| `68b8a60a1` | [24:44](https://github.com/stokaro/arcforge/actions/runs/49134005876/job/151143871069) | [30:02](https://github.com/stokaro/arcforge/actions/runs/49134005876/job/151143871152) | [Passed](https://github.com/stokaro/arcforge/actions/runs/49134005876/job/151173734661) |
| `7f46cb789` | [25:55](https://github.com/stokaro/arcforge/actions/runs/49139336281/job/151160666949) | [41:15](https://github.com/stokaro/arcforge/actions/runs/49139336281/job/151160667055) | [Passed](https://github.com/stokaro/arcforge/actions/runs/49139336281/job/151191002932) |
| `b6f83f5cc` | [24:11](https://github.com/stokaro/arcforge/actions/runs/49169333643/job/151256674839) | [28:03](https://github.com/stokaro/arcforge/actions/runs/49169333643/job/151256674894) | [Passed](https://github.com/stokaro/arcforge/actions/runs/49169333643/job/151286968703) |
| `b6f83f5cc` | [24:56](https://github.com/stokaro/arcforge/actions/runs/49174460508/job/151273065008) | [33:19](https://github.com/stokaro/arcforge/actions/runs/49174460508/job/151273065138) | [Passed](https://github.com/stokaro/arcforge/actions/runs/49174460508/job/151304509756) |
| `05f332ad6` | [24:52](https://github.com/stokaro/arcforge/actions/runs/49197164688/job/151346186907) | [41:04](https://github.com/stokaro/arcforge/actions/runs/49197164688/job/151346187014) | [Passed](https://github.com/stokaro/arcforge/actions/runs/49197164688/job/151375995288) |
| `05f332ad6` | [24:52](https://github.com/stokaro/arcforge/actions/runs/49197174362/job/151346207180) | [38:43](https://github.com/stokaro/arcforge/actions/runs/49197174362/job/151346207255) | [Passed](https://github.com/stokaro/arcforge/actions/runs/49197174362/job/151380032414) |
| `05f332ad6` | [21:46](https://github.com/stokaro/arcforge/actions/runs/49197167899/job/151346222587) | [39:36](https://github.com/stokaro/arcforge/actions/runs/49197167899/job/151346222710) | [Passed](https://github.com/stokaro/arcforge/actions/runs/49197167899/job/151381985181) |
| `6752ea252` | [22:35](https://github.com/stokaro/arcforge/actions/runs/49201286678/job/151359602862) | [32:29](https://github.com/stokaro/arcforge/actions/runs/49201286678/job/151359602868) | [Passed](https://github.com/stokaro/arcforge/actions/runs/49201286678/job/151393917289) |

An earlier [candidate run](https://github.com/stokaro/arcforge/actions/runs/49130042219)
at `68b8a60a1` finished the Apple silicon source and package jobs in 23:32
and 37:24. Its [Windows x64 native check](https://github.com/stokaro/arcforge/actions/runs/49130042219/job/151131110314)
reported the opening Inspector divider going from 12 to 0 pixels before its
297-pixel endpoint. That run failed and is excluded from the count.

The [Windows diagnostic replay](https://github.com/stokaro/arcforge/actions/runs/49138966264)
used the packaged x64 application from the same source commit on the
Windows Server 2025 runner desktop at 96 DPI. All three openings reached
297 pixels with monotonic measured widths. The original failure came from
the CI debug executable. A recurrence needs the sampled pixel strips on
both sides of the reported reversal to distinguish the composition
measurement from a genuine reversal.

The [next candidate](https://github.com/stokaro/arcforge/actions/runs/49149262836/attempts/2)
finished the Apple silicon source and package jobs in 27:56 and 35:27.
[Windows x64](https://github.com/stokaro/arcforge/actions/runs/49149262836/job/151224044665)
passed the MSI check and uploaded its evidence. It timed out at 90 minutes
while saving the Rust cache, and the complete bundle set was skipped. This
run is excluded. At that point both Windows jobs received a 105-minute
limit to leave room for cache publication.

The Windows x64 job has 165 minutes. It took nearly 134 minutes on
[main](https://github.com/stokaro/arcforge/actions/runs/52215947880/job/161470917745)
and reached the previous 135-minute limit during the
[MSI checks](https://github.com/stokaro/arcforge/actions/runs/52224435983/job/161498363286).
Windows ARM64 and unsigned Apple silicon packaging have 135 minutes.
The [Apple silicon Quick Look run](https://github.com/stokaro/arcforge/actions/runs/52437021000/job/162211072385)
reached the former 75-minute limit after 21 Finder previews, before the GUI
scenes could start. The Rosetta job reached
90 minutes during the [toolbar check](https://github.com/stokaro/arcforge/actions/runs/49880640649/job/153716621464)
and again during [Quick Look](https://github.com/stokaro/arcforge/actions/runs/49890144777/job/153749587192)
on December 16. It later [ran out of time after 135 minutes](https://github.com/stokaro/arcforge/actions/runs/52454221695/job/162268238508)
with 48 Quick Look images and the GUI scenes still ahead. The Intel macOS
job now allows 180 minutes for the build and every desktop check, about
half again as long as a [successful 122-minute run](https://github.com/stokaro/arcforge/actions/runs/52187934231/job/161432778388).
Individual steps still enforce their own deadlines.

## macOS Developer ID signing

The tag workflow calls CI with `sign_macos: true` and passes these organization
secrets explicitly: `APPLE_CERTIFICATE_BASE64`, `APPLE_CERTIFICATE_PASSWORD`,
`APPLE_SIGNING_IDENTITY`, `APPLE_TEAM_ID`, `APPLE_API_KEY`, `APPLE_API_KEY_ID`,
and `APPLE_API_ISSUER_ID`. The certificate is a password-protected PKCS#12
identity encoded in Base64; the API key is the raw `.p8` text of an App Store
Connect team key. The helper imports the API key with `notarytool
store-credentials --keychain` into the encrypted temporary keychain, then uses
that keychain profile for upload, polling and logs. Apple's loader requires a
regular key file: the import creates it atomically with mode `0600` inside a
private `0700` temporary directory and removes it immediately after import,
including failed imports and handled termination. Standard input is disabled
so an unexpected credential prompt cannot hang the job. The expected V-Media
team is `G663WAP3L2`. Neither secret
values nor a persistent credential keychain belong in the repository.

The API key is plaintext during this short import window. This design trusts
the signing runner's user account and runs only on trusted, ephemeral
GitHub-hosted macOS runners. The key is absent during the potentially long
Apple wait and is never included in diagnostic artifacts. Static analysis of
the temporary plaintext write requires review of these permissions, lifetime
and runner restrictions; no scanner exclusion or suppression is applied.

`cargo xtask package --target aarch64-apple-darwin --sign-macos` finishes the
normal bundle layout, then runs `scripts/macos_sign.py`. The helper creates a
private temporary directory and keychain, imports the identity, and signs the
embedded CLI before the outer application bundle, with hardened runtime and a
secure timestamp. The standalone CLI is copied from the signed embedded CLI,
so both copies remain byte-identical. The Quick Look extension is signed with
the same identity, hardened runtime, a secure timestamp and its own
entitlements after the CLI and before the application, so notarization of
the bundle covers it. `python3 scripts/macos_sign.py ad-hoc DIR` runs the
same signing order and checks with the ad hoc identity and no credentials;
`cargo xtask package` signs every macOS development bundle this way.
The bundle has no dynamic libraries or nested frameworks; adding executable
components must update this explicit signing and inventory contract.

The helper submits a temporary `ditto` ZIP containing both the application and
the standalone CLI. It records the submission ID before waiting, requires
`Accepted` within 60 minutes, retrieves the Apple diagnostic log, staples the
application and validates its ticket. A standalone executable cannot be
stapled and uses Apple's online ticket lookup. A failure, rejection or timeout
fails packaging; it never falls back to unsigned release output. The private
keychain and credential files are removed on success, exceptions and handled
termination. GitHub-hosted runners are ephemeral; no credential directory is
uploaded as an artifact.

The signed bundle replaces the ad hoc resource seals of the development
layout and adds exactly two files to it:

- `MACOS-SIGNING.json`, with the source build metadata, Apple submission ID,
  `Accepted` status, team ID and hashes of the signed binaries, the
  extension's executable and resource seal, and the ticket files.
- `ArcForge.app/Contents/CodeResources`, the stapled ticket.

The final stored ZIP preserves these regular files. Its checksum and native
command evidence are generated only after signing and stapling. Native
`verify-package` checks the hashes, runs `codesign --verify --deep --strict`,
validates each executable's Developer ID, team, hardened runtime and timestamp,
the extension's included, requires the App Sandbox entitlement in the
extension's signature, then runs `stapler validate` and Gatekeeper assessment on the extracted app.
It also runs the existing twenty-four command checks from the extracted bundle.
This verifies the actual shipped ZIP, including preservation of its ticket.

`verify-release --sign-macos` requires this signed evidence for both macOS
targets and for the universal bundle. Its portable metadata checks bind the
report to the delivered bytes and source revision; Apple's cryptographic
validation runs on the native Mac before the evidence is uploaded. The report
is trusted CI evidence, not an independent signature. Signing adds no asset,
because the signing report is inside each macOS ZIP. Apple submission
responses and logs are separate workflow artifacts named
`notarization-{target}`.

### Test without creating a release

Run the existing **CI** workflow manually on the intended branch:

- `macos_signing_smoke: true` runs only a small native probe application, with a
  CLI and an extension like ArcForge's, through the production signing helper,
  Apple's service, stapling and a ZIP extraction/verification round trip. It
  verifies credentials and packaging mechanics; it does not build or prove
  ArcForge's application behavior.
- `sign_macos: true`, leaving `macos_signing_smoke: false`, runs the complete
  six-target product build and verification with signed macOS bundles, the
  universal one included. It uploads the macOS packages
  [encrypted](#signed-packages-in-a-public-repository), and does not create a
  GitHub release.

For #776, the credential smoke on `9344ce3b0` signed the app, both CLI
copies, and its nested Quick Look extension with the configured Developer
ID. Apple accepted the probe, and the job verified the stapled ticket
after the stored ZIP round trip.
[Credential smoke job](https://github.com/stokaro/arcforge/actions/runs/49126890934/job/151120647918).

Only trusted same-repository manual runs and the version-tag caller use these
secrets. Ordinary PR builds keep `sign_macos: false` and require no Apple
credentials. The smoke job allows 75 minutes; signed macOS native jobs allow
135 minutes for the build, Apple wait and final verification, and the signed
merge 90. An unfinished Apple submission remains a failed run: its ID and status
are retained for diagnosis, and no success is claimed for `In Progress`. A wait
timeout can leave Apple still processing the submission; it does not establish a
rejection.

References: [Apple distribution signing](https://developer.apple.com/documentation/xcode/creating-distribution-signed-code-for-the-mac/),
[custom notarization workflows and stapling limitations](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow/),
[Apple's credential and keychain workflow](https://developer.apple.com/documentation/technotes/tn3147-migrating-to-the-latest-notarization-tool),
[GitHub macOS certificate installation](https://docs.github.com/en/actions/how-tos/deploy/deploy-to-third-party-platforms/sign-xcode-applications).

## Debian 13 KDE companion

The separate [Debian 13 companion workflow](https://github.com/stokaro/arcforge/actions/workflows/kde-companion.yml)
builds the optional Qt alert helper as native amd64 and arm64 `.deb` files.
It checks each installed binary's startup contract and includes the source
commit, package metadata, runtime library versions, and a checksum in the
workflow artifact. The packages use Debian's system libraries and install
to `/usr/libexec/arcforge`. See the [companion setup](../crates/platform-linux/README.md#debian-13-companion-package).

## C library packages

Each unsandboxed target also delivers `libarcforge`, the [C library](library.md),
from the build that made its bundle: `cargo xtask package` adds `-p arcforge-ffi`
to the bundle's Cargo build and writes
`arcforge-library-{version}-{target}{variant}.{zip|tar.gz}` with its `.sha256`.
The App Store variant and the universal bundle have no library package. A macOS
package in an unsigned build carries `-free` like the bundle, and its library
reports what the free edition does.

| Target | Shared library | Static library | Also |
| --- | --- | --- | --- |
| Linux | `lib/libarcforge.so.0`, soname `libarcforge.so.0`; `lib/libarcforge.so` is a linker script that names it | `lib/libarcforge.a` | `lib/pkgconfig/arcforge.pc` |
| macOS | `lib/libarcforge.0.dylib`, install name `@rpath/libarcforge.0.dylib` | `lib/libarcforge.a` | `ArcForge.xcframework` with the static library and a module map |
| Windows | `bin/libarcforge.dll` with the import library `lib/libarcforge.lib` | `lib/libarcforge_static.lib` | `lib/windows.0.52.0.lib`, which the static library needs, from the locked `windows_*_msvc` crate |

Every package also holds `include/arcforge.h`, the guide as `README.md`,
`LICENSE`, `NOTICE`, `THIRD_PARTY_NOTICES.md`, `licenses/`, `DEPENDENCIES.json`
and the bundle's `BUILD-INFO.json`. The bundle writer accepts regular files only,
so Linux gets a one-line GNU ld script, `INPUT(libarcforge.so.0)`, instead of a
development symlink. The packager checks the soname of the Linux library and, on
Windows, that the DLL exports every function the header declares.

`cargo xtask verify-library --target TARGET [--variant VARIANT]` runs on the
native target after `verify-package`, Rosetta counting as native for the x86_64
macOS leg. It unpacks the package, checks its checksum, its exact file set, that
the header, guide and notices are the repository's and that `BUILD-INFO.json`
is the bundle's. Then it:

1. builds `crates/ffi/tests/c/arcforge_test.c` as C11 with all warnings as errors
   against the shared library (through `pkg-config` on Linux) and against the
   static library, and runs both: listing, extraction under limits, cancellation
   from the progress callback, error paths, a refused path escape, and a source
   archive left unchanged by a failed update;
2. on x86_64 Linux, builds and runs it once more with AddressSanitizer and leak
   detection;
3. compares the library's capability report with `formats --json` of the
   bundle's CLI;
4. builds `crates/sdk/examples/archive.rs` as a program outside the workspace,
   with the locked dependency versions, and runs it.

It writes `{package}.evidence.json` (schema 1, class
`native-library-programs`) with the package digest, the build, and each step's
result. `verify-release` requires the package, checksum and evidence of each
target, checks the package again without running it, and refuses evidence whose
digest, build or step results do not match, or that lacks AddressSanitizer on
x86_64 Linux or has it elsewhere.

The library files are not signed with a Developer ID, in a signed build as
well: the macOS linker signs them ad hoc. A program that ships the library signs
it with its own identity; signing the package itself is left to the signing
work of #61.

## Complete artifact set

For every manifest target, the expected assets are:

1. `arcforge-{version}-{target}.{zip|tar.gz}`.
2. The archive's exact filename followed by `.sha256`.
3. `arcforge-{version}-{target}.evidence.json`.

Each target except the App Store variant also delivers its [C library package](#c-library-packages):

4. `arcforge-library-{version}-{target}{variant}.{zip|tar.gz}`.
5. The package's exact filename followed by `.sha256`.
6. The package's exact filename followed by `.evidence.json`.

Each Windows target adds:

7. `arcforge-{version}-{target}.msi`.
8. `arcforge-{version}-{target}.msi.sha256`.
9. `arcforge-{version}-{target}.msi.evidence.json`.

An unsigned build also adds, for each macOS target:

7. `arcforge-{version}-{target}-unsigned.dmg`.
8. The image's exact filename followed by `.sha256`.
9. The image's exact filename followed by `.evidence.json`.

In an unsigned build the macOS files are the free edition, so every macOS asset name includes `-free` after the target, including universal. Signed macOS files use the full edition.

The universal macOS bundle is one more archive with its checksum, and it has one native evidence file per architecture:

1. `arcforge-{version}-universal-apple-darwin.zip` and its `.sha256`.
2. `arcforge-{version}-universal-apple-darwin.{x86_64|aarch64}.evidence.json`.
3. In an unsigned build, `arcforge-{version}-universal-apple-darwin-unsigned.dmg`, its `.sha256` and its `.{x86_64|aarch64}.evidence.json`.

A release therefore requires **56 files** in an unsigned build, 48 of them for the six targets, and **46 files** with `--sign-macos`, 42 of them for the six targets. `--sign-macos` refuses any unsigned image. A run that does not merge the universal bundle, such as a pull request, says so with `--without-universal`; then its files are unexpected, and a signed release cannot use the option. `verify-release` rejects missing or extra files, incorrect checksums, mismatched target/version/manifest/source metadata, dirty builds, missing or inconsistent native command, disk image or library evidence, and MSI evidence that does not match the installer, the bundle or the required checks. It validates packages without executing binaries for other operating systems and without attaching the images.

```sh
cargo xtask verify-release --directory dist --commit FULL_SOURCE_COMMIT_SHA
```

The source commit is required and must identify the checkout used to produce all bundles. PR builds may use GitHub's merge commit rather than the PR branch head; record both when reporting CI results. A version string or a passing check for an older commit is insufficient. Evidence is a consistency record from trusted native CI, not a signature or independent supply-chain attestation.

Unsigned CI checks the Windows ZIP, MSI and SDK on the runner that built
them. After the MSI lifecycle test, `cargo xtask verify-ci --target TARGET
--commit SHA --report NEW_DIR` runs the same package and evidence checks as
the complete release. The new directory receives only the SDK, checksums,
evidence and a receipt binding them to the clean build and its source commit.
The aggregate `verify-ci` checks both receipts and all six conformance reports,
and still inspects the Linux and Free macOS packages. A receipt never satisfies
`verify-release`. Signed runs still require every original file.

### Signed packages in a public repository

Everybody with a GitHub account can download public workflow artifacts.
Only Linux, the Windows SDK and macOS Free are distributed openly by the
native jobs. Pull requests get verification records for Windows Full.
They never need an Apple identity to verify the Windows installer.

After a push or manual CI run on main, download `sealed-x86_64-pc-windows-msvc`,
`sealed-aarch64-pc-windows-msvc` or `sealed-aarch64-apple-darwin` from Actions.
Extract the outer ZIP. The Windows file holds the MSI and portable ZIP. The
Mac file holds an ad hoc Full build and its disk image. The test copies
expire in 14 days. The native Windows job gets the identity only in its
encryption step on main or a signed run. It receives no certificate password.
The Windows executables remain unsigned.

Signed runs also seal both Mac architectures and the universal app. The
jobs that merge and check the packages open them again. GUI evidence
excludes the unpacked application. Encryption failure has no plaintext
fallback.

The key is derived from `APPLE_CERTIFICATE_BASE64`, which every signed run
has. To open a file outside CI, use the same signing identity:

```sh
APPLE_CERTIFICATE_BASE64="$(base64 < identity.p12)" \
  python3 scripts/sealed_artifact.py open --directory out x86_64-pc-windows-msvc.sealed
```

`test_sealed_artifact.py` fails if a workflow uploads a macOS package of a
signed run in any other way.

## Draft release workflow

The tag workflow requires `v{workspace-version}`, waits for native CI and
complete-set validation (including signed and notarized macOS bundles), downloads
the artifacts, and verifies all 46 against the checked-out tag commit again with
`verify-release --sign-macos`.

Only after that gate, [release_assets.py](../scripts/release_assets.py)
partitions the exact manifest inventory into 18 Linux and Windows SDK files for GitHub,
12 Windows Full files kept out of the draft and 16 macOS files for the direct channel, four of them for the universal
bundle. The macOS library packages go with the macOS bundles. It rejects missing, additional or symlinked assets and requires fresh
output directories. GitHub release creation receives an explicit NUL-delimited
public file list rather than the complete `dist/*`. The macOS handoff is an
Actions artifact named `macos-direct-delivery-{tag}`, retained for 14 days. It
holds one [encrypted](#signed-packages-in-a-public-repository) file,
`macos-direct.sealed`, and is not a website upload.

The workflow creates a **draft** GitHub release containing only the public
subset. It downloads those files into a fresh directory, requires exactly that
subset, and compares SHA-256 digests with the already verified prepared files.
Unexpected macOS assets, missing files or different bytes fail the workflow and
leave the release a draft. The complete six-target verification remains before
publication; it is not replaced with a reduced target matrix.

```mermaid
flowchart TD
    C["Verify all 46 build assets"] --> P{"Distribution destination"}
    P --> G["18 Linux and Windows SDK assets"]
    P --> W["12 Windows Full assets kept private"]
    P --> M["16 signed macOS assets"]
    G --> R["GitHub draft: download and compare"]
    M --> A["Encrypted Actions handoff for website work"]
```

The GitHub release service itself is exercised when a version tag is intentionally released. A passing PR validates the packager, native command evidence, and complete asset set; it does not claim that a draft was uploaded. The workflow never creates a release merely to test a PR.

## Maintaining this contract

When changing the manifest or bundle contents, update the relevant package/verification tests and this document. Keep negative coverage for damaged or mislabeled packages, unsafe entries, stale evidence, and incomplete sets. Further implemented archive commands must update the smoke output contract to match real capabilities; do not retain obsolete capability expectations or substitute planned success.

The approach adapts the release requirements of [hiewbie](hiewbie-reuse.md). The Rust implementation belongs to ArcForge; no working hiewbie build system was copied.
