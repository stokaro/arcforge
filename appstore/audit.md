# Submission claim and compliance inventory

Source reviewed: `98ff42712128eb2468e96571f6e8d6d79be0d8a9`, 7 December 2026.
This is a source inventory to finish against the actual signed Mac App Store
candidate. It is not a completed runtime audit or an export classification.
All adaptation discussed here applies only to the store edition. The ordinary
build, which is the paid direct download and the free GitHub build, retains its
existing functionality.

## Product-page claims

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
| Application settings | [settings.rs](../crates/core/src/settings.rs) stores appearance, favorite paths, editor choices and other preferences; [preferences.rs](../crates/ui-egui/src/preferences.rs) currently uses the platform config directory or explicit portable home | Verify MAS container storage, migration, retained grants and deletion behavior |
| Archive passwords | [ArchivePassword](../crates/core/src/archive/password.rs) redacts/zeroizes session secrets; [desktop integration](../apps/arcforge/src/platform.rs) installs the optional system credential store | Verify access groups, persistence/forget actions and direct/MAS coexistence |
| Temporary decrypted copies | [Temporary-copy contract](../docs/zip-browser.md#temporary-copies-and-recovery) covers preview/external-editor copies and recovery | Verify sandbox paths, permissions, cleanup and interruption behavior |
| Online Help | [help.rs](../crates/ui-egui/src/help.rs) opens project documentation in the default browser; bundled release notes/notices fall back to online files when missing | Confirm the shipped bundle contains the intended files and list browser destinations |
| Report an Issue | `help.rs::issue_url` includes application version, OS and CPU architecture in the GitHub new-issue URL | Treat opening the URL as sending those fields to GitHub, even before the user submits a public issue |
| Copy Diagnostics | `help.rs::diagnostics` assembles version/build/system/renderer/provider/preferences into the clipboard; implementation omits archive paths and user/computer names | Verify the exact candidate's output and that there is no automatic submission |
| Telemetry and crash reporting | A targeted source scan of `apps/` and first-party core/UI/macOS code found no `reqwest`, `ureq`, `TcpStream`, `UdpSocket`, analytics or Sentry integration | This limited scan does not establish behavior of every dependency, OS service or future code change; finish the binary/SDK and runtime audit |
| Support and website | This directory contains drafts only | Confirm contact, actual service providers, retention, website logging and applicable App Privacy treatment of optional support |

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

| Implementation | Evidence at the reviewed source | Classification input |
| --- | --- | --- |
| RAR encryption/decryption | `cipher_name` in [RAR provider](../crates/core/src/archive/rar/mod.rs) identifies AES-256, AES-128 and RAR 1.3, 1.5 and 2.0 legacy ciphers | Inventory actual supported read/write paths, purposes and key sizes; do not describe the binary as using only Apple-provided encryption |
| Rust crypto dependencies | [Cargo.lock](../Cargo.lock) pins `rars` with `aes`, `hmac`, `sha1` and `sha2` dependencies | Review the compiled features and implementation supplied by the pinned fork |
| 7z | [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md#7z-parser-source) records `sevenz-rust2` with compression enabled and AES disabled; [7z contract](../docs/sevenz.md) lists encrypted content/headers outside the current subset | Distinguish source code present in the checkout from code included/enabled in the product |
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
