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

Suggested review:

1. In Finder, create a folder containing a short text file and a second file in a
   subfolder. Compress that folder using Finder to obtain a sample ZIP.
2. Open the ZIP in ArcForge using File > Open. Expand its folders, use the search
   field, select the text file and inspect its contents and properties.
3. Extract the selected file to a directory chosen in the system folder panel.
   Then extract the complete ZIP to a new destination. The input archive is kept.
4. Use File > New Archive, add the sample files, review the inputs and select a
   ZIP destination using the Save panel. Reopen the result and test the archive.
5. Rename a file inside the ZIP, use Undo and Redo, and Save As to a separate ZIP.
   Reopen the saved copy to verify the change.
6. For RAR password handling, create a RAR from these sample inputs, set a test
   password and reopen it. The password prompt is native to macOS. Password
   remembering is optional. [Retain this step only if verified in this candidate.]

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
