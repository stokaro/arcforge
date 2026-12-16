# Submission claim and compliance inventory

The original product review covered `98ff42712128eb2468e96571f6e8d6d79be0d8a9`
on December 7, 2026. The [development package inventory](#what-was-in-the-two-development-packages)
below distinguishes the two Mac App Store apps. The separate [direct and
GitHub editions](../docs/decisions/macos-distribution.md) have different
capabilities. The signed build, runtime audit and export classification
remain open.

## What was in the two development packages

On December 16, 2026, the [paid app](https://github.com/stokaro/arcforge/actions/runs/49661228229/artifacts/16938455970)
and [Unpacker Free](https://github.com/stokaro/arcforge/actions/runs/49661228229/artifacts/16937388993)
from test merge `3fe946241d6c9dd5ef27dcb9d7143db41ebded01` passed their ZIP
checksums and `codesign --verify --deep --strict`. Both build records identify
the clean test merge. Its Git tree matches that of [7cddcbfd0](https://github.com/stokaro/arcforge/commit/7cddcbfd0704f5a84ce7e38aed80f2f55c983e98).
The signatures were ad hoc. Repeat this inventory on the distribution build.

| Executable in the app bundle | Normal Cargo packages, ARM64 / Intel | Distinct dynamic libraries across both slices |
| --- | ---: | ---: |
| ArcForge | 303 / 307 | 22 |
| Its Quick Look extension | 118 / 119 | 11 |
| ArcForge Unpacker Free | 261 / 265 | 22 |

The only executables found in the apps were the three above. Neither app
included the CLI. `lipo -archs` showed arm64 and x86_64 on each executable.
`otool -arch all -L` listed only system libraries under `/System/Library/`
and `/usr/lib/`. For both architectures, `codesign -d --arch ARCH --entitlements :-`
showed App Sandbox and no network client or server entitlement. A browser
opened by the user runs separately. These checks do not measure traffic.

The two copies of `Contents/Resources/DEPENDENCIES.json` each describe 591
lockfile packages, including tools and other targets. The table counts distinct
package name and version pairs in each normal dependency graph, including the
root. It cannot say which code the linker retained. To repeat a column, use
the matching source tree and [variant flags](../xtask/src/variant.rs) with the
pinned toolchain. Substitute `x86_64` for Intel and use
`arcforge-quicklook-macos` as the package for the paid extension.

```bash
variant=app-store  # unpacker-free for the separate app
arch=aarch64
package=arcforge
set -euo pipefail
graph=$(mktemp)
trap 'rm -f "$graph"' EXIT
CARGO_ENCODED_RUSTFLAGS="$(printf '%s\037%s' --cfg "arcforge_variant=\"$variant\"")" \
  cargo tree --locked --target "$arch-apple-darwin" --package "$package" \
  --edges normal --prefix none --format '{p}' > "$graph"
awk '{print $1, $2}' "$graph" | sort -u | wc -l
```

All six graphs mapped to the packaged inventory. The following entries
need individual attention when comparing the graphs with the notices.

- Both main apps depend on `option-ext 0.2.0` (MPL-2.0). Both carry the
  [original source archive](../licenses/source/README.md) and its license.
  Both also depend on `self_cell 1.3.0`. The [bundle notices](../licenses/dependencies.md)
  select Apache-2.0 from its Apache-2.0 or GPL-2.0-only alternatives.
  Neither dependency was in the Quick Look graph.
- `r-efi 6.0.0` lists MIT, Apache-2.0 and LGPL-2.1-or-later alternatives.
  It appeared only in the lockfile inventory. The Windows platform and
  preview crates were absent from the six graphs as well.
- The [platform-specific terms](../docs/decisions/licensing.md) cover
  `arcforge-platform-macos` in both apps and `arcforge-quicklook-macos`
  in the paid extension. In both apps, the copies of `LICENSE`, `NOTICE`,
  `THIRD_PARTY_NOTICES.md`, the PolyForm Strict text, both dependency notice
  files and the `option-ext` source archive matched the source tree byte for
  byte. Check the installed **Help > License and Notices** route before release.

Neither package contained a `.xcprivacy` file. Comparing normalized package
and dynamic library names with [Apple's third-party SDK list](https://developer.apple.com/support/third-party-SDK-requirements/)
on December 16 found no direct name matches. Check for renamed or repackaged
SDKs and review actual API use separately. No privacy answer follows from
a name comparison.

## Product-page claims

The table covers paid ArcForge. The [Unpacker Free guide](../docs/unpacker-free.md)
covers the separate app for unencrypted ZIP and TAR.GZ archives.

| Draft claim | Current source evidence | Final-candidate check |
| --- | --- | --- |
| Browse and extract ZIP, 7z, TAR and RAR | [Format matrix](../docs/formats.md), [provider registry](../crates/core/src/archive/registry.rs) | Test the advertised variants after sandbox file-access changes |
| Create ZIP, 7z, TAR and RAR | [New Archive contract](../docs/zip-browser.md#creating-an-archive), [creation UI](../crates/ui-egui/src/new_archive.rs) | Create, reopen and independently inspect representative archives |
| Preview files and inspect properties | [Archive views](../screenshots/archive-views/README.md), [workspace](../screenshots/desktop-workspace/README.md) | Verify the actual retained preview route and temporary storage in MAS |
| Rename, undo/redo and save a ZIP copy | [ZIP editing](../docs/zip-browser.md#staged-editing-save-and-save-as) | Exercise Save As and cancellation through native panels |
| Open password-protected RARs | [RAR provider](../crates/core/src/archive/rar/mod.rs), [password contract](../docs/zip-browser.md#encrypted-rar-archives) | Exercise content/header encryption and optional Keychain persistence |

The listing does not advertise complete support for every archive variant,
encrypted ZIP/7z, Finder extensions, external CLI installation, downloadable
plugins, a self-updater or a translated Russian application interface. The store
build must establish any such claim independently. Existing direct-edition
functionality is not to be removed to simplify this review.

## Privacy and data flow

| Area | Observed implementation | Work before answering App Privacy |
| --- | --- | --- |
| Archive processing | Core filesystem/provider operations operate on local inputs | Observe the final runtime and review the included dependency graph for network behavior |
| Application settings | [Container storage](../docs/mac-app-store-capabilities.md#settings-and-temporary-files) separates these apps' settings and temporary files. File grants persist across launches. | Verify migration and deletion with the final signatures |
| Archive passwords | [ArchivePassword](../crates/core/src/archive/password.rs) redacts/zeroizes session secrets; [desktop integration](../apps/arcforge/src/platform.rs) installs the optional system credential store | Verify access groups, persistence/forget actions and direct/MAS coexistence |
| Temporary decrypted copies | [Temporary-copy contract](../docs/zip-browser.md#temporary-copies-and-recovery) covers preview/external-editor copies and recovery | Verify sandbox paths, permissions, cleanup and interruption behavior |
| Online Help | [Help](../crates/ui-egui/src/help.rs) opens GitHub at the build revision, or `main` when unknown. The release notes are beside each development app under `docs/`. Both apps carry their notices under `Contents/Resources`. | Check the installed app on its own. A missing local document opens its GitHub URL. |
| Report an Issue | `help.rs::issue_url` includes application version, edition, OS and CPU architecture in the GitHub new-issue URL | Treat opening the URL as sending those fields to GitHub, even before the user submits a public issue |
| Copy Diagnostics | `help.rs::diagnostics` assembles version/build/system/renderer/provider/preferences into the clipboard; implementation omits archive paths and user/computer names | Verify the exact candidate's output and that there is no automatic submission |
| Telemetry and crash reporting | A targeted source scan of `apps/` and first-party core/UI/macOS code found no `reqwest`, `ureq`, `TcpStream`, `UdpSocket`, analytics or Sentry integration | This limited scan does not establish behavior of every dependency, OS service or future code change; finish the binary/SDK and runtime audit |
| Support and website | This directory contains drafts only | Confirm contact, actual service providers, retention, website logging and applicable App Privacy treatment of optional support |

In the source after [the Help change](https://github.com/stokaro/arcforge/commit/a062a2eaac025a43067c4ee3e77df455d896f242), the browser routes are
`github.com/stokaro/arcforge/blob/<revision>/` followed by `docs/zip-browser.md`
for paid ArcForge or `docs/unpacker-free.md` for Unpacker Free. The creation
link in Unpacker Free goes to the same page at `#arcforge`. Release notes and
notices use `docs/release-notes.md` and `THIRD_PARTY_NOTICES.md` respectively.
Issue reports open `github.com/stokaro/arcforge/issues/new` with prefilled
text. The packages inspected above predate the change to Unpacker Free Help.

Do not publish **Data Not Collected** merely because core archive work is local.
Answer Apple's definitions using the final build and its integrated partners.
Source: [Apple app privacy details](https://developer.apple.com/app-store/app-privacy-details/).
The website's own logging/cookie practices need their own review.

Check whether any included SDK is on Apple's current required privacy-manifest
list; preserve its required manifest. Do not manufacture declarations or
approved-reason codes to make a checker pass. Native macOS is not listed in
Apple's required-reason API platform scope; do not import iOS-only assumptions.
If a manifest is needed, package the correct `PrivacyInfo.xcprivacy` in the Mac
bundle's `Contents/Resources` and validate its content against the candidate.
Source: [Privacy manifest files](https://developer.apple.com/documentation/bundleresources/privacy-manifest-files).

## Encryption inventory

The paid app and Quick Look normal graphs both include `aes`, `cbc`, `hmac`,
`pbkdf2`, `md-5`, `sha1` and `sha2`. The Unpacker Free graphs included only
`sha2` of those seven packages. Check [the exclusions](../xtask/src/release/exclusions.rs)
and the actual binaries again on the final candidate. The presence of a
library alone does not establish that an operation is available to the user.

| Implementation | Evidence at the reviewed source | Classification input |
| --- | --- | --- |
| RAR encryption/decryption | `cipher_name` in [RAR provider](../crates/core/src/archive/rar/mod.rs) identifies AES-256, AES-128 and RAR 1.3, 1.5 and 2.0 legacy ciphers | Inventory actual supported read/write paths, purposes and key sizes; do not describe the binary as using only Apple-provided encryption |
| Rust crypto dependencies | [Cargo.lock](../Cargo.lock) pins `rars` with `aes`, `hmac`, `sha1` and `sha2` dependencies | Review the compiled features and implementation supplied by the pinned fork |
| ZIP | [The paid build](../crates/core/Cargo.toml) enables `aes-crypto`. Its [ZIP contract](../docs/zip-browser.md#creating-and-saving-with-a-password) covers WinZip AES reads (128, 192 and 256 bits), legacy ZipCrypto reads and new AES-256 AE-2 encryption of file contents. | Confirm each operation on the signed build. Filenames remain visible. |
| 7z | The same build enables `sevenz-rust2` with `aes256`. The [7z contract](../docs/sevenz.md#methods-filters-and-encryption) covers AES-256 for content and encrypted headers. | Check ordinary and encrypted names separately. |
| Password persistence | macOS credential-store integration | Record separately from archive payload encryption |

Use this inventory for App Store Connect's encryption questionnaire and determine
whether requested documents are needed for the selected territories, including
France where applicable. Do not set `ITSAppUsesNonExemptEncryption=false` by
default. Record the actual determination and any Apple compliance identifier
with the release evidence. No classification has been made by these drafts.

Sources: [Export compliance overview](https://developer.apple.com/help/app-store-connect/manage-app-information/overview-of-export-compliance/),
[Encryption documentation](https://developer.apple.com/help/app-store-connect/reference/app-information/export-compliance-documentation-for-encryption/).

## Redistribution and notices

- ArcForge's original source is [MIT](../LICENSE), except the code for macOS and
  Windows only, which is [PolyForm Strict](../licenses/PolyForm-Strict-1.0.0.txt)
  ([licensing](../docs/decisions/licensing.md)). Each dependency and embedded
  asset retains its own terms; neither license replaces them.
- [Third-party notices](../THIRD_PARTY_NOTICES.md),
  [dependency terms](../licenses/dependencies.md),
  [full source notices](../licenses/dependency-source-notices.md) and
  [font notices](../licenses/fonts/README.md) already exist. Verify the exact
  store bundle includes the applicable texts.
- The pinned [rars fork](../docs/reference/rars.md) is Apache-2.0. Do not describe
  that component as the RARLAB UnRAR executable.
- [Development documentation](../docs/development.md#official-unrar-in-ci)
  separates RARLAB UnRAR downloaded for interoperability testing from shipped
  application contents. Inspect the final package to preserve that distinction.
- Recheck actual compiled crates, vendored code, fonts, images and any helper
  executables against the store distribution model. A present notice or passing
  hash check alone does not establish redistribution compatibility.

Run the existing `cargo xtask notices` gate when the final manifest/lockfile and
bundle inventory are settled. Resolve any incompatible component for the MAS
edition specifically; do not remove unrestricted direct-edition capabilities.
