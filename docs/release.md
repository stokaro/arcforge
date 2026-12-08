# Release bundle contract

ArcForge builds portable development archives for six primary native targets. Ordinary local and pull-request builds are unsigned. Version-tag releases require the macOS application and CLI to be signed with V-Media's Developer ID and accepted by Apple's notarization service. Windows and Linux remain unsigned. This contract covers build inputs, delivered files, and evidence; installers, installation/upgrade behavior and native GUI interaction remain separate work in [issue #1](https://github.com/stokaro/arcforge/issues/1).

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

[`release/targets.json`](../release/targets.json) is the source of target triples, GitHub native runner labels, archive types, and executable locations. The packager and release verifier read the same file. `cargo xtask ci-matrix` emits its validated CI matrix as a single JSON object; the CI workflow consumes that output instead of maintaining another target list.

The required platforms remain macOS, Windows, and GNU/Linux on x86-64 and ARM64. Changing target coverage requires an explicit contract change and review of the packaging layout, native prerequisites, and evidence. A missing job or artifact is a failure, not a reduced release matrix.

## Package and inspect on the native target

```sh
cargo xtask package --target x86_64-unknown-linux-gnu
cargo xtask verify-package --target x86_64-unknown-linux-gnu
```

Packaging always uses the release profile. Each archive has one root directory named `arcforge-{version}-{target}`. It contains the GUI and CLI in the manifest's locations (Windows archives also carry the unregistered Explorer preview handler `arcforge_preview.dll` beside them, checked for its PE machine and COM exports), development documentation, licenses, dependency inventory, and `BUILD-INFO.json`. That metadata records the version, target, source commit, dirty-tree state, and target-manifest hash. The macOS application bundle retains its notices when moved away from the surrounding directory.

For macOS, select Xcode 26 or newer before packaging. The macOS CI jobs select Xcode 26.3 on the existing macOS 15 runners for ARM64 and Intel. The packaged GUI's Mach-O header must record a macOS SDK version of at least 26, so AppKit can draw its current toolbar on supported systems. The deployment target remains independent of the linked SDK. [Apple's AppKit toolbar guidance](https://developer.apple.com/videos/play/wwdc2025/310/)

### Application identity

The macOS application's `CFBundleIdentifier` is `com.stokaro.arcforge`, matching
its Apple Developer App ID under V-Media's team `G663WAP3L2`. The signing smoke
probe uses the separate `com.stokaro.arcforge.signing-probe` identifier.
Linux desktop integration retains `org.stokaro.arcforge`; stored-password
service names and internal native-control identifiers are independent of the
macOS bundle ID.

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

Native verification runs these twenty-seven commands from the unpacked bundle and checks their exit and output contracts.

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
| CLI | `list arcforge-smoke-zip64.zip --json` | ZIP64 capability, one Stored entry, and the known size and CRC, using an empty `PATH` |
| CLI | `test arcforge-smoke-zip64.zip --json` | Whole-archive verification of the known `hello.txt` entry, using an empty `PATH` |
| CLI | `extract arcforge-smoke-zip64.zip --output arcforge-smoke-zip64-output --json` | One file with the exact bytes and an unchanged source fixture, using an empty `PATH` |

The ZIP commands use `arcforge-smoke.zip`, materialized in the isolated verification directory from the committed [Python zipfile fixture](../tests/fixtures/python-zipfile.hex). It contains independently generated Stored and Deflate entries. The default package checks use the committed bytes. The optional [fixture generator](../scripts/generate_zip_fixture.py) and packaged ZIP conformance checks use Python.

The ZIP64 input uses the committed [small ZIP64 fixture](../tests/fixtures/python-zip64.hex). The same generator reproduces its 250 bytes with Python 3.15.2 by forcing ZIP64 for the entry and archive footer. The verifier checks the independently authored input against SHA-256 `2572d19774b8aa6c823c9baf39651e14a9e2c65accd5455bd8dc3bc1ab747ab5` before running the delivered CLI. The small fixture covers ZIP64 parsing and checked extraction on the host. The separately budgeted large-offset and high-entry-count write checks still run with `--large-zip64`.

The [reference ZIP manifest](../release/zip-fixtures.json) identifies the independent producer, classic ZIP and ZIP64 inputs, expected member names, compression and checksums, and which commands exercise each fixture. A listing verifies structure. Extraction verifies the file bytes and their registered SHA-256 digests. Native evidence embeds this manifest and labels each command that uses one of its original inputs. Release verification rejects evidence with a missing or different manifest or a mismatched fixture label.

For the bounded corruption corpus, run CI with the `zip_fixture_corpus`
input or pass an unpacked CLI to `scripts/verify_zip_corpus.py`. The job
checks the registered classic ZIP and ZIP64 inputs, cut-short end
records and comments, including a complete embedded end record in a
cut-short comment, trailing data, and eight reproducible payload
mutations per fixture entry. Python zipfile independently rejects the
selected payload mutations. Each CLI command has five seconds and must
preserve the input bytes. The entire replay has four minutes on CI and
records the fixture and executable digests, source, Python version, seed,
and results. The native package verification remains a separate gate.

The [first Linux x64 corpus run](https://github.com/stokaro/arcforge/actions/runs/48122928350)
tested source `47c36ccb4d76a97a560bf8c55324cf6ac1fe637d`. It passed
36 CLI checks, including 24 cases where the independent reader rejected
the changed payload. [Corpus report](https://github.com/stokaro/arcforge/actions/runs/48122928350/artifacts/16196001789)

The reference 7z archive is materialized from the committed [solid LZMA2 fixture](../tests/fixtures/7zip-26.06-solid.hex), produced by 7-Zip 26.06 on macOS ARM64. The [reference 7z manifest](../release/sevenz-fixtures.json) records the producing command, archive digest, expected entry IDs, paths and payload digests, and verification level for each packaged command. The packaged verifier checks the fixture against that manifest without installing 7-Zip. Native release evidence embeds the manifest. The release gate rejects a missing or mismatched manifest and a command that claims payload verification for a structural listing. [Provider fixture procedure](sevenz.md#reference-fixtures)

The verifier removes previous evidence before a new attempt and writes a sidecar after every check passes. The record binds the artifact name and hash, build metadata, native host target, and twenty-seven successful command records, including which commands ran with an empty `PATH`. The evidence class **`native-command-smoke`** covers packaged command execution on the recorded target.

CI also passes `--zip-write-evidence NEW_DIR` to exercise the unpacked CLI
with the independent ZIP reader. The resulting `bundle-evidence.json` is a
workflow artifact with its own package provenance. Add `--large-zip64` to
exercise the materialized offsets and exact entry counts. A separately
registered Info-ZIP split set checks listings from each volume, preview
and extraction against an independently read member hash, and the
missing, refused, and duplicate disk errors. Test verifies the restored
set with its missing file supplied through `--sidecar`. Every split ZIP
command runs with an empty PATH, and all original volume hashes must
match. [ZIP fixture catalog](../release/zip-fixtures.json) ·
[ZIP64 verification procedure](zip64-verification.md#packaged-conformance)

CI passes `--tar-write-evidence NEW_DIR` to check all eight TAR creation
variants from the unpacked CLI. The reference verifier uses CPython 3.14
or newer to produce TAR fixtures and read the archives ArcForge writes.
Python supplies the gzip, bzip2, xz, Zstandard, and zlib codecs and the
raw LZMA1 codec for a single lzip member. It uses Node.js for the
independent Brotli codec. [Lzip format](https://datatracker.ietf.org/doc/draft-diaz-lzip/13/) ·
[Node.js Brotli API](https://nodejs.org/api/zlib.html#zlibbrotlicompresssyncbuffer-options)

The verifier compares text and binary previews, exact extracted and
rewritten member bytes, directory inventories, and source hashes. The
PAX and GNU cases independently generate an extended header for a long
Unicode name, verify that ArcForge lists and reads it, and read back
both the new archive and the archive with that entry renamed. Truncated
inputs must report damage. Test reports payloads in plain TAR or Brotli
TAR as unverified. Brotli rename must report the read-only reason and
leave no output. The CLI runs with an empty PATH. The `native-tar-conformance`
report binds these checks to the package digest, source, and native
target. The TAR fixture catalog pins exact USTAR, PAX, and GNU bytes
before compression, including UTF-8 extended header names. The
independent reader checks that decoding each
wrapper gives the original TAR bytes. The native and aggregate release
verifiers require the registered digest and length for every case.
Compressed wrapper digests are recorded separately because they can
vary by encoder. [TAR fixture catalog](../release/tar-fixtures.json)

CI passes `--sevenz-write-evidence NEW_DIR` to validate the 7z that the
unpacked CLI creates with an empty `PATH`. The independent 7-Zip reader
extracts the named Unicode member to standard output. Verification checks its
exact bytes and confirms that the reader did not modify the archive. The
`bundle-evidence.json` records the reader version and command, named member,
content and created-archive digests, and the delivered package's provenance.
A native macOS ARM64 replay ran the registered 7z checks against the
unchanged package built from clean source `add829cd`. The four reference
commands ran with an empty PATH. The report marks listing as structural
verification and preview, test, and extraction as payload verification.
Official 7-Zip 26.06 independently read the ArcForge-written member and
the reference volume set. [Original package](https://github.com/stokaro/arcforge/actions/runs/48094846779/artifacts/16184652673)

The same verifier splits the committed reference 7z into three volumes.
The independent reader reads a known file from the set. ArcForge lists
the same entries from each volume, names a missing middle volume, refuses
a duplicate as its replacement, and joins the original bytes with the
correct file supplied using `--sidecar`. It verifies the whole set
and compares the original source and volume bytes. The workflow artifact
includes the generated archive for independent replay. This optional
development check uses `7zz` on macOS and `7z` on Linux. On Windows it looks
for the installed 7-Zip under Program Files, then on `PATH`. ArcForge itself
uses its bundled backend.

Local packages may record a dirty source tree for development. Such a package cannot satisfy the release gate. Run native verification only for a bundle you intentionally built from trusted source: executing its binaries is part of the command.

The [ZIP performance procedure](verification/zip-open-performance.md) records
indexing, cancellation, and packaged payload checks separately from the release
conformance gate.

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
so both copies remain byte-identical. The current bundle has no additional
dynamic libraries or nested frameworks; adding executable components must
update this explicit signing and inventory contract.

The helper submits a temporary `ditto` ZIP containing both the application and
the standalone CLI. It records the submission ID before waiting, requires
`Accepted` within 60 minutes, retrieves the Apple diagnostic log, staples the
application and validates its ticket. A standalone executable cannot be
stapled and uses Apple's online ticket lookup. A failure, rejection or timeout
fails packaging; it never falls back to unsigned release output. The private
keychain and credential files are removed on success, exceptions and handled
termination. GitHub-hosted runners are ephemeral; no credential directory is
uploaded as an artifact.

The signed bundle adds exactly three files to the unsigned layout:

- `MACOS-SIGNING.json`, with the source build metadata, Apple submission ID,
  `Accepted` status, team ID and hashes of the signed binaries and ticket files.
- `ArcForge.app/Contents/_CodeSignature/CodeResources`, the resource seal.
- `ArcForge.app/Contents/CodeResources`, the stapled ticket.

The final stored ZIP preserves these regular files. Its checksum and native
command evidence are generated only after signing and stapling. Native
`verify-package` checks the hashes, runs `codesign --verify --deep --strict`,
validates each executable's Developer ID, team, hardened runtime and timestamp,
then runs `stapler validate` and Gatekeeper assessment on the extracted app.
It also runs the same twenty-seven command checks from the extracted bundle.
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

The six targets therefore require **18 files**. `verify-release` rejects
missing or extra files, incorrect checksums, mismatched target, version,
manifest, or source metadata, dirty builds, and incomplete verification
reports. Each target's evidence includes the ZIP, 7z, and TAR
`bundle-evidence.json` reports under `conformance`. The verifier checks each
report's package digest, target, source, and required results against the
same delivered archive. A local `verify-package` run can omit the three
conformance options. Include all three when producing evidence for
`verify-release`. The verifier checks other operating systems' packages
without running their executables. Passing `--large-zip64` to
`verify-release` also requires the materialized offset and entry-count
checks from all six targets. CI forwards that option to both verification
stages for the large ZIP64 workflow input.

```sh
cargo xtask verify-release --directory dist --commit FULL_SOURCE_COMMIT_SHA \
  --conformance-summary ./release-conformance.md
```

The optional summary names the six verified packages, their digests, and
the operations exercised by their release checks. It records the
integrity and rewrite limits for TAR and whether the materialized ZIP64
checks were required. Give it a new path outside the bundle directory.
The complete-set CI job publishes the same summary in the job view and
the `release-conformance-summary` artifact.
A [retained report for six published development bundles](verification/packaged-conformance-94f0a7b5.md)
shows the checked operations and the separate large ZIP64 gate. The
[format inventory](formats.md) remains the full capability registry.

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
