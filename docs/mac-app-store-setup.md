# Mac App Store setup

Tracking: [publication checklist #571](https://github.com/stokaro/arcforge/issues/571).
The [distribution decision](decisions/macos-distribution.md) keeps store-only
restrictions out of the other builds.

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
| `MAS_FREE_PROVISIONING_PROFILE` | Base64 of the Mac App Store Connect distribution profile for ArcForge Unpacker Free, explicit App ID `com.stokaro.arcforge.unpacker`, and the same application certificate |
| `ASC_API_KEY` | Original raw PKCS#8 `.p8` text of an App Store Connect team API key |
| `ASC_API_KEY_ID` | ID of that API key |
| `ASC_API_ISSUER_ID` | Team API issuer UUID |

Non-secret environment configuration:

| Variable | Value | Purpose |
| --- | --- | --- |
| `MAS_BUNDLE_ID` | `com.stokaro.arcforge` | Paid ArcForge identity |
| `MAS_FREE_BUNDLE_ID` | `com.stokaro.arcforge.unpacker` | ArcForge Unpacker Free identity |
| `MAS_TEAM_ID` | `G663WAP3L2` | V-Media's Apple team |
| `MAS_SUBMISSION_ENABLED` | `false` | Reserved for the future upload/submission workflow; unused by the current read-only preflight |

The existing organization `APPLE_*` secrets belong to the Developer ID channel.
The new environment does not overwrite or implicitly substitute them. The
PKCS#12 password is the export password, not the Apple account password. API
keys and private signing keys belong in the GitHub secret editor, never in an
issue, source file or screenshot.

An App Store Connect team key must have enough permission for the chosen upload
operation. Do not select Admin merely to simplify setup; team keys have
account-wide app scope, while their role controls the permitted actions.
The actual account and key permissions still need verification against Apple.

## Run credential preflight

After merging the preparation workflow, open **Actions → Mac App Store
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
signed or uploaded by this workflow. The `MAS_SUBMISSION_ENABLED` variable
cannot turn it into an uploader.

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
after a refused Save, a canceled recovery, and a second launch. Unpacker Free
runs its native ZIP and TAR.GZ browsing and extraction and refusal checks.
Both editions [open nested archives](../screenshots/mac-app-store-access/README.md#preview-and-navigate-nested-archives)
and show a text preview. Unpacker Free also checks that it can extract a
nested encrypted ZIP as a file even though it cannot open that ZIP.
Each job records the package and observer commits, the running architecture,
and the macOS version alongside the replay report. These results cover the
ad hoc development packages. Record final signing and TestFlight results
separately.

The [Intel development replay](https://github.com/stokaro/arcforge/actions/runs/49643917023)
ran on macOS 15.8.3 (24H241) `x86_64` with both universal packages from
`e78f77dca328` and observer `1983ae3b6bb8`. All six jobs passed. The
[Unpacker Free report](https://github.com/stokaro/arcforge/actions/runs/49643917023/artifacts/16929328154)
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

## Owner's remaining inputs

[#640](https://github.com/stokaro/arcforge/issues/640) holds the account checklist:
current Paid Apps Agreement, bank/tax information, applicable EU trader details,
Small Business Program enrollment if eligible, real signing assets, pricing,
territories and final review/release decisions. Account status is not inferred
from membership payment or the existence of these placeholders.

The engineering tasks in #633–#639 remain implementation work, not chores for
the owner. [Store copy, support/privacy drafts and screenshot scenes](../appstore/README.md)
are ready for review against the final candidate. The drafts deliberately leave
unknown account values, price, compliance answers and live website URLs unset.

## References

- [Apple certificates](https://developer.apple.com/help/account/certificates/certificates-overview/)
- [App Store Connect provisioning profile](https://developer.apple.com/help/account/provisioning-profiles/create-an-app-store-provisioning-profile/)
- [App Store Connect API keys](https://developer.apple.com/documentation/appstoreconnectapi/creating-api-keys-for-app-store-connect-api)
- [Uploading builds](https://developer.apple.com/help/app-store-connect/manage-builds/upload-builds)
