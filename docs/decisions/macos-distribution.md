# Decision: separate macOS distribution policies

Status: owner-decided distribution boundary, 7 December 2026.
Implementation tracking: [#571](https://github.com/stokaro/arcforge/issues/571)
and [#641](https://github.com/stokaro/arcforge/issues/641).

## Decision

ArcForge has two intended macOS distribution channels. App Store restrictions
belong only to an explicitly selected Mac App Store build. The direct edition
keeps the existing application's full functionality and is intended for the
owner's website. macOS binaries are not published in GitHub Releases.

| Concern | Direct / website edition | Mac App Store edition |
| --- | --- | --- |
| Selection | Normal build remains the default | Explicit store build/package input |
| Application signature | Developer ID Application | Apple Distribution / Mac App Distribution |
| Delivery | Website ZIP/DMG, destination still to be implemented | Signed installer package uploaded to Apple |
| Notarization | Existing Developer ID notarization and stapling | App Store distribution path |
| App Sandbox | Not introduced by store preparation | Required; scope access through the macOS adapter |
| File operations and integrations | Existing full behavior retained | Adapt each operation to approved OS access; omit an action only in this edition if necessary |
| CLI / MC integration | Existing CLI and integration commands retained | Helper inventory and allowed integration behavior need specific validation |
| Application updates | Website channel, tracked separately | Apple's update channel |
| Purchase verification | No StoreKit dependency imposed | Optional product decision, not a mandatory new license system |
| Credentials | Existing organization `APPLE_*` inputs | Separate `mac-app-store` environment |

The ordinary platform permissions and archive-safety guarantees continue to
apply to both editions. Preserving direct functionality does not bypass macOS
privacy controls or the application's safe extraction and transactional writes.

## Implementation boundary

The archive core remains shared and independent of AppKit and egui. Native file
authorization, bookmark lifetimes and store integration policy belong at the
existing platform/application boundary. Merely providing store credentials must
never change normal build behavior. Build provenance must distinguish flavors;
feature unification or reused Cargo outputs must not turn a direct package into
the restricted edition.

The registered app identity is `com.stokaro.arcforge`, team `G663WAP3L2`.
Do not silently replace it with a new `.mas` ID or revert to the old `org.*`
identifier. Coexistence, settings and Keychain migration are an explicit part of
[#633](https://github.com/stokaro/arcforge/issues/633) and
[#635](https://github.com/stokaro/arcforge/issues/635); parallel installation is
not established by this decision.

## Publication inventory

Building and verifying all six native targets remains required. Public GitHub
Release assets are a separate inventory containing Windows/Linux files only.
macOS build/test artifacts may remain in GitHub Actions for CI and the eventual
website handoff. These artifacts are not the public macOS download channel.
The website storage provider, public URLs and update service remain work under
#641; no provider credentials are invented before the destination is selected.

## Delivery order

1. Establish the explicit flavor boundary (#633) and security-scoped access
   throughout the document lifecycle (#634).
2. Verify MAS previews, storage, Keychain and helpers (#635); reuse universal
   assembly work (#570).
3. Package and upload a correctly signed candidate (#636), finish compliance
   (#637), and verify the actual sandboxed and direct applications (#639).
4. Finalize the prepared listing/pages/screenshots (#638). The owner completes
   account agreements, real credentials, price and first submission (#640).

Preparation scripts and content drafts do not implement a sandboxed application.
Track each implementation and validation result separately in #571.

## References

- [Mac App Store review rules, section 2.4.5](https://developer.apple.com/app-store/review/guidelines/)
- [Apple App Sandbox](https://developer.apple.com/documentation/security/app-sandbox)
- [Release contract](../release.md)
- [Submission materials](../../appstore/README.md)
