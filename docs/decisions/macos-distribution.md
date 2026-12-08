# Decision: separate macOS distribution policies

Status: owner-decided distribution boundary, 7 December 2026.
Implementation tracking: [#571](https://github.com/stokaro/arcforge/issues/571)
and [#641](https://github.com/stokaro/arcforge/issues/641).

## Decision

ArcForge has two intended macOS distribution channels and three explicit product
variants. App Store restrictions belong only to the selected store products.
The direct edition keeps the existing application's full functionality and is
intended for the owner's website. The paid Mac App Store product retains all
feasible functionality; the separate **ArcForge Unpacker Free** product is
limited to unpacking unencrypted ZIP and TAR.GZ. macOS binaries are not published
in GitHub Releases.

| Concern | Full direct ArcForge | Paid MAS ArcForge | ArcForge Unpacker Free |
| --- | --- | --- | --- |
| Selection | Normal build remains the default | Explicit paid store build/package input | Explicit free store build/package input |
| Archive formats | Existing full behavior retained | Retain all feasible formats and operations | Unencrypted ZIP and gzip-compressed TAR only; `.tgz` is an alias |
| Creation and editing | Existing full behavior retained | Retain feasible creation/editing workflows with scoped access | No archive creation, update, rename, delete, Save or Save As; safe extraction writes destination files only |
| Archive encryption | Existing full support retained | Classify actual crypto under #637 before considering minimal necessary exclusions | No archive cryptography, password prompts or password storage |
| Application signature | Developer ID Application | Apple Distribution / Mac App Distribution | Apple Distribution / Mac App Distribution, with the free product's own profile |
| Delivery | Website ZIP/DMG, destination still to be implemented | Signed installer package uploaded to the paid app | Separate signed installer package uploaded to the free app |
| Notarization | Existing Developer ID notarization and stapling | App Store distribution path | App Store distribution path |
| App Sandbox | Not introduced by store preparation | Required; scope access through the macOS adapter | Required; reuse the same authorization boundary |
| CLI / MC integration | Existing CLI and integration commands retained | Helper inventory and allowed integration behavior need specific validation | Do not embed the full CLI or helpers that restore excluded operations |
| Application updates | Website channel, tracked separately | Apple's update channel | Apple's update channel |
| Purchase verification | No StoreKit dependency imposed | Optional product decision | Free standalone app; full ArcForge remains a separate product |
| Credentials | Existing organization `APPLE_*` inputs | Separate store environment and selected paid profile | Explicit free bundle/profile selection; never silently reuse the paid identity |

The ordinary platform permissions and archive-safety guarantees continue to
apply to all three variants. Preserving direct functionality does not bypass macOS
privacy controls or the application's safe extraction and transactional writes.

## Implementation boundary

The archive core remains shared and independent of AppKit and egui. Native file
authorization, bookmark lifetimes and store integration policy belong at the
existing platform/application boundary. Merely providing store credentials must
never change normal build behavior. Build provenance must distinguish flavors;
feature unification or reused Cargo outputs must not transfer the free product's
restrictions into paid MAS or direct packages.

The free unpacker is implementation work under
[#643](https://github.com/stokaro/arcforge/issues/643). Its final runtime graph,
executable and bundled helpers must exclude unsupported providers, archive
cryptography and archive-writing code. Compile-time selection must cover backend
dispatch and native UI actions, not just menus. Read-only browsing and supported
previews are permitted. Raw TAR, standalone gzip payloads, other TAR compression,
RAR and 7z are outside its scope, including through nested/open-as routes.
Integrity checks and OS security remain in place. Final dependency inspection
and export classification are still required for each actual binary.

The paid ArcForge identity is `com.stokaro.arcforge`, team `G663WAP3L2`.
Do not silently replace it with a new `.mas` ID or revert to the old `org.*`
identifier. Coexistence, settings and Keychain migration are an explicit part of
[#633](https://github.com/stokaro/arcforge/issues/633) and
[#635](https://github.com/stokaro/arcforge/issues/635); parallel installation is
not established by this decision.

The free identity is `com.stokaro.arcforge.unpacker`.
It must use a separate app record, profile selection, container and
listing; keep private App Store record identifiers and SKUs out of the public
repository. Do not rename or reduce the existing paid product to create the free
unpacker. The separate [free listing](../../appstore/free-listing.json) is a draft,
not evidence that this variant has been built or submitted.

## First-party promotion

The free product may include a restrained informational link about full
ArcForge's archive-creation capability, such as a secondary Help/About entry.
It does not use a third-party advertising SDK or require another app to unpack
supported files. The destination may be the full product's published App Store
page or neutral official documentation. Check the actual wording and destination
against applicable storefront rules; do not assume an external purchase banner
is universally permitted. No external unlock or downloaded code restores the
free product's excluded functionality.

## Publication inventory

Building and verifying all six native targets remains required. Public GitHub
Release assets are a separate inventory containing Windows/Linux files only.
macOS build/test artifacts may remain in GitHub Actions for CI and the eventual
website handoff. These artifacts are not the public macOS download channel.
The website storage provider, public URLs and update service remain work under
#641; no provider credentials are invented before the destination is selected.

## Delivery order

1. Establish the three-product flavor boundary (#633), implement the free
   unpacker (#643), and apply security-scoped access throughout the document
   lifecycle (#634).
2. Verify MAS previews, storage, Keychain and helpers (#635); reuse universal
   assembly work (#570).
3. Package and upload correctly signed store candidates (#636), finish
   candidate-specific compliance (#637), and verify both sandboxed products and
   the unchanged full direct application (#639).
4. Finalize separate paid/free listings, screenshots and review notes (#638).
   The owner completes account agreements, real credentials, the paid price and
   release decisions (#640).

Preparation scripts and content drafts do not implement a sandboxed application.
Track each implementation and validation result separately in #571.

## References

- [Mac App Store review rules, section 2.4.5](https://developer.apple.com/app-store/review/guidelines/)
- [Apple App Sandbox](https://developer.apple.com/documentation/security/app-sandbox)
- [Release contract](../release.md)
- [Submission materials](../../appstore/README.md)
