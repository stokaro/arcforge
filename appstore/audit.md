# Submission claim and compliance inventory

The original product review covered `98ff42712128eb2468e96571f6e8d6d79be0d8a9`
on December 7, 2026. The [development package inventory](#what-was-in-the-two-development-packages)
below distinguishes the two Mac App Store apps. The separate [direct and
GitHub editions](../docs/decisions/macos-distribution.md) have different
capabilities. The signed build, runtime audit and export classification
remain open.

## What was in the two development packages

On December 16, 2026, the [paid app](https://github.com/stokaro/arcforge/actions/runs/49661228229/artifacts/16938455970)
and [Unpacker](https://github.com/stokaro/arcforge/actions/runs/49661228229/artifacts/16937388993)
from test merge `3fe946241d6c9dd5ef27dcb9d7143db41ebded01` passed their ZIP
checksums and `codesign --verify --deep --strict`. Both build records identify
the clean test merge. Its Git tree matches that of [7cddcbfd0](https://github.com/stokaro/arcforge/commit/7cddcbfd0704f5a84ce7e38aed80f2f55c983e98).
The signatures were ad hoc. Repeat this inventory on the distribution build.

| Executable in the app bundle | Normal Cargo packages, ARM64 / Intel | Distinct dynamic libraries across both slices |
| --- | ---: | ---: |
| ArcForge | 303 / 307 | 22 |
| Its Quick Look extension | 118 / 119 | 11 |
| ArcForge Unpacker | 261 / 265 | 22 |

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

### The graphs at main after #858

On December 17, 2026 the same command at `0cdaf54a5` counted these normal
packages, ARM64 / Intel: 307 / 311 for paid ArcForge, 124 / 125 for its Quick
Look extension and 261 / 265 for ArcForge Unpacker. At `2cee1052b`
(#862) it counts 308 / 312 and 125 / 126: the Zstandard encoder
`zstd-codec` 0.10.2 (Apache-2.0) is the one package added, and it is not
in ArcForge Unpacker, whose counts stay 261 / 265. The licenses Cargo
records for them, apart from MIT, Apache-2.0, BSD, ISC, Zlib, Unicode and
their alternatives, are:

| Package | License | In | Notices |
| --- | --- | --- | --- |
| `option-ext 0.2.0` | MPL-2.0 | both apps | Source archive and license in the bundle, as above |
| `self_cell 1.3.0` | Apache-2.0 or GPL-2.0-only | both apps | Apache-2.0 selected |
| `epaint_default_fonts 0.37.0` | code MIT or Apache-2.0; fonts OFL-1.1 and Ubuntu Font Licence 1.0 | both apps | Both font licenses in [the dependency notices](../licenses/dependencies.md) and [font metadata](../licenses/fonts/README.md) |
| `libbz2-rs-sys 0.2.7` | bzip2-1.0.6 | paid app and Quick Look | Its license text in the dependency notices |
| `arcforge-platform-macos`, `arcforge-quicklook-macos` | PolyForm Strict 1.0.0 | paid app, Quick Look; the platform crate in both apps | ArcForge's own code ([licensing](../docs/decisions/licensing.md)) |

No GPL-only, LGPL-only or AGPL package is in any of the six graphs.
`cargo xtask notices` fails when `Cargo.lock` has changed since cargo-about
generated the bundle notices, so a new package cannot ship without its
license text. None of the six graphs has a network client, TLS or socket
package: no `reqwest`, `ureq`, `hyper`, `h2`, `curl`, `native-tls`, `rustls`,
`openssl`, `socket2`, `mio`, `tokio`, `quinn`, `tungstenite` or `sentry`.
Graphs do not show the standard library: until December 27, 2026 both
executables also had the local server of archives as Finder folders, which the
store apps never started. It is compiled out now, and
[a check](../scripts/check_mas_public_api.py) looks for the known functions,
classes and methods that open a connection. It finds a mistake early and is no
proof. The guarantee is the App Sandbox: neither app has the permission for the
network, and the finished package is refused with other entitlements.

Neither package contained a `.xcprivacy` file. Comparing normalized package
and dynamic library names with [Apple's third-party SDK list](https://developer.apple.com/support/third-party-SDK-requirements/)
on December 16 found no direct name matches. Check for renamed or repackaged
SDKs and review actual API use separately. No privacy answer follows from
a name comparison.

## App Review rules against the program

Checked on December 27, 2026 against the packages of source `c176a8a69` and the
[App Review Guidelines](https://developer.apple.com/app-store/review/guidelines/)
of that day. "Repaired" means in the source since then.

| Rule | What the store apps do | State |
| --- | --- | --- |
| 2.1 Complete, no placeholders, no crash | The support and policy pages are drafts. Every store replay starts the packaged app, and the sandbox gives it no network, so it starts without one | Open: publish both pages first |
| 2.3.1 No hidden features | The capture code is not compiled into packages. The helper mode `--archive-folder-helper` was in them and could be started by hand | Repaired: compiled out |
| 2.3.2 Say what costs extra | The listing separates the levels, and the pictures have to say when something in them needs a purchase | Repaired in the texts. The pictures come from the signed candidate |
| 2.3.7 No price in a name, no other products in keywords | "ArcForge Unpacker Free" had one. The keyword `unrar` is the name of a program of another company | Repaired: the app is ArcForge Unpacker, the keyword is gone |
| 2.3.10 No other mobile platforms | Both apps open APK files and call them "Android Package" in Finder. The listings do not mention them | Small risk. If a reviewer objects, call the type "APK Package" |
| 2.4.5 (i) Sandbox, public ways to files | App Sandbox and files that the user selects. No temporary exception | Fine |
| 2.4.5 (ii) One bundle, nothing in shared places | The installer of the command-line tool and of the Spotlight importer was in the executable, without a command for it | Repaired: compiled out, and packaging checks it |
| 2.4.5 (iii) Nothing starts or stays by itself | The Quick Look extension is started by macOS. ArcForge starts no other process that stays | Fine |
| 2.4.5 (iv), 2.5.2 No downloaded code | No updater, no plugins, no programs after an operation | Fine |
| 2.4.5 (v) No administrator | The same installer asked for one | Repaired: compiled out |
| 2.4.5 (vi) No license screen or key | None. Purchases use StoreKit only | Fine |
| 2.4.5 (vii) Updates from the store only | No updater | Fine |
| 2.4.5 (viii) Runs on the current macOS, no deprecated technology | The window is drawn with OpenGL, which Apple has deprecated since macOS 10.14 and still ships | Small risk now, larger with each macOS. The replays run on macOS 15; macOS 26 and 27 have to be added |
| 2.5.1 Public API only | Two CoreGraphics functions and eleven AppKit methods of winit were private. The window also adds controls beside its content view, a place that AppKit does not document ([why](../docs/architecture.md#macos-workspace-control-placement)) | Repaired, and [checked](../scripts/check_mas_public_api.py) on each package. The placement is a small risk |
| 3.1.1 Purchases inside, a way to restore them, and a trial that says its terms | StoreKit 2 with non-consumable products. The trial has no price and is called "14-day Trial". Before it starts the window says how long it lasts, what ends with it, that nothing is charged by itself, and what Pro and Ultimate cost. **Restore Purchases** is in the same window | Built in [store-macos](../crates/store-macos/README.md), and tried with Apple's local test store. A sandbox account and TestFlight are open |
| 3.1.1, 3.1.3 No other way to pay | Help opens pages on GitHub. Some pages that they lead to speak of a paid download from the website | Risk once that download can be bought: [give the store apps help pages of their own](#links-that-leave-the-store-apps) |
| 4.1, 5.2.1 Names of others | RAR, 7z and other names stand for formats. No icon or name of another product | The review notes say that the code for RAR is open source and part of the app, and that there is no connection to its makers |
| 4.2.3 Works on its own | Unpacker needs no other app | Fine |
| 4.3 (a) No second bundle ID for the same app | Two apps, and the smaller one does a part of the larger one | [Risk](#two-apps-and-later-perhaps-four) |
| 4.4 Say which extensions there are | The listing did not name the Quick Look preview | Repaired in the listing |
| 5.1.1 (i) Privacy policy in the app too | Neither app had a link | Repaired: **Help > Privacy Policy**. The address has to be live |
| 5.1.1 (iii), (iv) Ask only for what is needed | One folder at a time, with one sentence that says what for. Cancel is respected | Repaired for formats that [open without their other files](../docs/mac-app-store-capabilities.md#files) |
| Quarantine attribute ([requirement](https://developer.apple.com/news/upcoming-requirements/) of February 2025) | No file of the bundle has it | Checked on each package |
| Privacy manifest | [Required reasons](https://developer.apple.com/documentation/bundleresources/privacy-manifest-files) do not apply to macOS, the apps collect nothing, and they contain no SDK of Apple's list | None needed |
| Accessibility labels | [Voluntary](https://developer.apple.com/help/app-store-connect/manage-app-accessibility/overview-of-accessibility-nutrition-labels) for now | Leave them empty until each task was tried with VoiceOver |

**Settings > Extracting > Leave out the download mark** lets a user extract
programs without the mark that makes macOS check them. It is off, and it is the
user's choice, but a reviewer can see it as a way around Gatekeeper. If that
happens, the smallest repair is to leave this one setting out of the store apps.

### Links that leave the store apps

| From | To | Is there something to buy? |
| --- | --- | --- |
| Help > ArcForge Help | `docs/zip-browser.md` on GitHub | No |
| Help > ArcForge Unpacker Help | `docs/unpacker.md` on GitHub | No |
| Help > Create Archives with ArcForge | The section about ArcForge in that page, which links to the README | No. The README names a paid edition outside of the store and does not sell it |
| Help > Report an Issue | A form on GitHub | No |
| Help > Privacy Policy | The website | Not on that page. The website may sell the direct download later |

Guideline 3.1.1 allows no button or link that leads to another way to pay,
except in the United States. When the website sells the direct download
([#641](https://github.com/stokaro/arcforge/issues/641)), the pages that Help
opens must not lead there in one step.

### Two apps, and later perhaps four

Guideline 4.3 (a) says: "Don't create multiple Bundle IDs of the same app", and
recommends one app that offers its variations through purchases. ArcForge with
its levels follows that. ArcForge Unpacker does a part of what the free level
does, so a reviewer can ask why it exists. The answer for the review notes: it
only reads, it offers no purchases, and it is for people and organizations that
want exactly that. If Apple does not accept it, ArcForge does not depend on it:
ArcForge is submitted and released first, and Unpacker only after that (owner,
December 27, 2026).

Separate apps for Pro and Ultimate would be the same program under two more
bundle IDs, which is the case that the rule describes. A rejection is likely,
and the rule says that repeated submissions of this kind can cost the developer
account. The product page of ArcForge names Pro and Ultimate with their prices
in any case.

## Product-page claims

The table covers paid ArcForge. The [Unpacker guide](../docs/unpacker.md)
covers the separate app for unencrypted ZIP and TAR.GZ archives.

| Draft claim | Current source evidence | Final-candidate check |
| --- | --- | --- |
| Browse and extract the formats that the page names | [Format matrix](../docs/formats.md), [provider registry](../crates/core/src/archive/registry.rs) | Test the advertised variants after sandbox file-access changes |
| Create ZIP, 7z, TAR, RAR, CAB and WIM, also in several parts | [New Archive contract](../docs/zip-browser.md#creating-an-archive), [creation UI](../crates/ui-egui/src/new_archive.rs) | Create, reopen and independently inspect representative archives |
| Preview files and inspect properties | [Archive views](../screenshots/archive-views/README.md), [workspace](../screenshots/desktop-workspace/README.md) | Verify the actual retained preview route and temporary storage in MAS |
| Rename, undo/redo and save a ZIP copy | [ZIP editing](../docs/zip-browser.md#staged-editing-save-and-save-as) | Exercise Save As and cancellation through native panels |
| Open encrypted ZIP, 7z and RAR archives and protect new ones with a password | [Encryption inventory](#encryption-inventory); `cargo xtask package --variant app-store` fails unless the executable has the code of the RAR 5 and RAR 3 ciphers of `rars`, 7zAES of `sevenz-rust2`, WinZip AES and the legacy ZIP cipher, each a module only its cipher feature compiles ([check](../xtask/src/release/exclusions.rs)) | Exercise content and header encryption of each format and optional Keychain persistence |

The listing does not advertise complete support for every archive variant,
external CLI installation, downloadable plugins, a self-updater or a translated
Russian application interface. The store build must establish any such claim
independently. Existing direct-edition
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
| Support and website | [Support](support.md) offers private email at `ask@stokaro.com` and public GitHub Issues. Both proposed pages are hosted on GitHub. | Verify the contact routes and the treatment of optional support in App Privacy. |

### Support correspondence

The [policy draft](privacy-policy.md) uses the company address and email
retention criteria in [V-Media's website privacy notice](https://v-media.cz/privacy/).
That notice covers `v-media.cz`. Before making the app policy effective,
confirm that the same retention and deletion practices apply to
`ask@stokaro.com`, including attachments. Verify the email provider, any
international transfers, and how requests to remove public GitHub content
are handled. Confirm any additional business details required on the
[support page](https://developer.apple.com/help/app-store-connect/reference/app-information/platform-version-information/).
Review the policy against each signed app, including the actual purchase
flow, before using it for that app.

### Help links

In the source after [the Help change](https://github.com/stokaro/arcforge/commit/a062a2eaac025a43067c4ee3e77df455d896f242), the browser routes are
`github.com/stokaro/arcforge/blob/<revision>/` followed by `docs/zip-browser.md`
for ArcForge or `docs/unpacker.md` for Unpacker. The empty window, relevant
format alerts and the creation links in File and Help open the Mac App Store
page for ArcForge (Apple ID `6844269021`). Check the live destination after
ArcForge ships and before submitting Unpacker. Release notes and
notices use `docs/release-notes.md` and `THIRD_PARTY_NOTICES.md` respectively.
Issue reports open `github.com/stokaro/arcforge/issues/new` with prefilled
text. The packages inspected above predate the change to Unpacker Help.

### Unpacker and the ArcForge product page

Under [App Review Guidelines 3.2.1(i) and 3.1.1](https://developer.apple.com/app-store/review/guidelines/),
Unpacker provides its own archive viewer and extraction tools independently.
The optional link opens the developer's other app on the Mac App Store. It
offers no external payment or alternate unlock. Closing the format alert is
the default action. Verify these surfaces in the final screenshots and check
the destination on a Mac with the live storefront before submission.

### Proposed App Privacy answers

For both apps the proposal is **Data Not Collected**. The owner gives the
answer in App Store Connect after checking the signed candidate (#640). It
rests on these facts of the source at `0cdaf54a5`:

- The purchases go through the agent of macOS for the App Store. ArcForge learns
  on the Mac which products the Apple Account has, and sends it nowhere. Apple's
  definition of collecting does not cover this.
- Neither store app nor the Quick Look extension has the network client or
  server entitlement, so App Sandbox refuses their connections. No graph has a
  network, TLS or socket package (above), and there is no analytics,
  advertising, crash-reporting or other third-party SDK.
- Apple defines collecting as transmitting data off the device so that the
  developer or its third-party partners can access it for longer than it takes
  to serve the request. Partners are analytics tools, advertising networks,
  SDKs and other vendors whose code is in the app. The apps transmit nothing
  themselves.
- **Report an Issue** opens github.com in the user's browser. The address
  carries the app version, edition, macOS version and CPU architecture, and the
  browser sends it. A report exists only if the user signs in and submits it on
  GitHub. If the owner counts that as collection by the developer, the data
  type is Other Diagnostic Data. It looks like it meets all four criteria for
  optional disclosure: it is not used for tracking, advertising or other
  purposes; it is infrequent, optional and not the app's primary function; and
  the user enters it, sees it next to their account name on GitHub's form and
  submits it each time.
- **Copy Diagnostics** writes to the clipboard and sends nothing.
- Crash reports that macOS sends when the user turns on **Share with app
  developers** come from Apple, not from the app.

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

Inventory of 17 December 2026 at `0cdaf54a5` (main after #858), by reading the
code paths each product reaches. It is the input for the questionnaire and
not a classification. The paid app and Quick Look graphs both contain `aes`,
`cbc`, `hmac`, `pbkdf2`, `md-5`, `sha1` and `sha2`; the Unpacker graph
contains `sha2` alone of those
([exclusions](../xtask/src/release/exclusions.rs)). A library in a graph does
not by itself make an operation available, so each row names the operation a
user reaches.

### Paid ArcForge

| Format or use | Operation | Algorithm, key size, key derivation | Implementation |
| --- | --- | --- | --- |
| RAR 5 | Decrypt files and headers; encrypt new archives and saves | AES-256 (CBC); key from PBKDF2-HMAC-SHA-256 with the archive's salt and iteration count; password check value | `rars` fork ([RAR provider](../crates/core/src/archive/rar/mod.rs), [create](../crates/core/src/archive/rar/create.rs)) |
| RAR 2.9 to 4 | Decrypt files and headers; encrypt new archives and saves | AES-128 (CBC); key from iterated SHA-1 over the password and salt | `rars` fork |
| RAR 1.3, 1.5 and 2.0 | Decrypt only | The RAR ciphers of those versions, which no standards body adopted; their algorithms are public in the UnRAR source | `rars` fork, read path only |
| ZIP | Decrypt | WinZip AES, AE-1 and AE-2, 128, 192 and 256-bit keys, CTR mode; PBKDF2-HMAC-SHA-1 with 1,000 iterations; HMAC-SHA-1 authentication. Traditional PKWARE encryption (ZipCrypto), published in PKWARE's APPNOTE | `zip` crate with `aes-crypto` ([ZIP contract](../docs/zip-browser.md#creating-and-saving-with-a-password)) |
| ZIP | Encrypt new archives and saves | WinZip AES-256, AE-2; file contents only, names stay visible. ZipCrypto is never written | `zip` crate |
| 7z | Decrypt and encrypt, contents and headers | 7zAES: AES-256 (CBC); key from 2^19 rounds of SHA-256 over salt and password, or, when reading an archive that sets the round count to 63, the salt and password themselves as the key with no derivation. ArcForge writes a random IV for each block and one random salt for each archive ([create](../crates/core/src/archive/sevenz/create.rs)) | `sevenz-rust2` with `aes256` ([7z contract](../docs/sevenz.md#methods-filters-and-encryption)) |
| PDF preview of an entry | Decrypt only, with the empty user password | RC4 (40 to 128 bits), AES-128 and AES-256 (CBC) of the PDF standard; MD5, SHA-256, SHA-384 and SHA-512 for its keys. A PDF that needs a user password is not opened: ArcForge never asks for one | `uturis-hayro-syntax`, by way of `uturis-pdf` ([preview](../crates/ui-egui/src/preview_pdf.rs)) |
| Files in a PDF (`Look Inside`), added for #1072 on 25 December 2026 | Decrypt only, with the user or owner password | RC4 (40 to 128 bits), AES-128 and AES-256 (CBC) of the PDF standard; MD5, SHA-256, SHA-384 and SHA-512 for its keys | `aes` and `cbc`; RC4 in the core ([reader](../crates/core/src/archive/views/pdf/crypt.rs)) |
| Remembered passwords | Stored by macOS | The login keychain through Security.framework; ArcForge implements no cipher for it | [keychain](../crates/platform-fs/src/macos/keychain.rs) |
| Integrity checks and checksums | No secrecy | CRC-32 and RAR 5's BLAKE2sp verify entries as they are read; the Inspector computes CRC-32 or SHA-256 checksums on request | core and the Inspector |

There is no network code and no network entitlement, so none of this protects
communication. Encryption protects the files a user stores in an archive.

### Quick Look extension of the paid app

It links the same archive core but never asks for a password: an encrypted
archive or entry is listed with a lock, or the preview says that the archive
is encrypted. It decrypts nothing a user can reach, and it has no PDF preview.

### ArcForge Unpacker

No cipher is compiled in. An encrypted ZIP and an encrypted PDF are refused
([what it leaves out](../docs/unpacker.md#what-it-leaves-out)), and the
`aes`, `cbc`, `hmac`, `pbkdf2`, `md-5` and `sha1` packages are absent from its
graph. It uses SHA-256 for checksums and CRC-32 for integrity checks only.

### Inputs for the questionnaire

These are facts for whoever answers in App Store Connect, not answers.

- The paid app implements standard encryption itself (AES in RAR, ZIP and 7z)
  in addition to what macOS provides, for files that the user stores. Apple's
  overview counts standard algorithms, the system's crypto and proprietary
  algorithms among the uses that need a determination.
- It also decrypts proprietary ciphers: RAR 1.3 to 2.0 and ZipCrypto. Apple's
  overview quotes the US definition of non-standard cryptography as
  "proprietary or unpublished cryptographic functionality ... not adopted or
  approved by a duly recognized international standards body ... and haven't
  otherwise been published". Both are published, but neither was adopted by a
  standards body; ArcForge only decrypts them.
- France controls encryption apps, with secure storage among the main items
  ([Apple's overview](https://developer.apple.com/help/app-store-connect/manage-app-information/overview-of-export-compliance/), read 17 December 2026).
  Archive encryption stores files securely, so the paid app's distribution in
  France needs its own answer.
- Unpacker contains no encryption beyond hashing and the system's own
  services, which is the input for its separate questionnaire.
- The direct and GitHub editions have the same encryption as the paid app;
  distribution outside the App Store does not settle their export obligations.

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
