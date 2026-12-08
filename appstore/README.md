# Mac App Store submission materials

Preparation for [#571](https://github.com/stokaro/arcforge/issues/571), based on
source `98ff42712128eb2468e96571f6e8d6d79be0d8a9` on 7 December 2026.
These are reviewed-source drafts, not an uploaded or approved store release.
The final sandboxed application still needs its own functional verification.

## Distribution boundary

Only the explicitly selected **Mac App Store products** may acquire App Sandbox
restrictions, store-specific file-access behavior, feature omissions or purchase
validation. Normal development builds and the **direct/website edition** keep
their full existing functionality. Presence of Apple credentials must never
select the store edition implicitly. The direct macOS binary is to be distributed
through the project's website, not public GitHub Releases; its destination and
publication workflow are separate delivery work. Internal GitHub Actions build
artifacts are not a public release channel.

## Products

| Product | Intended functionality | Distribution |
| --- | --- | --- |
| ArcForge, full direct edition | Existing formats, encryption, archive creation/editing, CLI and integrations remain available | Owner's website, Developer ID signing and notarization |
| ArcForge, paid MAS edition | Retain all feasible functionality; adapt access and packaging for the store. Any necessary encryption exclusion requires separate classification under #637 | Existing paid Mac App Store product |
| ArcForge Unpacker Free | Unpack unencrypted ZIP and TAR.GZ, including the `.tgz` alias; read-only browsing and supported previews. No RAR, 7z, archive passwords/cryptography or archive creation/modification | Separate free Mac App Store product, implementation in [#643](https://github.com/stokaro/arcforge/issues/643) |

The free product is a separate compile-time variant. Its reduced capability set
must not constrain either full ArcForge product. Unsupported providers, archive
cryptography and archive writers must be absent from its final executable and
bundled helpers; hiding their controls is insufficient. Verify all three variants
from the same source revision and preserve the common extraction safety rules.

The free product may include a restrained first-party informational link about
creating archives with full ArcForge. It must remain useful without the full app,
an external unlock or downloaded code. Use a published App Store product link or
neutral official documentation after validating the destination and wording;
do not assume an external purchase call to action is approved for every storefront.
No third-party advertising SDK is part of this product decision.

## Prepared files

| File | Use |
| --- | --- |
| [listing.json](listing.json) | Paid ArcForge English/Russian product-page copy; preserve its name and full-product claims subject to candidate verification |
| [free-listing.json](free-listing.json) | Separate ArcForge Unpacker Free English/Russian copy, precise scope, reviewer draft and screenshot scenes; implementation is still outstanding |
| [review-notes.md](review-notes.md) | Reviewer walkthrough and candidate-verification checklist |
| [screenshots.md](screenshots.md) | Six concrete shots, existing reference scenes and capture requirements |
| [privacy-policy.md](privacy-policy.md) | Website policy draft with the support-contact and retention decisions identified |
| [support.md](support.md) | Support-page draft with report instructions and edition-specific help |
| [audit.md](audit.md) | Source-backed privacy, encryption, licensing and claim inventory |

Both listing files are preparation documents, not App Store Connect API payloads.
`null` means a real account value, publication decision or final-build result is
still needed. Russian store copy does not claim that the application's interface
is translated into Russian.

The paid ArcForge bundle ID is `com.stokaro.arcforge`; the Apple team is
`G663WAP3L2`, as recorded in [the release contract](../docs/release.md#application-identity).
The separate free product's bundle ID is
`com.stokaro.arcforge.unpacker`. Do not repurpose
the paid app record, profile or listing for the free product. Resolve coexistence,
containers and settings migration before the first upload. Private app record
identifiers, SKUs and account statuses are not kept in these drafts.

## Before using these materials

1. Complete the shared MAS-only file-access work and each product's explicit
   capability selection. Verify the advertised operations on each exact signed
   candidate, including TestFlight installation.
2. Record the numeric store version, monotonically increasing build number,
   minimum macOS version and tested architectures. The workspace's current
   `0.1.0-dev` string is not a finished store versioning policy.
3. Finish the [privacy, encryption and bundled-license review](audit.md). Do not
   infer an encryption exemption from the fact that archive encryption uses AES.
4. Publish the completed support and privacy pages at the chosen website URLs.
   Check them without signing in. The proposed `stokaro.com/arcforge/...` paths
   are suggestions, not verified live pages.
5. Capture the [six paid-product scenes](screenshots.md) and the separate free
   ZIP/TAR.GZ browsing, extraction and preview scenes in `free-listing.json`
   from their respective candidates. Free screenshots must not show archive
   creation, editing or passwords. Existing developer-build screenshots are
   references, not proof of either MAS product's behavior.
6. Fill the unresolved listing fields, answer Apple's age-rating/content-rights
   questionnaires and supply the review contact privately in App Store Connect.
7. Select the paid product's price, countries and release timing. Its template
   suggests a single upfront purchase; ArcForge Unpacker Free is a separate
   free app. Both drafts propose manual first release. Account-specific values and
   agreement/compliance statuses stay in App Store Connect, not this public
   repository. Preserve an existing app record and its selected name/SKU.

The Account Holder also needs the current Paid Apps Agreement, banking/tax
details, EU trader information where applicable, and an application to the Small
Business Program if eligible. Account status is not established by these files.
Certificate private keys, API keys, bank/tax data and personal review-contact
details do not belong in this public directory.

## Store field checks

Apple documents a 30-character maximum for the name and subtitle,
4,000 characters for descriptions, and **100 UTF-8 bytes** for keywords.
The draft values fit these limits. Subsequent edits must preserve them.
The primary store category must agree with the bundle's category.

Sources: [App information](https://developer.apple.com/help/app-store-connect/reference/app-information/app-information/),
[Platform version information](https://developer.apple.com/help/app-store-connect/reference/app-information/platform-version-information/),
[App privacy](https://developer.apple.com/help/app-store-connect/manage-app-information/manage-app-privacy/).
