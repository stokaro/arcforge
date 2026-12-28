# Mac App Store submission materials

Preparation for [#571](https://github.com/stokaro/arcforge/issues/571), started
on 7 December 2026 and checked against the program of 27 December 2026.
These are reviewed-source drafts, not an uploaded or approved store release.
The final sandboxed application still needs its own functional verification.

## Distribution boundary

Only the explicitly selected **Mac App Store builds** may acquire App Sandbox
restrictions, store-specific file-access behavior, feature omissions or purchase
validation. The full build keeps its functionality. Presence of Apple
credentials must never select the store edition implicitly.

## Products

| Product | Intended functionality | Distribution |
| --- | --- | --- |
| ArcForge, Mac App Store | Free to download, with the levels free, Pro and Ultimate ([#1161](https://github.com/stokaro/arcforge/issues/1161)) bought once inside of the app ([#1162](https://github.com/stokaro/arcforge/issues/1162)). Ultimate leaves out what Apple's rules or the sandbox do not allow, and nothing else | Mac App Store |
| ArcForge Unpacker | Unpack unencrypted ZIP and TAR.GZ, including the `.tgz` alias; read-only browsing and supported previews. No RAR, 7z, archive passwords/cryptography or archive creation/modification. The `unpacker-free` variant ([#643](https://github.com/stokaro/arcforge/issues/643), [details](../docs/unpacker.md)) | Separate free Mac App Store product |
| ArcForge, paid direct download | Existing formats, encryption, archive creation/editing, CLI and integrations remain available | Owner's site, Developer ID signing and notarization |
| ArcForge, free build | Without creation of RAR and 7z, encryption, automation and renaming ([#784](https://github.com/stokaro/arcforge/issues/784)), signed ad hoc and never notarized | GitHub |

The [distribution decision](../docs/decisions/macos-distribution.md) records the
editions and what each leaves out. Unpacker is a separate compile-time
variant: what it leaves out is absent from its final executable and helpers, and
hiding a control is not enough. It stays useful without the full app, and it may
have one quiet link about it. No third-party advertising SDK is part of it.

ArcForge is submitted and released first. ArcForge Unpacker follows after that
([why](audit.md#two-apps-and-later-perhaps-four)), and nothing of ArcForge waits
for it. The texts of ArcForge do not name it.

## Prepared files

| File | Use |
| --- | --- |
| [listing.json](listing.json) | ArcForge English/Russian product-page copy; preserve its name, and keep a claim only if the store build meets it |
| [free-listing.json](free-listing.json) | Separate ArcForge Unpacker English/Russian copy, precise scope, reviewer draft and screenshot scenes; the signed store candidate is not verified yet |
| [review-notes.md](review-notes.md) | Reviewer walkthrough and candidate-verification checklist |
| [screenshots.md](screenshots.md) | Six concrete shots, existing reference scenes and capture requirements |
| [privacy-policy.md](privacy-policy.md) | Privacy policy draft for both apps and their support channels |
| [support.md](support.md) | Email support, public issue reporting and help for both apps |
| [audit.md](audit.md) | Source-backed privacy, encryption, licensing and claim inventory |

Both listing files are preparation documents, not App Store Connect API payloads.
`null` means a real account value, publication decision or final-build result is
still needed. Russian store copy does not claim that the application's interface
is translated into Russian.

The existing English App Store title is **ArcForge: Archive Manager**
(Apple ID `6844269021`). The installed app remains **ArcForge.app**.
The candidate job compares the bundle with `bundle_name`. Localized names
belong to the store page. The second product is **ArcForge Unpacker**.

The ArcForge Mac App Store bundle ID is `com.stokaro.arcforge`; the Apple team is
`G663WAP3L2`, as recorded in [the release contract](../docs/release.md#application-identity).
The separate free product's bundle ID is
`com.stokaro.arcforge.unpacker`. Do not repurpose
the ArcForge app record, profile or listing for the free product. Resolve coexistence,
containers and settings migration before the first upload. Private app record
identifiers, SKUs and account statuses are not kept in these drafts.

## Support and privacy links

Both listing drafts link to the same public GitHub pages on `main`. A support request
can go directly to [ask@stokaro.com](mailto:ask@stokaro.com) without a GitHub
account. Keep the private App Review contact separate.

| App Store Connect field | Public URL |
| --- | --- |
| Support URL | <https://github.com/stokaro/arcforge/blob/main/appstore/support.md> |
| Privacy Policy URL | <https://github.com/stokaro/arcforge/blob/main/appstore/privacy-policy.md> |

The two apps can use the same links even though ArcForge ships first.
Check both pages without signing in after any change to the release branch.
The optional marketing page remains a proposal. Verify the policy against
the signed build and its StoreKit behavior before submitting for review.

## Before using these materials

1. Complete the shared MAS-only file-access work and each product's explicit
   capability selection. Verify the advertised operations on each exact signed
   candidate, including TestFlight installation.
2. Record the numeric store version, monotonically increasing build number,
   minimum macOS version and tested architectures. The workspace's current
   `-dev` version string is not a finished store versioning policy.
3. Finish the [privacy, encryption and bundled-license review](audit.md). Do not
   infer an encryption exemption from the fact that archive encryption uses AES.
4. Complete the [privacy review](audit.md#privacy-and-data-flow), confirm the
   support contact details, replace the policy draft notice with its effective
   date, and publish the [two pages](#support-and-privacy-links). Check the
   email links and open each URL in a signed-out browser before using it.
5. Capture the [six paid-product scenes](screenshots.md) and the separate free
   ZIP/TAR.GZ browsing, extraction and preview scenes in `free-listing.json`
   from their respective candidates. Free screenshots must not show archive
   creation, editing or passwords. Existing developer-build screenshots are
   references, not proof of either MAS product's behavior.
6. Fill the unresolved listing fields, answer Apple's age-rating/content-rights
   questionnaires and supply the review contact privately in App Store Connect.
7. Select the prices of Pro, Ultimate and the upgrade, the days of the trial,
   the countries and the release timing. ArcForge Unpacker is a separate free
   app without purchases. Both drafts propose manual first release. Account-specific values and
   agreement/compliance statuses stay in App Store Connect, not this public
   repository. Preserve an existing app record and its selected name/SKU.

The Account Holder also needs the current Paid Apps Agreement, banking/tax
details, EU trader information where applicable, and an application to the Small
Business Program if eligible. Account status is not established by these files.
Certificate private keys, API keys, bank/tax data and personal review-contact
details do not belong in this public directory.

## Review samples

Run the [Retina rehearsal](screenshots.md#retina-capture-rehearsal).
Download the matching sample artifact after a successful run. Unzip it once
to get the inputs. The workflow exports only the synthetic files used in that
product’s rehearsal. Keep the separate listing artifact for internal review.

| Product | Artifact | Contents |
| --- | --- | --- |
| ArcForge | `review-samples-app-store` | `Design Assets.zip`, `Overview.txt` and `Palette.txt` for the [paid walkthrough](review-notes.md). |
| ArcForge Unpacker | `review-samples-unpacker-free` | `Trip Photos.zip` and `Field Notes.tar.gz` for `review_notes_draft_en` in [the Free listing](free-listing.json). |

Before submission, check the samples against the exact submitted app and
record its version and build privately. The development rehearsal alone
cannot establish that the submitted version works. After replacing the
placeholders, check the final Notes field again against the [4,000-byte
limit](https://developer.apple.com/help/app-store-connect/reference/app-information/platform-version-information/).

## Store field checks

Apple documents a 30-character maximum for the name and subtitle,
4,000 characters for descriptions, 170 for promotional text, and **100 UTF-8
bytes** for keywords. The credential-free Mac App Store workflow checks these
limits and the product name for each localization, plus the sample references
and UTF-8 size of both reviewer drafts. The universal development package job
also compares each app’s display name, bundle name, identifier and category in
`Info.plist` with its listing.

Run the same draft checks locally with
`python3 -B -m unittest discover -s scripts -p test_mas_listing.py -v`.

Sources: [App information](https://developer.apple.com/help/app-store-connect/reference/app-information/app-information/),
[Platform version information](https://developer.apple.com/help/app-store-connect/reference/app-information/platform-version-information/),
[App privacy](https://developer.apple.com/help/app-store-connect/manage-app-information/manage-app-privacy/).
