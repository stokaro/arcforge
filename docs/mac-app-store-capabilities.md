# What the Mac App Store variant can do

The `app-store` [build variant](decisions/build-variants.md) is the paid ArcForge
in the Mac App Store. It leaves out only what Apple's rules or the App Sandbox
forbid. This page compares it with the `full` variant, names the issue that
adapts each difference, and gives the reason for every omission and entitlement.

State of 11 December 2026 ([#633](https://github.com/stokaro/arcforge/issues/633)):
the package is sandboxed, and ArcForge does not yet ask macOS for access to
folders. That is [#634](https://github.com/stokaro/arcforge/issues/634). The
variant is not usable before it.

"Seen" in the tables means the packaged application did it on GitHub's Apple
silicon runners with macOS 15.8.3 and 26.7.3, signed ad hoc with the entitlements
below ([run](https://github.com/stokaro/arcforge/actions/runs/48803050899)).
"Test tool" means that a small program with the application's entitlements did
it, and not ArcForge. "Not tried" is an open question.

The full variant does everything in the tables. As a check, the same application
was signed again without the sandbox on macOS 15: it then saved in place and
under a new name, opened a path argument and became the default application.

## What is left out

| Capability | Reason | Instead |
| --- | --- | --- |
| Open in ArcForge in the Quick Look preview | An extension may open its application only with a temporary sandbox exception, and App Review asks for a justification of every one ([decision](decisions/native-preview-hosts.md#open-in-arcforge)) | Open the file in Finder |
| The CLI beside the application | The store delivers one application | The CLI is inside the application; see [the CLI](#the-command-line-tool) |

Nothing else is left out: no format, no encryption and no command of the window.
[#637](https://github.com/stokaro/arcforge/issues/637) reviews the encryption and
has not asked for an exclusion.

## Archives

The variant has the same code here. Only three places ask which variant they are
in: the text that packaging reads back, the edition in a problem report, and the
button of the Quick Look extension. No dependency asks it, and the executables
load the same system libraries as in the full variant.

| Capability | App Store | Adapted by |
| --- | --- | --- |
| Browse, preview, test, hash and extract every format in [formats](formats.md), encrypted ones included | Seen with ZIP. Packaging asks the CLI for its providers and compares them with the manifest, as for the full variant | None |
| Create, edit, encrypt, split, repair | Not tried. The operations are the same, and each writes a file, so the next table decides | #634 |
| Passwords remembered in the keychain | Test tool: adds, reads and deletes an item | [#635](https://github.com/stokaro/arcforge/issues/635), also for [items of another variant](#beside-another-variant) |

## Files

The sandbox grants the files and folders that the user names in a system panel,
by a drop or by opening them from Finder. A grant for a file does not cover its
folder.

| Operation | App Store now | Adapted by |
| --- | --- | --- |
| Open an archive in the Open panel, also while another one is open | Seen | None |
| Open from Finder, `open -a ArcForge file` | Seen | None |
| Extract into a folder chosen in the panel | Seen | None |
| Save in place | Refused. ArcForge writes the new archive beside the old one, and the folder is not granted. The archive stays as it was, and the edits stay staged | #634 |
| Save As, into the archive's folder or over another file there | Refused for the same reason, although the panel grants the new file | #634 |
| Extract beside the archive, which a preset can do | Refused | #634 |
| Open a volume set | The window asks for the missing volume, because it may not read the folder. A split ZIP of two files opened after the second was chosen too | #634 |
| Open a path from an argument | Refused. Paths typed in Open by Path are expected to be refused too, but were not tried | #634 |
| Files in the sidebar | Shows the folders of the container: links to the user's Desktop and Downloads, and an empty Documents. Opening them was not tried | #634 |
| Recent archives and folders in Files after a restart | Expected to be refused, because a grant ends with the process. Not tried | #634 |
| Update from Disk, recovery volumes, rebuilt volumes | Not tried. They read or write beside the archive | #634 |
| Move, rename or trash the archive file | Test tool: the Trash refuses a file without a grant | #634 |
| Drop an archive or files on the window | Not tried | #634 |
| Extracted programs keep their permission to run | Not tried. It may need `com.apple.security.files.user-selected.executable` | #634 |

## macOS integration

| Capability | App Store now | Adapted by |
| --- | --- | --- |
| Open an entry in its application, and Open With | Test tool: both open a file of the container | #635 |
| Watch the copy and stage its changes | Not tried. The copy is in the container, where the editor must be able to write | #635 |
| Show in Finder | Seen with the settings file | None |
| Quick Look preview of archives | macOS starts the extension, for example in the Open panel. Its pictures were not compared with the full variant's | #635 |
| Always Open with ArcForge | Seen on macOS 26, which asks the user. Refused on macOS 15 | #635: say on macOS 15 that Get Info in Finder sets it |
| Notifications, the Dock and recent documents | Not tried | #635 |
| Programs after an extraction or a save | Test tool: a program of macOS runs, inside the sandbox. A user's own program is not found, and [Apple says](https://developer.apple.com/documentation/security/accessing-files-from-the-macos-app-sandbox) that choosing it in a panel does not let an application run it | #635, for example with scripts in the folder macOS has for them, `~/Library/Application Scripts/com.stokaro.arcforge` |
| Trash the sources afterward | As for the Trash above | #634 |
| Midnight Commander integration | It runs the CLI from a terminal, which is refused | #635 |

## Settings and temporary files

The sandbox puts the home folder of the process into
`~/Library/Containers/com.stokaro.arcforge/Data`. ArcForge asks macOS for its
folders, so nothing had to change.

| What | Full | App Store |
| --- | --- | --- |
| Settings and presets | `~/Library/Application Support/ArcForge` | The same path in the container. Seen |
| Temporary copies and their recovery | `arcforge-{uid}` in the user's temporary folder | The same name in the container's `tmp` |
| `ARCFORGE_PORTABLE_HOME` | Any folder | Only one that ArcForge may write, such as a folder of the container |

## The command-line tool

The CLI is in `Contents/MacOS` as in the full variant, signed with the sandbox
and `com.apple.security.inherit`. Such a tool has the sandbox of the process that
starts it, and macOS stops it at once when that process has none. Both were seen:
a sandboxed parent runs `arcforge-cli version`, and a terminal gets a crash with
signal 5. So nobody can use it from a terminal or a script today. The application
does not start it either.

Apple requires a sandbox for every executable in a store application. A CLI with
its own sandbox, without `inherit`, also stopped at its start in the one way that
was tried. #635 decides whether the CLI stays and how it can be used. It is kept
until then because nothing forbids it.

## Entitlements

The files are in [`release/app-store`](../release/app-store). Signing uses them
as they are, and `verify-package --variant app-store` fails on one more or one
less.

| Executable | Entitlement | Reason |
| --- | --- | --- |
| All | `com.apple.security.app-sandbox` | The store requires it for every executable |
| Application | `com.apple.security.files.user-selected.read-write` | Open, change and create the files the user names |
| Extension | `com.apple.security.files.user-selected.read-only` | Read the file that Quick Look shows. The same as in the full variant |
| CLI | `com.apple.security.inherit` | Work with the files of the application that starts it. Apple allows no other sandbox entitlement beside these two |

There is no network entitlement, because ArcForge makes no connection; links open
in the browser. There is none for Downloads or other standard folders either: the
user names a folder once, and #634 keeps that permission. #634 adds an
entitlement here if its bookmarks or extracted programs need one.

## What the sandbox refused

The lines are from the system log of the run above, without the time. #634 starts
from this list. The refused call in the first three is an `open` of the folder.
macOS does not log every refusal: some repeated ones had no line, and `fs_usage`
showed the refused `open`.

| Operation | Log line |
| --- | --- |
| Save in place | `Sandbox: arcforge deny(1) file-read-data …/panel-save`, the archive's folder |
| Save As | `Sandbox: arcforge deny(1) file-read-data …/sandboxed-replace`, the folder of the new archive |
| Extract beside the archive | `Sandbox: arcforge deny(1) file-read-data …/panel-beside`, the archive's folder |
| Open a volume set | `Sandbox: arcforge deny(1) file-read-data …/volumes`, and the same line for `arcforge-quicklook` |
| Open a path from an argument | `Sandbox: arcforge deny(1) file-read-data …/path-argument-direct/sample.zip` |
| The CLI as a child of a sandboxed process, with a file that was not granted | `Sandbox: arcforge-cli deny(1) file-read-data …/cli-child/sample.zip` |
| Always Open with ArcForge, macOS 15 | No line. ArcForge shows "The default application was not changed: The file couldn’t be opened.", and the error below it is −54, `permErr` |
| Each start, macOS 15 | `Sandbox: arcforge deny(1) hid-control`, and for `arcforge-quicklook`. No effect seen |
| Some starts | `Sandbox: arcforge deny(1) iokit-open-user-client AppleNVMeEANUC`, and for `arcforge-quicklook`. No effect seen |
| Each start of the extension, macOS 26 | `Sandbox: arcforge-quicklook deny(1) mach-lookup com.apple.backboard.hid-services.xpc`. No effect seen |

## Beside another variant

The full variant, the free build on GitHub and the store application have the
bundle ID `com.stokaro.arcforge`, because it is registered for the store and the
other builds already use it. ArcForge Unpacker Free has
`com.stokaro.arcforge.unpacker`
([#643](https://github.com/stokaro/arcforge/issues/643)) and the name ArcForge
Unpacker Free.app, so it is installed beside any of them. Its container is its
own, and its settings and cached files are in folders named ArcForge Unpacker
Free. It is signed with the store application's
[entitlements](../release/app-store/ArcForge.entitlements), so it has the same
file access, and it has no CLI and no Quick Look extension. Its document types
are only ZIP and TAR in gzip, at the `Viewer` role, and it imports no type. What
it leaves out is in [its page](unpacker-free.md).

Two applications with one bundle ID on a Mac are not a supported installation.
What follows from the shared ID:

- Both are named ArcForge.app and replace each other in Applications. From two
  folders, macOS chooses the copy that opens a file and the copy whose Quick Look
  extension, `com.stokaro.arcforge.quicklook` in both, shows the preview.
- Settings, presets and recent archives are not shared: the store application
  keeps its own in the container. #635 decides whether they can be moved over.
- Remembered passwords are generic items of the service
  `org.stokaro.arcforge.archive-password`. macOS ties an item to the signature of
  the application that made it, so another variant may be asked for permission or
  find nothing. This was not tried, because it needs the real signatures.
- The container stays when the user changes to the full variant, which does not
  read it. From macOS 14 on, a container belongs to the signature of its
  application, so a test package with another signature makes macOS ask before it
  may use the container of the store application.
