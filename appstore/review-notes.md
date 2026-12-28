# App Review notes draft

Use the notes below only after the walkthrough passes on the exact submitted
Mac App Store build. Remove the preparation checklist and replace the bracketed
fields before pasting into App Store Connect. Keep the final Notes field within
Apple's 4,000-byte limit. Enter name, email and phone in Apple's private reviewer
contact fields, not in this repository.

## Notes to paste after verification

ArcForge is a desktop archive manager. It shows what is inside an archive,
extracts files, and creates and changes archives. The bundle ID is
com.stokaro.arcforge.

Version and build: [STORE VERSION / BUILD]
Tested on: [VERIFIED MACOS VERSIONS AND ARCHITECTURES]

There is no account and no sign-in in the app. It makes no network connection of
its own and has no permission for one. macOS handles the purchases with StoreKit.
Links in the Help menu open in the browser.

LEVELS AND PURCHASES
The app is free to download and opens and creates ZIP and TAR archives without a
purchase. Pro and Ultimate are bought once. All of it is in one window: ArcForge >
ArcForge Pro and Ultimate. It has the 14-day trial (a non-consumable at no price), Pro,
Ultimate, the upgrade that only owners of Pro see, and Restore Purchases. When
somebody opens a file of a higher level, the app names the level and offers this
window. It never opens by itself.

Please start the trial first. Steps 3, 4 and 7 below need it.

FILES AND FOLDERS
The sandboxed app has the files that the user selects. When an operation needs a
folder, it shows an open panel at that folder with one sentence that says why.
Cancel changes nothing. The entitlement files.user-selected.executable is there
because archives can contain scripts, and the user can approve that an extracted
script stays executable.

WALKTHROUGH
1. Open the supplied Design Assets.zip. Expand Documents, select Guide.txt and
   press Space. The preview starts with "ArcForge workspace guide". Press Escape.
2. Choose File > New Archive. Click Add Files and add the supplied Overview.txt
   and Palette.txt. The list at the left shows what is chosen on each page. On
   the page Save, choose a folder and the name Design Brief. Click Create.
3. Rename Overview.txt to Exhibition Notes.txt. Undo and Redo work. Choose
   File > Save As and save a copy named Design Brief Revised.zip.
4. In the copy, right-click Exhibition Notes.txt, choose Extract Selected, and
   choose an empty folder. It then contains this one file.
5. Choose Archive > Test Archive. Both entries are intact. The first ZIP still
   lists Overview.txt.
6. In the Finder, select a ZIP and press Space. The preview comes from the Quick
   Look extension of ArcForge. System Settings can turn it off.
7. In New Archive, choose RAR or 7z on the page Purpose
   and set a password on the page Protection. Opening the archive asks for it.

ArcForge reads and writes RAR, 7z and other formats with open source code that is
part of the app. It has no connection to the makers of other archive programs.

Help > Report an Issue opens a form on github.com with the app version, the
edition, the macOS version and the processor type in the address. Nothing is sent
until the user submits it. Help > Copy Diagnostics only copies text.

## Candidate checklist, not part of the reviewer notes

- [ ] Record the uploaded build, source commit and artifact checksum.
- [ ] Repeat steps 1–7 after installing through TestFlight; launch from Finder,
  not only a development shell.
- [ ] Verify RAR creation, encryption and opening before retaining step 7.
- [ ] With the TestFlight build and separate sandbox accounts, start the trial,
  buy Ultimate directly, buy Pro and its upgrade, and use Restore Purchases
  on a second Mac. Check the displayed prices against the chosen storefront.
- [ ] Cancel before confirming a purchase and verify that the level stays the
  same. Decline an Ask to Buy upgrade and verify Pro remains available
  after relaunch with no waiting message. Approve a separate request from
  another device and verify Ultimate becomes available while the window
  is open. Refund the upgrade and Pro separately. Check that the open
  archive remains unchanged.
- [ ] For each product enabled for Family Sharing, verify access on the family
  member's Mac and its removal after revocation. Record products with sharing
  off separately. Keep account identifiers out of reports.
- [ ] Verify offline startup on a fresh installation and after a purchase.
  Reconnect and use Try Again. Check the prices and the owned level.
- [ ] Remove or fill every sentence in square brackets.
- [ ] Verify folder reauthorization and retained access after relaunch.
- [ ] Verify extraction beside the source, multipart RAR and split ZIP access;
  document any extra directory-selection step.
- [ ] Verify Save replacement, cancellation, external previews and temporary-copy
  cleanup within the sandbox; remove unverified claims from the listing.
- [ ] Check the actual store-flavor menus for direct-edition-only actions.
- [ ] Complete export-compliance answers for this build.
- [ ] Confirm Help links, support page and privacy policy are reachable.

Source: [App Review information](https://developer.apple.com/help/app-store-connect/reference/app-information/platform-version-information/).
