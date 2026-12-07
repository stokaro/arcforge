# Mac App Store submission materials

Preparation for [#571](https://github.com/stokaro/arcforge/issues/571), based on
source `98ff42712128eb2468e96571f6e8d6d79be0d8a9` on 7 December 2026.
These are reviewed-source drafts, not an uploaded or approved store release.
The final sandboxed application still needs its own functional verification.

## Distribution boundary

Only the explicitly selected **Mac App Store edition** may acquire App Sandbox
restrictions, store-specific file-access behavior, feature omissions or purchase
validation. Normal development builds and the **direct/website edition** keep
their full existing functionality. Presence of Apple credentials must never
select the store edition implicitly. The direct macOS binary is to be distributed
through the project's website, not public GitHub Releases; its destination and
publication workflow are separate delivery work. Internal GitHub Actions build
artifacts are not a public release channel.

## Prepared files

| File | Use |
| --- | --- |
| [listing.json](listing.json) | English and Russian product-page copy, suggested categories and explicit unresolved fields |
| [review-notes.md](review-notes.md) | Reviewer walkthrough and candidate-verification checklist |
| [screenshots.md](screenshots.md) | Six concrete shots, existing reference scenes and capture requirements |
| [privacy-policy.md](privacy-policy.md) | Website policy draft with the support-contact and retention decisions identified |
| [support.md](support.md) | Support-page draft with report instructions and edition-specific help |
| [audit.md](audit.md) | Source-backed privacy, encryption, licensing and claim inventory |

`listing.json` is a preparation document, not an App Store Connect API payload.
`null` means a real account value, publication decision or final-build result is
still needed. Russian store copy does not claim that the application's interface
is translated into Russian.

The registered bundle ID is `com.stokaro.arcforge`; the Apple team is
`G663WAP3L2`, as recorded in [the release contract](../docs/release.md#application-identity).
Do not substitute a different bundle ID when implementing the store flavor.
Resolve coexistence and settings migration with the direct edition before the
first upload.

## Before using these materials

1. Complete the MAS-only file-access and feature work. Verify the advertised
   operations on the exact signed candidate, including TestFlight installation.
2. Record the numeric store version, monotonically increasing build number,
   minimum macOS version and tested architectures. The workspace's current
   `0.1.0-dev` string is not a finished store versioning policy.
3. Finish the [privacy, encryption and bundled-license review](audit.md). Do not
   infer an encryption exemption from the fact that archive encryption uses AES.
4. Publish the completed support and privacy pages at the chosen website URLs.
   Check them without signing in. The proposed `stokaro.com/arcforge/...` paths
   are suggestions, not verified live pages.
5. Capture the [six screenshots](screenshots.md) from the store candidate.
   Existing developer-build screenshots are references, not proof of MAS behavior.
6. Fill the unresolved listing fields, answer Apple's age-rating/content-rights
   questionnaires and supply the review contact privately in App Store Connect.
7. Select price, countries and release timing. These templates suggest a single
   upfront purchase and manual first release. Account-specific values and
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
