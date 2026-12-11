# Decision: macOS editions and where they are distributed

Status: owner-decided, 10 December 2026. It replaces the plan of
7 December 2026, which kept every macOS binary off GitHub and had two store
products. Tracking: [#571](https://github.com/stokaro/arcforge/issues/571)
and [#641](https://github.com/stokaro/arcforge/issues/641).

## Decision

ArcForge has three macOS editions and two build variants. The restrictions of
the App Store belong only to the store variant.

| Concern | Mac App Store | Paid direct download | Free GitHub build |
| --- | --- | --- | --- |
| Price and priority | Paid, highest priority | Paid, medium priority | Free, low priority |
| Build variant | Store variant, selected explicitly | Ordinary build, the default | Ordinary build, the default |
| Functionality | Reduced, see [below](#what-the-store-edition-leaves-out) | Everything | Everything in the ordinary build |
| Signature | Apple Distribution, with the store profile | Developer ID Application | Ad hoc |
| Notarization | App Store path | Notarized and stapled | Never |
| First launch | Ordinary | Ordinary | Gatekeeper's Open Anyway, again after each downloaded update; see [installing on macOS](../install-macos.md) |
| App Sandbox | Required | No | No |
| CLI and Midnight Commander integration | Decided per helper in [#635](https://github.com/stokaro/arcforge/issues/635) | Included | Included |
| Delivery | Signed installer package uploaded to App Store Connect | Disk image from the owner's site, route to be built | GitHub, see [below](#what-github-publishes) |
| Updates | Apple's channel | Its own channel, tracked separately | Download the next build |
| Credentials | `mac-app-store` environment | Organization `APPLE_*` inputs | None |

The permissions of macOS and the guarantees of extraction and of transactional
writes are the same in all three.

## What the store edition leaves out

The owner called the store edition the reduced one. Until the owner names
features to remove on purpose, it leaves out only what Apple's rules or the
sandbox do not allow. Every such omission is recorded in the capability table
of [#633](https://github.com/stokaro/arcforge/issues/633) with its reason. Known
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
carry a store restriction into an ordinary build.

The store identity is `com.stokaro.arcforge`, team `G663WAP3L2`. Do not
replace it with a new `.mas` ID or the old `org.*` identifier. Coexistence with
the other editions, settings and Keychain are part of
[#633](https://github.com/stokaro/arcforge/issues/633) and
[#635](https://github.com/stokaro/arcforge/issues/635); parallel installation is
not established by this decision. App Store record identifiers and SKUs stay out
of the public repository.

## What GitHub publishes

GitHub gets the ad hoc signed macOS build only. A Developer ID signed file and
a store package never go there, so nobody takes the paid edition from the wrong
place. Today the free build is an artifact of the CI run. Whether it also becomes
an asset of the public GitHub release is open in
[#641](https://github.com/stokaro/arcforge/issues/641); until then the release
workflow attaches Windows and Linux files only, and keeps the signed macOS files
as a separate Actions artifact for the site.

Building and verifying all six native targets stays required whatever is
published where.

## ArcForge Unpacker Free is on hold

The plan of 7 December had a second store product, **ArcForge Unpacker Free**
(`com.stokaro.arcforge.unpacker`,
[#643](https://github.com/stokaro/arcforge/issues/643)), which only unpacks
unencrypted ZIP and TAR.GZ. The list of 10 December does not have it. Its
credential slots, preflight option and
[listing draft](../../appstore/free-listing.json) stay in the repository
unused, and nothing is built for it until the owner confirms it. The variant
selection must allow a third product without a redesign.

## Delivery order

1. Establish the store variant (#633) and apply security-scoped access through
   the document lifecycle (#634).
2. Verify previews, storage, Keychain and helpers (#635); reuse the universal
   bundle (#570).
3. Package and upload the signed store candidate (#636), finish its compliance
   review (#637), and verify both the sandboxed product and the unchanged
   ordinary build (#639).
4. Finish the listing, screenshots and review notes (#638). The owner completes
   account agreements, real credentials, the price and release decisions (#640).

## References

- [Mac App Store review rules, section 2.4.5](https://developer.apple.com/app-store/review/guidelines/)
- [Apple App Sandbox](https://developer.apple.com/documentation/security/app-sandbox)
- [Release contract](../release.md)
- [Submission materials](../../appstore/README.md)
