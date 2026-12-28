# Mac App Store setup

Tracking: [publication checklist #571](https://github.com/stokaro/arcforge/issues/571).
The [distribution decision](decisions/macos-distribution.md) keeps store-only
restrictions out of the other builds.

## What the owner does

These steps need the company's Apple account, so nobody else can do them. They
are in the right order. Two websites are used:

- **Developer account**, <https://developer.apple.com/account>: certificates and
  profiles, which prove to Apple who made an app.
- **App Store Connect**, <https://appstoreconnect.apple.com>: the shop, with the
  apps, their texts, prices and contracts.

Everything here is about **ArcForge**, which comes first. ArcForge Unpacker
follows after ArcForge is released, and nothing in steps 1 to 16 waits for it.
Its few steps are [at the end](#later-arcforge-unpacker).

Sign in as the **Account Holder**, the person who joined the Apple Developer
Program for the company. Only this person can accept the contracts.

Never put a password, a key or a file from these steps into an issue, a chat, a
screenshot or the repository. They go into the GitHub environment and nowhere
else.

| Word | What it means here |
| --- | --- |
| Bundle ID | The technical name of an app. It never changes. |
| Certificate | A file from Apple that proves who signed the app. It works only together with a private key, which stays on your Mac. |
| `.p12` file | A certificate and its private key in one file, locked with a password. |
| Provisioning profile | A file from Apple that connects one app with one certificate. |
| API key | A key that lets GitHub upload to App Store Connect without your password. |
| Build | One uploaded package. A version, such as 1.0.0, can have many builds. |
| TestFlight | Apple's app for trying a build before customers get it. |

### 1. Contracts, bank and tax

ArcForge is free to download, but it sells Pro and Ultimate. For that Apple
needs the contract for paid apps, a bank account and a tax form.

1. Open App Store Connect and choose **Business**.
2. On **Agreements**, find **Paid Apps** and click **View and Agree to Terms**.
   Read it and click **Agree**. This cannot be undone.
3. On the same page, add the company's account under **Bank Accounts**.
4. Under **Tax Forms**, click **Add Tax Info** and fill in the form that
   appears. A company outside of the United States answers some questions and
   then gets the right American form.

Apple checks these for some days. You can go on with the next steps.
([Contract](https://developer.apple.com/help/app-store-connect/manage-agreements/sign-and-update-agreements),
[bank](https://developer.apple.com/help/app-store-connect/manage-banking-information/enter-banking-information),
[tax](https://developer.apple.com/help/app-store-connect/manage-tax-information/provide-tax-information))

### 2. Trader details for the European Union

The European Union wants customers to see who sells an app. Without an answer
Apple does not offer the apps there.

1. **Business**, **Agreements**, scroll to **Compliance**. Next to **Digital
   Services Act** click **Complete Compliance Requirements**.
2. Choose whether this is a trader account. Apple does not decide this for you.
   Its page says that income from an app and a business behind it speak for a
   trader.
3. A trader enters a phone number and an email address, confirms both with a
   code, and uploads a document that shows the company's name and address.
   Apple shows the address, the phone number and the email address in the shop.

([Trader requirements](https://developer.apple.com/help/app-store-connect/manage-compliance-information/manage-european-union-digital-services-act-trader-requirements))

### 3. Lower commission, if the company qualifies

Apple takes 15 percent instead of its standard share from companies that earned
up to one million US dollars in the calendar year before, and from new ones.
Apply at
[App Store Small Business Program](https://developer.apple.com/app-store/small-business-program/)
after step 1. Apple asks for other developer accounts that belong to the company
or own it.

### 4. The app name in the developer account

1. Open the developer account and choose **Identifiers**.
2. Look for `com.stokaro.arcforge`. If it exists, leave it as it is.
3. If it is missing: click **+**, choose **App IDs**, then **App**. Write
   `ArcForge` as the description, choose **Explicit** and enter the bundle ID
   exactly as above. Select no capabilities. Click **Continue** and
   **Register**.

### 5. The app in App Store Connect

In **Apps**, open **ArcForge: Archive Manager** (Apple ID `6844269021`).
Keep its SKU. Check that the selected macOS version belongs to
`com.stokaro.arcforge`. The app appears as **ArcForge** in Finder.
Use the separate **ArcForge Unpacker** record for the second product.

### 6. Two certificates

You need a Mac for this step. The private keys are made on it.

1. Open **Keychain Access** (press Command-Space and type its name).
2. In the menu **Keychain Access > Certificate Assistant** choose **Request a
   Certificate From a Certificate Authority**. Enter your email address, and
   `ArcForge app` as the common name. Leave the CA email address empty. Choose
   **Saved to disk** and **Continue**. This makes a file.
3. Do the same again with the common name `ArcForge installer`. Now there are
   two files.
4. Open the developer account, **Certificates**, and click **+**. Choose **Apple
   Distribution**, upload the first file, and download the certificate.
5. Click **+** again. Choose **Mac Installer Distribution**, upload the second
   file, and download the certificate.
6. Double-click both downloaded files. They appear in Keychain Access under **My
   Certificates**, as `Apple Distribution: …` and
   `3rd Party Mac Developer Installer: …`.
7. Click one of them, choose **File > Export Items…**, the format **Personal
   Information Exchange (.p12)**, and a strong new password. Do the same with the
   other one. Export them one by one, not together. If `.p12` cannot be chosen,
   the private key is missing, and the certificate was made on another Mac.

Keep both `.p12` files and their passwords in the company's password manager.
A team has [one certificate of each kind](https://developer.apple.com/help/account/certificates/certificates-overview/).
If one exists already, use it, but only if you have its private key.

### 7. The profile

1. Open the developer account, **Profiles**, and click **+**.
2. Under **Distribution** choose **Mac App Store Connect**.
3. Choose the App ID `com.stokaro.arcforge` and then the **Apple Distribution**
   certificate of step 6.
4. Name it `ArcForge Mac App Store`, click **Generate** and **Download**.

A profile ends after about a year, together with the certificate. Then make new
ones and replace the secrets. Apps that people have installed go on working.

### 8. The key for uploads

1. Open App Store Connect, **Users and Access**, **Integrations**, **App Store
   Connect API**, **Team Keys**. The first time, click **Request Access** and
   accept the terms.
2. Click **Generate API Key**. Name it `ArcForge upload` and choose the access
   **Developer**. That is enough for uploads. Do not choose Admin.
3. Download the file `AuthKey_….p8`. This works only once.
4. Copy the **Key ID** from the list and the **Issuer ID** above it.

### 9. Put them into GitHub

Open the
[environment mac-app-store](https://github.com/stokaro/arcforge/settings/environments/29918933940/edit).
Every secret is there already with a placeholder. Click the pencil next to it,
paste the new value and save. GitHub never shows a value again.

A file has to become text first. Open **Terminal**, type `base64 -i ` with a
space at the end, drag the file into the window, type ` | pbcopy` and press
Return. The text is now in the clipboard.

| Secret | What to paste | Made in step |
| --- | --- | --- |
| `MAS_APP_CERT_P12` | The `Apple Distribution` `.p12` file as text | 6 |
| `MAS_APP_CERT_PASSWORD` | The password of that file | 6 |
| `MAS_INSTALLER_CERT_P12` | The `Mac Installer` `.p12` file as text | 6 |
| `MAS_INSTALLER_CERT_PASSWORD` | The password of that file | 6 |
| `MAS_PROVISIONING_PROFILE` | The profile of ArcForge as text | 7 |
| `ASC_API_KEY` | The `.p8` file: open it in TextEdit and copy everything, also the first and the last line. Not through `base64`. | 8 |
| `ASC_API_KEY_ID` | The Key ID | 8 |
| `ASC_API_ISSUER_ID` | The Issuer ID | 8 |

`MAS_FREE_PROVISIONING_PROFILE` belongs to ArcForge Unpacker. Leave its
placeholder for now.

The variables below the secrets are filled in. Leave them. The secrets that
begin with `APPLE_` belong to the download from the website. Do not change them.

### 10. Check them

1. Open **Actions**, **Mac App Store credential preflight**, **Run workflow**.
   Choose the branch `main` and `paid`.
2. Open the finished run. The summary says **Local credential checks passed**,
   or names each secret that is wrong and why. It never shows a value.

This check stays on GitHub. It sends nothing to Apple.

### 11. What is sold inside of ArcForge

Open **Apps**, **ArcForge**, **In-App Purchases** (under **Monetization**), and
click **+** for each of these.
All are **Non-Consumable**, which means bought once and kept.

| Reference name | Product ID | Display name | Price |
| --- | --- | --- | --- |
| Trial | `com.stokaro.arcforge.trial` | `14-day Trial`, with the number of days that you decide | Free |
| Pro | `com.stokaro.arcforge.pro` | `ArcForge Pro` | You decide |
| Ultimate | `com.stokaro.arcforge.ultimate` | `ArcForge Ultimate` | You decide |
| Ultimate for owners of Pro | `com.stokaro.arcforge.ultimate.upgrade` | `Upgrade to Ultimate` | You decide, usually the difference |

- A product ID can never be changed or used again. Copy it exactly.
- Apple wants the trial as a product without a price and with a name like
  `14-day Trial` ([guideline 3.1.1](https://developer.apple.com/app-store/review/guidelines/#3.1.1)).
- **Family Sharing** gives a purchase to up to five other members of a family.
  It can be turned on for each product, and never off again.
- Use the names and descriptions in [the listing](../appstore/listing.json).
  For each product capture the signed build showing its purchase button.
  The upgrade needs a tester who already owns Pro. The prices in the
  [local rehearsal](../screenshots/p1-desktop/README.md#arcforge-purchases-on-macos-27)
  are examples. Keep those images out of the store submission.
- The first purchases are reviewed together with the first version of the app
  ([Apple](https://developer.apple.com/help/app-store-connect/manage-submissions-to-app-review/submit-an-in-app-purchase)).

### 12. An account for trying a purchase

A test account buys without money. Open **Users and Access**, **Sandbox**, and
click **+**. Use an email address that has never been an Apple account, for
example a new address of the company, or your address with `+arcforge` before the
`@`. Keep its password in the password manager.

### 13. Decide

Nobody else decides these. Write the answers down before the first upload.

| Question | Where | What to know |
| --- | --- | --- |
| Prices of Pro, Ultimate and the upgrade, and the country they start from | Each product, **Price Schedule** | Apple makes the prices of the other countries from the first one |
| Days of the trial | The name of the trial | |
| Countries | **Pricing and Availability** | The next point can be a reason to leave France out at first |
| Encryption | **App Information**, **App Encryption Documentation** | ArcForge has its own AES for ZIP, 7z and RAR. [Apple's table](https://developer.apple.com/help/app-store-connect/reference/app-information/export-compliance-documentation-for-encryption/) asks for a French declaration for such an app if it is sold in France, and for an American classification (CCATS) if it has ciphers that no standards body accepted. ArcForge reads two such old ciphers, in RAR archives from before 2002 and in old ZIP archives. Ask a lawyer who knows export rules. The facts are in the [inventory](../appstore/audit.md#encryption-inventory). |
| License for customers | **App Information**, **License Agreement** | Without an own text Apple's standard license applies |
| Release | The version page, **App Store Version Release** | We propose **Manually release this version**, so nothing goes public without you |
| Contact for the reviewer | The version page, **App Review Information** | Name, phone and email. Only Apple sees them |

### 14. Support and privacy

Both records use the [same public pages](../appstore/README.md#support-and-privacy-links).
Enter the [support URL](https://github.com/stokaro/arcforge/blob/main/appstore/support.md)
and [privacy policy URL](https://github.com/stokaro/arcforge/blob/main/appstore/privacy-policy.md)
in App Store Connect. Check both without signing in. The support address is
[ask@stokaro.com](mailto:ask@stokaro.com). Before review, verify the policy
against the signed release, approve it and replace the draft notice with
its effective date. Release ArcForge first so the link in ArcForge Unpacker
can open the public product page.

### 15. Upload

1. Set the variable `MAS_SUBMISSION_ENABLED` of the environment to `true`. It is
   a second lock: new secrets alone upload nothing.
2. **Actions**, **Mac App Store upload**, **Run workflow**, branch `main`. Enter
   the version, such as `1.0.0`, and a build number that was never used before.
3. Start with the step **sign and check only**, then **also ask Apple to
   validate**, and at last **also upload**.
4. Apple works on an uploaded build for some minutes and sends an email.

### 16. Try, submit, release

These are clicks in App Store Connect. No workflow makes them.

1. **TestFlight**: choose the build, answer the question about encryption, and
   add yourself as a tester. Install the app TestFlight on a Mac and try
   ArcForge. We give you a list of what to look at.
2. The version page: paste the texts, upload the screenshots and choose the
   build. **App Privacy**: answer the questions. **App Information**: age rating
   and content rights. The proposed answers are in
   [the submission materials](../appstore/README.md).
3. **Add for Review**, then **Submit for Review**, with the purchases of step 11.
4. After the approval, **Release This Version**.

### Later: ArcForge Unpacker

ArcForge is free to download as well, so Apple may take ArcForge Unpacker for a
second version of the same app ([guideline 4.3](https://developer.apple.com/app-store/review/guidelines/#4.3)).
It is therefore submitted only after ArcForge is released, and a refusal delays
nothing. Contracts, certificates and the key for uploads are the same. What it
needs of its own:

1. Step 4 with `ArcForge Unpacker` and `com.stokaro.arcforge.unpacker`.
2. Open the existing **ArcForge Unpacker** record with this bundle ID and its own SKU.
3. Step 7 with this App ID and the name `ArcForge Unpacker Mac App Store`. The
   profile goes into the secret `MAS_FREE_PROVISIONING_PROFILE`.
4. After ArcForge is available, check that the link in the packaged Unpacker
   opens ArcForge in the Mac App Store. The Apple ID of ArcForge is `6844269021`.
   Confirm that the separate Unpacker record uses the name **ArcForge Unpacker**
   before submission.
5. Step 10 with `free`, and steps 13 to 16 with `free` in the workflow. It sells
   nothing and has no encryption, so steps 11 and 12 fall away.

## Prepared GitHub configuration

The repository's [mac-app-store environment](https://github.com/stokaro/arcforge/settings/environments/29918933940/edit)
was created with access limited to the `main` branch. Preparation for both store
products uses nine secret slots, initially filled with explicitly invalid
placeholders. Replacing a placeholder does not build, submit or publish an
application. The seven certificate/API inputs are shared; each product has its
own provisioning profile.

| Environment secret | Required value |
| --- | --- |
| `MAS_APP_CERT_P12` | Base64 of a PKCS#12 export containing the Apple Distribution / Mac App Distribution certificate and its private key |
| `MAS_APP_CERT_PASSWORD` | Password used when exporting that PKCS#12 identity |
| `MAS_INSTALLER_CERT_P12` | Base64 of the Mac Installer Distribution identity, including its private key |
| `MAS_INSTALLER_CERT_PASSWORD` | Password for the installer PKCS#12 identity |
| `MAS_PROVISIONING_PROFILE` | Base64 of the Mac App Store Connect distribution profile for paid ArcForge, explicit App ID `com.stokaro.arcforge`, and the application certificate above |
| `MAS_FREE_PROVISIONING_PROFILE` | Base64 of the Mac App Store Connect distribution profile for ArcForge Unpacker, explicit App ID `com.stokaro.arcforge.unpacker`, and the same application certificate |
| `ASC_API_KEY` | Original raw PKCS#8 `.p8` text of an App Store Connect team API key |
| `ASC_API_KEY_ID` | ID of that API key |
| `ASC_API_ISSUER_ID` | Team API issuer UUID |

Non-secret environment configuration:

| Variable | Value | Purpose |
| --- | --- | --- |
| `MAS_BUNDLE_ID` | `com.stokaro.arcforge` | Paid ArcForge identity |
| `MAS_FREE_BUNDLE_ID` | `com.stokaro.arcforge.unpacker` | ArcForge Unpacker identity |
| `MAS_TEAM_ID` | `G663WAP3L2` | V-Media's Apple team |
| `MAS_SUBMISSION_ENABLED` | `false` | The upload step of [Mac App Store upload](#the-upload-workflow) refuses to run unless it is `true` |

The existing organization `APPLE_*` secrets belong to the Developer ID channel.
The new environment does not overwrite or implicitly substitute them. The
PKCS#12 password is the export password, not the Apple account password. API
keys and private signing keys belong in the GitHub secret editor, never in an
issue, source file or screenshot.

A team key applies to all apps of the account, and its role says what it may do.
The role Developer is enough to
[upload builds](https://developer.apple.com/help/app-store-connect/manage-builds/upload-builds).
Do not select Admin merely to simplify setup.

## Run credential preflight

Open **Actions → Mac App Store
credential preflight → Run workflow**, select `main`, choose `paid` or `free`,
and run it. The default is `paid`. The job uses the `mac-app-store` environment
and writes a summary for the selected edition listing any missing, placeholder
or locally invalid inputs by name.

| Edition | Bundle variable | Profile secret |
| --- | --- | --- |
| `paid` | `MAS_BUNDLE_ID` | `MAS_PROVISIONING_PROFILE` |
| `free` | `MAS_FREE_BUNDLE_ID` | `MAS_FREE_PROVISIONING_PROFILE` |

Only the selected edition's bundle variable and profile are required, together
with the seven shared certificate/API secrets and `MAS_TEAM_ID`. Missing or
placeholder values for the other edition do not block the check. Each profile
must match its exact App ID; a profile for the other edition is rejected even
when the team and signing certificate match. This selection only chooses which
credentials to check; it does not build an edition or implement its feature
restrictions.

The [validator](../scripts/check_mas_readiness.py) checks file formats,
PKCS#12 private-key/certificate matching, distribution identity labels, dates,
team/app/profile selection, profile membership of the app certificate, and the
EC P-256 API key format. Credential payloads go through subprocess pipes and
are excluded from logs, arguments and output files. The exported identity
password is passed only to its validation process. Both profile secrets are
removed from the environment of every child process; the selected profile is
passed only through the CMS decoder's standard input.

Passing means these local checks succeeded. It does **not** prove Apple's
certificate trust/revocation state, API permissions, agreements, a working
sandboxed app, successful upload or review approval. No application is built,
signed or uploaded by this workflow, whatever `MAS_SUBMISSION_ENABLED` says.

With the required values already present in the local process environment on
macOS, the equivalent commands are:

```sh
python3 -B scripts/check_mas_readiness.py --edition paid
python3 -B scripts/check_mas_readiness.py --edition free
```

Omitting `--edition` preserves the paid-product default. Do not put secret
values into command arguments or shell history.

The workflow also runs its credential-free tests on Linux and macOS for relevant
pull requests and main-branch changes. Run those tests locally with:

```sh
python3 -B -m unittest discover -s scripts -p test_check_mas_readiness.py -v
```

Native CMS/profile verification and Apple service access need the real signing
assets. The tests use generated test identities and a synthetic profile at that
boundary; they are not evidence of a valid Apple account.

## The upload workflow

[Mac App Store upload](../.github/workflows/mac-app-store-upload.yml) is started
by hand on `main`. It builds both architectures of the chosen edition from the
source without a cache, joins them, and checks the bundle. None of these jobs
has a secret. One job uses the `mac-app-store` environment. It does this in
order, and each step stops the ones after it:

1. The preflight checks all nine secrets of the edition. A missing one or a
   placeholder ends the job before anything is signed.
2. [mas_package.py](../scripts/mas_package.py) `sign` puts both identities into a
   keychain in a private folder. `cargo xtask package-store-installer` sets the
   version and the build number, embeds the profile, signs the extension and then
   the app, and makes the signed installer. The keychain, the keys and the
   profile are removed when this ends, also after an error or a canceled job,
   and the search list is as before.
3. The finished package is read again as Apple would: both signatures and their
   certificates, the profile, the exact [entitlements](../release/app-store/distribution),
   versions, both architectures, the minimum macOS, icons, document types, no
   other code, no installer scripts, no quarantine attribute, and
   [public API only](../scripts/check_mas_public_api.py). The last one finds
   known names of private and network functions early. That the app has no
   network comes from the entitlements, which have no permission for it.
4. `validate` and `upload` run Apple's `altool` with the API key, if they were
   chosen. An upload also needs `MAS_SUBMISSION_ENABLED` to be `true`. The bytes
   must be the ones that step 3 checked.

The job keeps a record with the source commit, the checksum of the universal
bundle, the checksums of the code of each architecture and the checksum of the
package. It does not keep the package: the repository is public, and the package
goes to App Store Connect only.

An upload is not a release. After it, App Store Connect processes the build.
TestFlight, the submission for review and the release are separate decisions
there, and no workflow makes them.

| What went wrong | What the workflow says |
| --- | --- |
| A secret is missing or a placeholder | Its name. Nothing was signed |
| A certificate of the wrong kind, a wrong team, a wrong password | The name of the secret and what to use |
| A profile that ended, or one of another app, team or certificate | The same |
| The build number was used before | To start again with a higher build number |
| The version is finished in App Store Connect | To start again with a higher version |
| There is no app record, or the key may not upload | Which of them, and where to repair it |

The sentences of App Store Connect always follow in Apple's own words.

The extension has no profile. Apple asks for one only if nested code has an
entitlement that a profile must allow
([Apple](https://developer.apple.com/forums/thread/733942)). The sandbox and an
App Group with the team's prefix are not among those
([App Groups](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.security.application-groups)).

The [development candidates](../.github/workflows/mac-app-store-candidate.yml)
rehearse this path on every relevant pull request, with certificates and a
profile that [rehearse_mas_package.py](../scripts/rehearse_mas_package.py) makes
for one run. It signs and checks both real universal bundles and tries eleven
wrong inputs. No Mac trusts those certificates, and the rehearsal does not
change that: judged as a package for Apple, its result has to fail for this
reason only. Entitlements, profile, versions, architectures, seal and the order
of signing have to be right.

Only the first run with the real certificates shows the rest:

- the signature of the installer package, because `productbuild` takes no
  untrusted certificate
- the team in the signature of the application, and the chain up to Apple
- that the certificates are not revoked, and that the key may upload
- what App Store Connect says about the build

Start that run with the step `validate`. It sends nothing for review.

## Rehearse the Installer package locally

On macOS, build and verify both slices of the selected variant from a clean
checkout. Leave both thin ZIPs next to the universal ZIP as described in the
[development packaging instructions](release.md#universal-app-store-development-candidates).

```sh
cargo xtask package-store-installer-dev --variant app-store \
  --store-version 1.4.0 --store-build 23.1 --report /path/to/new-report
```

Use `unpacker-free` for the separate free product. The command checks the exact
input commit and both architecture slices. It replaces the version and build in
a temporary copy of the app, including the paid Quick Look extension, and
renews their ad hoc signatures. It builds an unsigned Installer package for
`/Applications` and expands it for verification. The report binds the exact
input ZIP and executable slices to the installer digest and records the
bundle ID, macOS minimum, version, and build. The PR workflow uploads this
report as development evidence.

Use three decimal components for the Store version and up to three for the
build number. The developer rehearsal uses sample numbers. Before an actual
upload, choose a build number higher than the last uploaded build for that app.
The [Apple packaging guide](https://developer.apple.com/documentation/xcode/packaging-mac-software-for-distribution)
and [build version reference](https://developer.apple.com/documentation/bundleresources/information-property-list/cfbundleversion)
cover distribution signing and the App Store build numbering requirements.

The rehearsal only runs the local packaging and verification tools. The
installer is unsigned and has no distribution profile. It is not a candidate
for App Store Connect or TestFlight.

### Native verification on Intel

In **Mac App Store development candidates**, enable **Replay both universal
development packages on native Intel macOS** to run native verification after
packaging. The [Intel macOS 15 runner](https://docs.github.com/en/actions/reference/runners/github-hosted-runners#standard-github-hosted-runners-for-public-repositories)
checks the universal ZIP checksum, source commit, bundle identity, both
Mach-O slices, and App Sandbox before launching either application.

The paid application runs Finder drops, folder synchronization, Open Recent,
extraction through the system folder panel, and Finder Quick Look. Open Recent
covers an unreadable bookmark, Cancel, a fresh grant after Allow, and a
different file at the old path. The paid application also
[recovers an edited ZIP](../screenshots/mac-app-store-access/README.md#recover-after-a-refused-save)
after a refused Save, a canceled recovery, and a second launch. Unpacker
runs its native ZIP and TAR.GZ browsing and extraction and refusal checks.
Both editions [open nested archives](../screenshots/mac-app-store-access/README.md#preview-and-navigate-nested-archives)
and show a text preview. Unpacker also checks that it can extract a
nested encrypted ZIP as a file even though it cannot open that ZIP.
Each job records the package and observer commits, the running architecture,
and the macOS version alongside the replay report. These results cover the
ad hoc development packages. Record final signing and TestFlight results
separately.

The [Intel development replay](https://github.com/stokaro/arcforge/actions/runs/49643917023)
ran on macOS 15.8.3 (24H241) `x86_64` with both universal packages from
`e78f77dca328` and observer `1983ae3b6bb8`. All six jobs passed. The
[Unpacker report](https://github.com/stokaro/arcforge/actions/runs/49643917023/artifacts/16929328154)
records all four ZIP files and only the selected `Route.txt` from TAR.GZ in
both appearances. The 11 fixture archives retained their bytes. The
[Quick Look report](https://github.com/stokaro/arcforge/actions/runs/49643917023/artifacts/16928931434)
verifies the preview and its closing. Launch Services still listed the test
bundle at the end of the unregistration wait. Store installation, update,
and removal remain a separate check.

## Store edition rules

These hold for every store product and none of them applies to the direct
edition.

- The Quick Look extension carries App Sandbox and read-only access to
  user-selected files only, with no temporary exception. The direct
  edition's `com.apple.security.temporary-exception.sbpl` entitlement,
  `(allow lsopen)`, is not a documented entitlement, and App Review asks for
  a justification of every temporary exception, so the store extension
  shows no Open in ArcForge button, and its verification must fail on any
  temporary exception. The
  [Quick Look decision](decisions/native-preview-hosts.md#open-in-arcforge)
  records why the direct edition has it.

## References

- [Apple certificates](https://developer.apple.com/help/account/certificates/certificates-overview/)
- [App Store Connect provisioning profile](https://developer.apple.com/help/account/provisioning-profiles/create-an-app-store-provisioning-profile/)
- [App Store Connect API keys](https://developer.apple.com/documentation/appstoreconnectapi/creating-api-keys-for-app-store-connect-api)
- [Uploading builds](https://developer.apple.com/help/app-store-connect/manage-builds/upload-builds)
