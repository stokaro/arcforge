# Release bundle contract

ArcForge builds portable development archives for six primary native targets. Ordinary local and pull-request builds carry no Developer ID signature; the macOS bundle is signed ad hoc, see [Quick Look extension](#quick-look-extension). Version-tag releases require the macOS application and CLI to be signed with V-Media's Developer ID and accepted by Apple's notarization service. Under the owner's decision of 2026-12-10 ([#61](https://github.com/stokaro/arcforge/issues/61#issuecomment-7581041270)) that rule belongs to the paid editions, the Mac App Store edition and the paid direct download; the free direct download stays ad hoc signed and is never notarized, and its users open it with Open Anyway ([installing on macOS](install-macos.md)). Splitting the tag workflow by edition is #61. Windows and Linux remain unsigned. This contract covers build inputs, delivered files, and evidence. macOS also gets an unsigned development disk image, whose install, upgrade and uninstall behavior is checked natively ([below](#macos-development-disk-image)); the other installers and native GUI interaction remain separate work in [issue #1](https://github.com/stokaro/arcforge/issues/1).

## macOS distribution channels

The [owner's distribution decision](decisions/macos-distribution.md) keeps the
full direct edition for a separate website channel. Public GitHub Releases
contain Windows/Linux assets only. All six targets, including both macOS
architectures, still build and pass the complete verification gate; macOS
outputs remain Actions artifacts for testing and direct-delivery preparation.
Website publication is not implemented by this routing change (#641).

Mac App Store adaptation is a separate, explicitly selected flavor under
[#571](https://github.com/stokaro/arcforge/issues/571). App Sandbox, store-only
file-access changes and feature restrictions must not affect ordinary builds or
the direct edition. The current packager does not yet produce a MAS candidate.
See [credential setup](mac-app-store-setup.md) and
[submission materials](../appstore/README.md) for the prepared inputs.

## One target manifest

[`release/targets.json`](../release/targets.json) is the source of target triples, GitHub native runner labels, archive types, and executable locations. Each macOS row also names its disk image (`"disk_image": "dmg"`) and its minimum macOS (`"minimum_macos"`); other rows carry neither key. The packager and release verifier read the same file, schema version 2. `cargo xtask ci-matrix` emits its validated CI matrix as a single JSON object; the CI workflow consumes that output instead of maintaining another target list.

The required platforms remain macOS, Windows, and GNU/Linux on x86-64 and ARM64. Changing target coverage requires an explicit contract change and review of the packaging layout, native prerequisites, and evidence. A missing job or artifact is a failure, not a reduced release matrix.

## Package and inspect on the native target

```sh
cargo xtask package --target x86_64-unknown-linux-gnu
cargo xtask verify-package --target x86_64-unknown-linux-gnu
```

Packaging always uses the release profile. Each archive has one root directory named `arcforge-{version}-{target}`. It contains the GUI and CLI in the manifest's locations (Windows archives also carry the unregistered Explorer preview handler `arcforge_preview.dll` beside them, checked for its PE machine and COM exports), development documentation, licenses, dependency inventory, and `BUILD-INFO.json`. That metadata records the version, target, source commit, dirty-tree state, and target-manifest hash. The macOS application bundle retains its notices when moved away from the surrounding directory.

For macOS, select Xcode 26 or newer before packaging. The macOS CI jobs select Xcode 26.3 on GitHub's macOS 15 Apple silicon runner. The x86_64 job runs there too: it cross-compiles with the Apple silicon Rust toolchain and runs its x86_64 tests, packaged executables, native command verification and captures under Rosetta 2. Its native evidence records the Apple silicon host and `"translation": "rosetta-2"`; the release gate accepts that pair only for x86_64 macOS. Intel Mac hardware is no longer exercised in CI: the Intel runners had reached the job's 90-minute limit, an x86_64 toolchain under Rosetta was slower still, and Intel Macs are near the end of macOS support. The packaged GUI's Mach-O header must record a macOS SDK version of at least 26, so AppKit can draw its current toolbar on supported systems. The deployment target is independent of the linked SDK: the packager builds with `MACOSX_DEPLOYMENT_TARGET` set to the manifest's `minimum_macos`, 11.0, and the packager and the release gate require every macOS executable, the Quick Look extension's included, to record exactly that version and to load only libraries from macOS's own locations (`/usr/lib`, `/System/Library`). Both Info.plist files publish it as `LSMinimumSystemVersion`. The [disk image decision](decisions/macos-dmg.md#minimum-macos) records why 11.0 is the real minimum. [Apple's AppKit toolbar guidance](https://developer.apple.com/videos/play/wwdc2025/310/)

### Application identity

The macOS application's `CFBundleIdentifier` is `com.stokaro.arcforge`, matching
its Apple Developer App ID under V-Media's team `G663WAP3L2`. The signing smoke
probe uses the separate `com.stokaro.arcforge.signing-probe` identifier.
Linux desktop integration retains `org.stokaro.arcforge`; stored-password
service names and internal native-control identifiers are independent of the
macOS bundle ID.

### Quick Look extension

The macOS application contains a Quick Look preview extension (#96) at
`ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex`, with bundle ID
`com.stokaro.arcforge.quicklook`, for every archive format the core opens
by path. Its executable is built from `crates/quicklook-macos` for the
bundle's architecture, and its Info.plist is written by the packager, with
the macOS SDK it was linked against (`DTSDKName`, `DTSDKBuild`, from `xcrun
--show-sdk-version` and `--show-sdk-build-version`). The
application's Info.plist imports the content types macOS does not declare
(RAR, Zstandard, Brotli, lzip, LZMA and zlib), so files with those
suffixes get a type the extension can name. It declares the same types as
document types at rank `Alternate`: ArcForge is offered in Finder's Open
With menu and never displaces another app's default
([decision](decisions/macos-dmg.md#file-types-and-default-apps)). The [extension README](../crates/quicklook-macos/README.md)
records the extension's contract.

An app extension must run in App Sandbox, and the entitlement is part of
the code signature, so the development bundle is signed ad hoc without
credentials by `scripts/macos_sign.py ad-hoc`, the path Developer ID
signing takes, with hardened runtime: the embedded CLI, then the extension
with `crates/quicklook-macos/ArcForgeQuickLook.entitlements`, then the
application. The standalone CLI is copied from the signed embedded CLI.
This adds `_CodeSignature/CodeResources` to the extension and to the
application; a Developer ID bundle has the same layout plus its ticket and
report. Native `verify-package` compares the extension's Info.plist
with the contract, checks its architecture, runs `codesign --verify --deep
--strict` on the application and `codesign --verify --strict` on the
extension, and requires the extension's signed entitlements to equal the
committed file, App Sandbox included. An ad hoc signature identifies no developer; Gatekeeper treats
the bundle as unsigned when it is downloaded.

### Application icon

The macOS bundle declares the `ArcForge` catalog icon and its
multi-resolution ICNS fallback in its Info.plist. The Windows
executable embeds the same nine sizes as the bundled `ArcForge.ico` for
Explorer and shortcuts. Linux bundles include the desktop entry and scalable
color icon in `share/`, plus a symbolic icon for themes such as GNOME High
Contrast. Desktop integration uses the existing `org.stokaro.arcforge` app ID.
An installation can put the executable on `PATH` and install the contents of
`share/` under an XDG data directory such as `~/.local/share`. The portable
archive does not install these files on extraction.

The installed Linux desktop entry lists ArcForge as an **Open With** choice
for ZIP archives. It passes one local path to ArcForge after the option
separator. Installing the entry registers the capability and leaves the
user's default handler preference in place.
[Freedesktop desktop entry specification](https://specifications.freedesktop.org/desktop-entry/latest/exec-variables.html)

macOS uses [Thaw (D7)](../assets/brand/macos/ArcForge.icon/Assets/ArcForge-Thaw.png)
as the source for the asset catalog and ICNS bundle icon displayed by Finder.
The macOS bundle also includes [Crystal Clear](../assets/brand/macos/experiments/crystal-clear/README.md)
as `ArcForge-Running.png`. AppKit uses that RGBA image for the Dock tile
and Cmd+Tab while ArcForge runs. [AppKit application icon](https://developer.apple.com/documentation/appkit/nsapplication/applicationiconimage) · [Native macOS captures](../screenshots/application-icon/README.md#thaw-in-finder-and-crystal-clear-while-running)
[Monolith](../assets/brand/macos/ArcForge-Monolith.png) is an alternate macOS
design. Windows and Linux use the owner-supplied [SVG](../assets/brand/arcforge.svg).
To regenerate the checked-in native assets on macOS, run
`python3 scripts/generate_app_icons.py` with `rsvg-convert`, `sips`,
`iconutil`, Xcode 27.2's `actool`, and `llvm-rc` available. Pass
`--llvm-rc` when LLVM is outside `PATH`. Regular builds use the
checked-in outputs. [Apple Icon Composer](https://developer.apple.com/icon-composer/)

The packager checks executable architecture before archiving. `verify-package` reads the produced archive and its SHA-256 sidecar, extracts to a fresh isolated temporary directory, checks the exact file inventory/metadata and binary architecture again, and runs the delivered executables there. It rejects unsafe paths, duplicate entries, inconsistent ZIP headers, links/special files, and extraction beyond its configured bounds. This validator accepts ArcForge's generated development layout; it is not the application's general-purpose archive provider.

The current limits are 512 MiB for the archive or any individual file, 2 GiB for the expanded stream/content, and 10,000 entries. ZIP uses stored regular files and a classic bounded central directory; ZIP64 is outside these development-bundle limits. TAR permits regular files and bounded GNU long-name records (up to 1,200 bytes), rejecting PAX, links, and other special records before their payloads can be expanded into metadata buffers. Increasing package size or changing the writer's format requires an explicit matching verifier change.

Native verification runs these twenty-four commands from the unpacked bundle and checks their exit and output contracts.

| Executable | Arguments | Evidence |
| --- | --- | --- |
| CLI | `--version` | Expected application/version output |
| CLI | `commands --json` | Valid command catalog with truthful availability |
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
| CLI | `create --compression stored --output arcforge-smoke-created.zip --json -- arcforge-smoke-create.txt` | Created ZIP from the disk fixture |
| CLI | `preview arcforge-smoke-created.zip --entry 0 --json` | Exact created payload, verified CRC, and unchanged disk input |
| CLI | `create --format 7z --level 5 --output arcforge-smoke-created.7z --json -- "ArcForge Привет.txt"` | Level-5 creation returns an archive with the 7z signature, using an empty `PATH` |
| CLI | `test arcforge-smoke-created.7z --json` | Whole-archive verification of the Unicode-named entry with an empty `PATH` |
| CLI | `extract arcforge-smoke-created.7z --output arcforge-smoke-7z-output --json` | Exact extracted filename and bytes with an empty `PATH`, with both the archive and its input unchanged |
| CLI | `list arcforge-smoke-reference.7z --json` | Exact entry names, kinds, and sizes in the independently produced solid 7z archive, using an empty `PATH` |
| CLI | `preview arcforge-smoke-reference.7z --entry 4 --json` | Exact bytes and verified CRC32 of the second file in the solid block, using an empty `PATH` |
| CLI | `test arcforge-smoke-reference.7z --json` | Verified result for all five entries, using an empty `PATH` |
| CLI | `extract arcforge-smoke-reference.7z --output arcforge-smoke-reference-7z-output --json` | Exact extracted bytes, both directories, the zero-byte file, and an unchanged source fixture, using an empty `PATH` |

The ZIP commands use `arcforge-smoke.zip`, materialized in the isolated verification directory from the committed [Python zipfile fixture](../tests/fixtures/python-zipfile.hex). It contains independently generated Stored and Deflate entries. The default package checks use the committed bytes. The optional [fixture generator](../scripts/generate_zip_fixture.py) and packaged ZIP conformance checks use Python.

The reference 7z archive is materialized from the committed [solid LZMA2 fixture](../tests/fixtures/7zip-26.06-solid.hex), produced by 7-Zip 26.06 on macOS ARM64. Its [provenance and contents](sevenz.md) are recorded with the provider contract. The packaged verifier consumes the committed bytes without installing 7-Zip.

The verifier removes previous evidence before a new attempt and writes a sidecar after every check passes. The record binds the artifact name and hash, build metadata, native host target, and twenty-four successful command records, including which commands ran with an empty `PATH`. The evidence class **`native-command-smoke`** covers packaged command execution on the recorded target. x86_64 macOS evidence may instead record an `aarch64-apple-darwin` host with `"translation": "rosetta-2"`: its executables ran under Rosetta 2 on Apple silicon. No other target or translation is accepted.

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

Local packages may record a dirty source tree for development. Such a package cannot satisfy the release gate. Run native verification only for a bundle you intentionally built from trusted source: executing its binaries is part of the command.

## macOS development disk image

`cargo xtask package --target {aarch64,x86_64}-apple-darwin` without
`--sign-macos` also writes `dist/arcforge-{version}-{target}-unsigned.dmg`
and its `.sha256` sidecar. The image holds the ad hoc signed `ArcForge.app`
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
[#61](https://github.com/stokaro/arcforge/issues/61). The free direct
download is an ad hoc image like this one and is never notarized. The
[decision record](decisions/macos-dmg.md) explains the layout, the format,
the per-architecture images, the minimum macOS, the file types and the CLI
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
release, a probe workflow runs the same check on both images, on Apple
silicon macOS 15 and 26 and on Intel macOS 15;
[its evidence](../screenshots/macos-dmg/README.md) records such a run.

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
targets. Its portable metadata checks bind the report to the delivered bytes
and source revision; Apple's cryptographic validation runs on the native Mac
before the evidence is uploaded. The report is trusted CI evidence, not an
independent signature. The complete build asset count remains 18 because the signing
report is inside each macOS ZIP. Apple submission responses and logs are
separate workflow artifacts named `notarization-{target}`.

### Test without creating a release

Run the existing **CI** workflow manually on the intended branch:

- `macos_signing_smoke: true` runs only a small native probe application and CLI
  through the production signing helper, Apple's service, stapling and a ZIP
  extraction/verification round trip. It verifies credentials and packaging
  mechanics; it does not build or prove ArcForge's application behavior.
- `sign_macos: true`, leaving `macos_signing_smoke: false`, runs the complete
  six-target product build and verification with signed macOS bundles. It
  uploads normal workflow artifacts and does not create a GitHub release.

Only trusted same-repository manual runs and the version-tag caller use these
secrets. Ordinary PR builds keep `sign_macos: false` and require no Apple
credentials. The smoke job allows 75 minutes; signed macOS native jobs allow
135 minutes for the build, Apple wait and final verification. An unfinished
Apple submission remains a failed run: its ID and status are retained for
diagnosis, and no success is claimed for `In Progress`. A wait timeout can leave
Apple still processing the submission; it does not establish a rejection.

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

## Complete artifact set

For every manifest target, the expected assets are:

1. `arcforge-{version}-{target}.{zip|tar.gz}`.
2. The archive's exact filename followed by `.sha256`.
3. `arcforge-{version}-{target}.evidence.json`.

An unsigned build adds, for each macOS target:

4. `arcforge-{version}-{target}-unsigned.dmg`.
5. The image's exact filename followed by `.sha256`.
6. The image's exact filename followed by `.evidence.json`.

The six targets therefore require **24 files** in an unsigned build and **18 files** with `--sign-macos`, which refuses any unsigned image. `verify-release` rejects missing or extra files, incorrect checksums, mismatched target/version/manifest/source metadata, dirty builds, and missing or inconsistent native command or disk image evidence. It validates packages without executing binaries for other operating systems and without attaching the images.

```sh
cargo xtask verify-release --directory dist --commit FULL_SOURCE_COMMIT_SHA
```

The source commit is required and must identify the checkout used to produce all six bundles. PR builds may use GitHub's merge commit rather than the PR branch head; record both when reporting CI results. A version string or a passing check for an older commit is insufficient. Evidence is a consistency record from trusted native CI, not a signature or independent supply-chain attestation.

CI selects a Rust host toolchain matching each native target, runs the per-target package verification before upload, then downloads all six jobs' assets and runs the complete-set verifier. This exercises the release inventory on pull requests as well as on the main branch and tag builds.

## Draft release workflow

The tag workflow requires `v{workspace-version}`, waits for native CI and
complete-set validation (including signed and notarized macOS bundles), downloads
the artifacts, and verifies all 18 against the checked-out tag commit again with
`verify-release --sign-macos`.

Only after that gate, [release_assets.py](../scripts/release_assets.py) partitions
the exact manifest inventory into 12 Windows/Linux files for GitHub and six
macOS files for the direct channel. It rejects missing, additional or symlinked
assets and requires fresh output directories. GitHub release creation receives
an explicit NUL-delimited public file list rather than the complete `dist/*`.
The macOS handoff is an Actions artifact named
`macos-direct-delivery-{tag}`, retained for 14 days; it is not a website upload.

The workflow creates a **draft** GitHub release containing only the public
subset. It downloads those files into a fresh directory, requires exactly that
subset, and compares SHA-256 digests with the already verified prepared files.
Unexpected macOS assets, missing files or different bytes fail the workflow and
leave the release a draft. The complete six-target verification remains before
publication; it is not replaced with a reduced target matrix.

```mermaid
flowchart TD
    C["Verify all 18 build assets"] --> P{"Distribution destination"}
    P --> G["12 Windows/Linux assets"]
    P --> M["6 signed macOS assets"]
    G --> R["GitHub draft: download and compare"]
    M --> A["Actions handoff for website work"]
```

The GitHub release service itself is exercised when a version tag is intentionally released. A passing PR validates the packager, native command evidence, and complete asset set; it does not claim that a draft was uploaded. The workflow never creates a release merely to test a PR.

## Maintaining this contract

When changing the manifest or bundle contents, update the relevant package/verification tests and this document. Keep negative coverage for damaged or mislabeled packages, unsafe entries, stale evidence, and incomplete sets. Further implemented archive commands must update the smoke output contract to match real capabilities; do not retain obsolete capability expectations or substitute planned success.

The approach adapts the release requirements of [hiewbie](hiewbie-reuse.md). The Rust implementation belongs to ArcForge; no working hiewbie build system was copied.
