# App Review notes draft

Use the notes below only after the walkthrough passes on the exact submitted
Mac App Store build. Remove the preparation checklist and replace the bracketed
fields before pasting into App Store Connect. Keep the final Notes field within
Apple's 4,000-byte limit. Enter name, email and phone in Apple's private reviewer
contact fields, not in this repository.

## Notes to paste after verification

ArcForge is a desktop archive manager for browsing, creating and extracting
archives. The submitted macOS application has bundle identifier
com.stokaro.arcforge.

Version/build: [STORE VERSION / BUILD]
Tested macOS versions and architectures: [VERIFIED MATRIX]

No separate ArcForge account is required. Files are selected through the macOS
Open and Save panels. When an operation needs access to a folder, select that
folder in the system panel. Selecting one archive does not grant access to all
other files beside it.

1. Open the supplied Design Assets.zip. Expand Documents, select Guide.txt and
   press Space. Check that the preview starts with “ArcForge workspace guide”.
   Press Escape to return to the archive.
2. Choose File > New Archive. Add the supplied Overview.txt and Palette.txt.
   Review the two inputs and use the macOS Save panel to save Design Brief.zip.
3. Rename Overview.txt to Exhibition Notes.txt. Undo restores Overview.txt.
   Redo restores Exhibition Notes.txt. Choose Save As to save a separate copy
   named Design Brief Revised.zip.
4. In the revised ZIP, extract only Exhibition Notes.txt to a new folder.
   Check that the folder contains one file with the same text as Overview.txt.
5. Run Test Archive on Design Brief Revised.zip. Both entries should pass.
   Reopen Design Brief.zip. The original still lists Overview.txt and Palette.txt.
6. For password handling, choose File > New Archive with these sample inputs,
   pick ZIP, 7z or RAR, choose Encrypt Files…, set a test password and reopen
   the archive. The password prompt is native to macOS. Password remembering is
   optional. [Retain this step only if verified in this candidate.]

The Mac App Store edition receives application updates through the App Store.
It does not install command-line links or tools outside its application bundle.
Any additional store-edition limitations for this version: [EXACT VERIFIED LIST,
OR NONE].

Help > Copy Diagnostics copies diagnostic information to the clipboard. It does
not submit a report. Help > Report an Issue opens the project's GitHub issue form
in the browser, prefilled with application version, operating system and CPU
architecture; the user decides whether to submit it.

## Candidate checklist, not part of the reviewer notes

- [ ] Record the uploaded build, source commit and artifact checksum.
- [ ] Repeat steps 1–5 after installing through TestFlight; launch from Finder,
  not only a development shell.
- [ ] Verify RAR creation/encryption/opening before retaining step 6.
- [ ] Verify folder reauthorization and retained access after relaunch.
- [ ] Verify extraction beside the source, multipart RAR and split ZIP access;
  document any extra directory-selection step.
- [ ] Verify Save replacement, cancellation, external previews and temporary-copy
  cleanup within the sandbox; remove unverified claims from the listing.
- [ ] Check the actual store-flavor menus for direct-edition-only actions.
- [ ] Complete export-compliance answers for this build.
- [ ] Confirm Help links, support page and privacy policy are reachable.

Source: [App Review information](https://developer.apple.com/help/app-store-connect/reference/app-information/platform-version-information/).
