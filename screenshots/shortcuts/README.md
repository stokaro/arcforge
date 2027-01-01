# Shortcuts actions

[Issue #73](https://github.com/stokaro/arcforge/issues/73) adds Create Archive, Extract Archive and Test Archive to Shortcuts on the Mac, in an App Intents extension that runs ArcForge's core ([decision](../../docs/decisions/shortcuts.md), [user guide](../../docs/install-macos.md#shortcuts)).

The free ARM64 `ArcForge.app` from `cargo xtask package --target aarch64-apple-darwin --variant free --release` at `29324f05c`, built with Xcode 27.2 (27B52), ran from /Applications in disposable Tart VMs. The ZIP's SHA-256 is `4e074f0439b85d7e196301fc239a18be5050dd2e7c5c23a09126a7a0a61db798`; `cargo xtask verify-package` passed for it (281 packaged conformance cases). The app is ad hoc signed, as the free download is. The frames are unedited 1920 × 1080 desktop PNGs at 1×, light appearance, with the native menu bar and windows. The two notices at the top right are macOS's own.

The test files were made in `~/Documents` of each VM: `in/Photos` (a 1.6 MB text file, a 3 MB random file, a Markdown file and an empty folder), `in/big/blob.bin` (1.5 GB of random data), `in/enc.zip` (made with `zip -P`), and `in/damaged.zip`, a ZIP from the CLI with four bytes of `Photos/a.txt` inverted. Archives go to `out`, extractions to `ex`.

## I20–I22 on macOS 27

The [Free ARM64 package](https://github.com/stokaro/arcforge/actions/runs/52597688935/job/162758702966)
from clean merge `b28c58ac06b5f9a2dfc091ad50d056ad3bf1c2e3` ran on
macOS 27.3 (26C62). The [disposable VM replay](../../docs/development.md#shortcuts-actions-in-a-test-vm)
passed all 21 cases and six CLI comparisons. The app stayed closed.

- Create returned a ZIP to Test. Extract with Keep Both returned a
  folder to Create, which produced Report.zip for Test. A protected
  input stopped before the next action. Repeating an extraction with
  an existing target left its bytes unchanged.
- Test and the CLI agreed on the damaged member. With partial extraction
  enabled the CLI skipped only that member. Interrupting Create and
  Extract reached the extension and stopped both workers. The output
  folders stayed unchanged, including hidden files.
- The long ZIP job ran for 202.76 seconds. All three 1,500 MiB members
  matched their source bytes. The shorter ZIP and TAR.GZ archives were
  byte-identical to the CLI outputs. The extension's extracted files
  retained their quarantine attribute.

This run covers the development package through `shortcuts run`.
The editor screenshots below belong to the earlier builds.

## macOS 26

macOS 26.6.2 (25G83).

| Scene | Observed behavior |
| --- | --- |
| [ArcForge's actions](macos-26-arm64/01-arcforge-actions.png) | Apps → ArcForge in the Shortcuts editor lists Create Archive, Extract Archive and Test Archive under Archives. The shortcut is the first example below; Shortcuts added the Stop and Output step during the command-line runs. |
| [Format menu](macos-26-arm64/02-format-menu.png) | The free edition offers ZIP and the TAR formats it writes, under the names of ArcForge's menus. The list comes from the library. |
| [Existing archive](macos-26-arm64/03-existing-archive.png) | `out/Photos.zip` existed and Keep Both was off: the action stopped with the name and folder, and wrote nothing. |
| [Make and check](macos-26-arm64/04-make-and-check.png) | After removing `Photos.zip`, the same shortcut made it and Test Archive reported "“Photos.zip” is intact: 6 entries checked." The expanded action shows Level, Archive Name, Preset and Keep Both. |
| [Extract into a folder](macos-26-arm64/05-extract-into-folder.png) | Extract Archive with `ex` as the folder returned the new folder, `Photos-extracted`. |
| [Encrypted archive](macos-26-arm64/06-encrypted-archive.png) | Extract Archive on `enc.zip` stopped with the password message and showed no other prompt. |
| [Damaged archive, Keep Partial Result](macos-26-arm64/07-damaged-archive-partial.png) | The extraction failed on `Photos/a.txt`, kept `damaged-extracted` with only complete items, and named the five items that are missing. |

## macOS 15

macOS 15.7.7 (24G720), the same package.

| Scene | Frame |
| --- | --- |
| ArcForge's actions and the make-and-check result | [01-arcforge-actions-make-and-check.png](macos-15-arm64/01-arcforge-actions-make-and-check.png) |
| Format menu | [02-format-menu.png](macos-15-arm64/02-format-menu.png) |
| Existing archive | [03-existing-archive.png](macos-15-arm64/03-existing-archive.png) |

## Runs from the `shortcuts` command

These are historical results. The [current VM check](../../docs/development.md#shortcuts-actions-in-a-test-vm)
also passes the extracted folder to another action, verifies a large
ZIP in Free and expects the CLI to skip only the damaged entry (exit
11). The table retains the messages from the packages pictured here.

Every shortcut below also ran with `shortcuts run NAME` over SSH, with ArcForge not running, on both systems. The results were the same on macOS 15 and 26; the messages are quoted from macOS 26.

`scripts/check_shortcuts_vm.py` reproduces this table, the comparison with the CLI and the install and removal checks below in fresh macOS 15 and 26 VMs; see [Shortcuts actions in a test VM](../../docs/development.md#shortcuts-actions-in-a-test-vm). The results below are from the runs for #73 on 2026-12-18; where the check's runs on 2026-12-19 differed, the text says so. The check also runs a Create Archive action with Format left empty on its first run. On macOS 26 that action waited without asking for any access until it was stopped, until Format got an empty default ([decision](../../docs/decisions/shortcuts.md#actions)).

| Shortcut | Result |
| --- | --- |
| Create Archive (ZIP) of `in/Photos` into `out`, then Test Archive | Exit 0, "“Photos.zip” is intact: 6 entries checked." |
| The same with Format `tar.gz` | Exit 0, "“Photos.tar.gz” is intact: 6 entries checked." |
| Extract Archive of `out/Photos.zip` into `ex` | Exit 0, `ex/Photos-extracted` |
| The same with Keep Both, then once more without it | `ex/Photos-extracted 2`; then exit 1, "“Photos-extracted” already exists in “/Users/admin/Documents/ex”. Nothing was written. Choose another name, or turn on Keep Both." |
| Create Archive with Keep Both, its result into Extract Archive | Exit 0, `out/Photos 2.zip` and `ex/Photos 2-extracted` |
| Test Archive of `damaged.zip`, Stop If Damaged on, then off | Exit 1, "Error: “damaged.zip” is damaged: 1 entry failed the check: Photos/a.txt."; with it off, the same text as the result and exit 0 |
| Extract Archive of `damaged.zip` | Exit 1, "… Nothing was kept; 5 items of the archive were not extracted." `ex` unchanged |
| The same with Keep Partial Result | Exit 1, the list of missing items; `damaged-extracted/Photos` kept without the half-written `a.txt` |
| Extract Archive and Test Archive of `enc.zip` | Exit 1, "“enc.zip” is protected with a password. The Shortcuts actions cannot ask for one or read saved passwords yet. Open it in ArcForge instead." |
| Format `7z` in the free edition | Exit 1, "This edition of ArcForge does not create 7z archives. Choose ZIP or TAR." Nothing written |
| A Preset in the free edition | Exit 1, "Presets are part of ArcForge's paid edition. …" Nothing written |
| Archive Name `../escape.zip` | Exit 1, "“../escape.zip” cannot be the name of the archive: …" Nothing written |
| ZIP level 9 of the 1.5 GB file, interrupted after 8 seconds | "Running was cancelled"; the extension logged "Shortcuts stopped waiting; the job is canceled"; no archive and no temporary file in `out` |
| Extraction of a 4.7 GB stored ZIP, interrupted 0.5 seconds after its hidden folder appeared | The extension logged the cancel within 2 seconds of the start of the extraction on both systems (1.9 to 2.3 seconds in the check's runs, of which 0.5 is the wait before the interrupt); no folder and no `.arcforge-shortcuts-*` left in `ex` |
| TAR, bzip2 of the 1.5 GB file | Completed after 197 seconds (macOS 26) and 194 seconds (macOS 15), past the 65-second limit that ends an extension without an activity (192 to 453 seconds in the check's runs, with the host's load) |

Shortcuts asks once per shortcut for access to a folder ("Allow … to access your “out” folder?") and, when a shortcut run from the `shortcuts` command ends with a file, whether it may output it. Both are Shortcuts' own prompts; the runs answered them with Always Allow through the Accessibility API. The `shortcuts` command writes a file result to its standard output.

The archives were compared with the CLI of the same package. `arcforge-cli create in/Photos --output cli.zip` and `--format tar.gz` gave byte-identical files to the actions' `Photos.zip` and `Photos.tar.gz` on each system (macOS 26: SHA-256 `4d815adf…` and `48eb11bc…`). `arcforge-cli extract` and the action extracted the same SHA-256 for every file, equal to the source files. The CLI reported the same damaged entry (`test` exit 10) and the same failure for `damaged.zip`; its `extract` keeps the incomplete `a.txt` (exit 4), while the action removes everything, or, with Keep Partial Result, only the incomplete file. Files the extension writes carry `com.apple.quarantine`, which macOS adds to files of sandboxed programs; the CLI's do not.

Install and removal: when the first package of this branch was installed on the fresh VMs, `pluginkit -m -p com.apple.appintents-extension` listed no ArcForge extension after the app was copied to /Applications, and listed `com.stokaro.arcforge.shortcuts(0.1.0)` at `/Applications/ArcForge.app/Contents/Extensions/ArcForgeShortcuts.appex` after ArcForge was opened once, on both systems. After removing the app, the list was empty and a shortcut stopped with "This action requires ArcForge to be installed."; copying the app back registered the extension again and the same shortcut ran. The check's runs on 2026-12-19 found both steps less regular. The message after the removal varied: "This action requires ArcForge to be installed." in most runs, "The operation couldn’t be completed. (WFActionErrorDomain error 16.)" in two runs on macOS 26, and "The shortcut could not be run because an action could not be found." on macOS 15 when the same shortcut ran again 10 and 30 seconds after the removal. After the app was copied back, `pluginkit` listed the extension at once, but Shortcuts did not always find the action. On macOS 15 it still reported it missing ("an action could not be found" or error 16) after 30 to 60 seconds in all four runs; on macOS 26 the shortcut ran without opening ArcForge in three of five runs, and in the other two Shortcuts still reported the action missing after 30 seconds. In the last run on each system, opening ArcForge once made the shortcut run. Replacing the app with development builds of a higher version re-registered the extension with that version, and existing shortcuts kept working. During runs only the extension process ran; the ArcForge app was not started.

## Example shortcuts

The examples are steps, not `.shortcut` files: signing a shortcut file (`shortcuts sign`) needs an Apple Account, which the VMs do not have, and Shortcuts imports only signed files. The test shortcuts were written into the VMs' Shortcuts database by a script and checked in the editor.

- **Make and check an archive.** Add Select File (or Get Selected Files in Finder), then Create Archive; set its Folder and Format. Add Test Archive; it takes the new archive. With Stop If Damaged on, a damaged archive stops the shortcut.
- **Extract into a chosen folder.** Add Select File, then Extract Archive, and set its Folder. The new folder is the action's result for the next action.

## Not covered

Presets and the 7z and RAR formats of the paid edition, and the actions in a team-signed build, were not run in Shortcuts; the library's tests cover the paid edition's choices. A shortcut run from Siri, a Finder Quick Action or the menu bar was not tried; these use the same runner as the `shortcuts` command. Windows and Linux have no Shortcuts.
