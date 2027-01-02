# Decision: macOS editions and where they are distributed

Status: owner-decided, 10 December 2026, completed 11 December 2026. It
replaces the plan of 7 December 2026, which kept every macOS binary off GitHub.
Since 27 December 2026 ArcForge in the store has [three levels](levels.md), and the
build on GitHub has the free one. On December 28, 2026, the owner chose
macOS 12.0 as the minimum for ArcForge with StoreKit 2 purchases. ArcForge
Unpacker and both direct builds keep macOS 11.0.
Tracking: [#571](https://github.com/stokaro/arcforge/issues/571),
[#641](https://github.com/stokaro/arcforge/issues/641) and
[#784](https://github.com/stokaro/arcforge/issues/784).

## Decision

ArcForge has four macOS products, each with a build variant of its own. Windows
and Linux use the `full` variant.

| Concern | ArcForge, Mac App Store | ArcForge Unpacker | Paid direct download | Free GitHub build |
| --- | --- | --- | --- | --- |
| Price and priority | Free, with ArcForge Pro and ArcForge Ultimate as purchases inside; highest | Free, after ArcForge is available | Paid, medium | Free, low |
| Build variant | `app-store` | `unpacker-free` | `full`, the default | `free` |
| Functionality | [By level](../levels.md), without [what the store does not allow](#what-the-store-edition-leaves-out) | [Unpacking of ZIP and TAR.GZ](#arcforge-unpacker) | Everything | [The free level](#what-the-free-github-build-leaves-out) |
| Signature | Apple Distribution, with the store profile | Apple Distribution, with its own profile | Developer ID Application | Ad hoc |
| Notarization | App Store path | App Store path | Notarized and stapled | Never |
| First launch | Ordinary | Ordinary | Ordinary | Gatekeeper's Open Anyway, again after each downloaded update; see [installing on macOS](../install-macos.md) |
| App Sandbox | Required | Required | No | No |
| CLI and Midnight Commander integration | Decided per helper in [#635](https://github.com/stokaro/arcforge/issues/635) | None | Included | Included |
| Delivery | Signed installer package uploaded to App Store Connect | The same, under its own app record | Disk image from the owner's site, route to be built | GitHub, see [below](#what-github-publishes) |
| Updates | Apple's channel | Apple's channel | Its own channel, tracked separately | Download the next build |
| Credentials | `mac-app-store` environment | The same, with its own profile | Organization `APPLE_*` inputs | None |

The permissions of macOS and the guarantees of extraction and of transactional
writes are the same in all of them. The limits of the free GitHub build concern
the desktop application: the `afc` beside it is complete.

## Organizations and managed Macs

[Apple's deployment guide](https://support.apple.com/guide/deployment/intro-to-content-distribution-depe1553f932/web)
excludes in-app purchases from volume purchasing, managed apps and
Managed Apple Accounts. Assigning ArcForge through Apps and Books does
not provide a way to buy Pro or Ultimate. ArcForge Unpacker offers no
purchases.

The planned channel for organizations that need paid features is the
[direct Mac download](https://github.com/stokaro/arcforge/issues/641).
It currently builds with all features. Its sales process and commercial
terms are pending. The [Windows edition](https://github.com/stokaro/arcforge/issues/807)
also has its own distribution work. Use the same [feature table](../levels.md)
for future Pro and Ultimate offers in either channel. Neither build
reads a Mac App Store purchase and the store build accepts no external key.

## What the free GitHub build leaves out

Everything of ArcForge Pro and ArcForge Ultimate: [the table](../levels.md) has both. It
opens and creates ZIP, TAR, TAR.GZ and TAR.XZ, and changes nothing in an archive. Until
27 December 2026 it opened every format and added and deleted entries
([#784](https://github.com/stokaro/arcforge/issues/784)); one table for the store and for
GitHub is easier to explain.

What is left out has no command, button or shortcut, and nothing is shown disabled to
advertise. A file that needs a higher level is named with that level, and one button opens
the page about the levels. The settings of the full edition stay in the file for the parts
that are left out, unchanged. The
[build variants](build-variants.md#what-the-free-edition-has) have the details.

## What the store edition leaves out

Only what Apple's rules or the sandbox do not allow. Every such omission is
recorded in the capability table of
[#633](https://github.com/stokaro/arcforge/issues/633) with its reason. Known
today:

- The Quick Look extension has no Open in ArcForge button, because it needs a
  temporary sandbox exception
  ([decision](native-preview-hosts.md#open-in-arcforge)).
- Archive encryption stays unless the review in
  [#637](https://github.com/stokaro/arcforge/issues/637) finds an exclusion
  necessary; then the smallest affected part is left out at compile time.

Where macOS offers a way to authorize an operation, the store edition uses it
instead of dropping the operation.

## Implementation boundary

The archive core stays shared and independent of AppKit and egui. File
authorization, bookmark lifetimes and store policy belong to the platform and
application layers. The variant is an explicit build and package input: store
credentials, a receipt or the state of the machine never select it. Provenance
names the variant, and feature unification or reused Cargo outputs must not
carry a restriction into another variant. What a variant offers is one
capability set that the workspace asks.

The code for Windows and macOS only is under PolyForm Strict, the rest under MIT
([licensing](licensing.md)). PolyForm Strict allows no commercial use, so the
paid editions need terms for their buyers.

The paid store identity is `com.stokaro.arcforge`, team `G663WAP3L2`. Do not
replace it with a new `.mas` ID or the old `org.*` identifier. Coexistence with
the other editions, settings and Keychain are part of
[#633](https://github.com/stokaro/arcforge/issues/633) and
[#635](https://github.com/stokaro/arcforge/issues/635); parallel installation is
not established by this decision. App Store record identifiers and SKUs stay out
of the public repository.

## What GitHub publishes

GitHub gets the ad hoc signed macOS build only. A Developer ID signed file and
a store package never go there, so nobody takes the paid edition from the wrong
place. The free build is an artifact of the CI run. CI also packages and checks
the full edition on main, and keeps only the record of that check. Whether the
free build also becomes an asset of the public GitHub release is open in
[#641](https://github.com/stokaro/arcforge/issues/641); until then the release
workflow attaches Windows and Linux files only, and keeps the signed macOS files
as a separate Actions artifact for the site.

The repository is public, so an Actions artifact is a download for everybody with
a GitHub account. A signed macOS package is therefore
[encrypted](../release.md#signed-packages-in-a-public-repository) before a workflow
uploads it.

Building and verifying all six native targets stays required whatever is
published where.

## ArcForge Unpacker

The app was called ArcForge Unpacker Free until 27 December 2026. App Review
does not accept a price in the name of an app, and has rejected names with
"Free" for that reason ([guideline 2.3.7](https://developer.apple.com/app-store/review/guidelines/#2.3.7),
[a report](https://developer.apple.com/forums/thread/742716)). The owner
dropped the word. The bundle ID, the `unpacker-free` variant and the names of
the GitHub secrets stay.

A separate store app, `com.stokaro.arcforge.unpacker`
([#643](https://github.com/stokaro/arcforge/issues/643)). It unpacks unencrypted
ZIP and gzip-compressed TAR (`.tar.gz`, `.tgz`) and shows and previews what is
in them. It has no raw TAR, other TAR compression, standalone gzip, RAR or 7z,
also not through a nested archive or Open As, no passwords, and nothing that
creates or changes an archive. Its final binary contains no code for what it
leaves out; a hidden command is not enough. It has its own app record, profile,
container and [listing](../../appstore/free-listing.json), and it may name the
full ArcForge in one quiet link. The `unpacker-free`
[variant](build-variants.md#arcforge-unpacker) builds it;
[its page](../unpacker.md) says what it opens and leaves out.

## Delivery order

[Release ArcForge first](../mac-app-store-setup.md). Once the public
product page is available, check the link in the packaged ArcForge
Unpacker and submit Unpacker separately. Each app has its own review.

1. Establish the variants (#633), the free GitHub edition (#784) and Unpacker
   (#643), all done, and apply security-scoped access through the document
   lifecycle (#634).
2. Verify previews, storage, Keychain and helpers (#635); reuse the universal
   bundle (#570).
3. Package and upload the signed store candidates (#636), finish their
   compliance review (#637), and verify the sandboxed products and the unchanged
   full build (#639).
4. Finish the listings, screenshots and review notes (#638). The owner completes
   account agreements, real credentials, the price and release decisions (#640).

## References

- [Mac App Store review rules, section 2.4.5](https://developer.apple.com/app-store/review/guidelines/)
- [Apple App Sandbox](https://developer.apple.com/documentation/security/app-sandbox)
- [Release contract](../release.md)
- [Submission materials](../../appstore/README.md)
