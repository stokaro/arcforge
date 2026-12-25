# Installing ArcForge on macOS

ArcForge runs on macOS 11 Big Sur and later, on Apple silicon and Intel
Macs. An older system does not open it: an alert of macOS itself says that
this version of ArcForge cannot be used with that version of macOS.

The universal disk image,
`arcforge-{version}-universal-apple-darwin-free-unsigned.dmg`, works on every
Mac. Each architecture also has an image of its own, about half the size:
`arcforge-{version}-aarch64-apple-darwin-free-unsigned.dmg` for Apple silicon and
`arcforge-{version}-x86_64-apple-darwin-free-unsigned.dmg` for Intel. All three
hold the same free edition of ArcForge, and one can replace another. The
development images come from CI (the `arcforge-{target}` artifacts; the
universal one from runs on main).

The free edition is signed ad hoc and is never notarized by Apple. Only the paid
editions are: the Mac App Store edition and the paid direct download, which is
signed with a Developer ID
([#61](https://github.com/stokaro/arcforge/issues/61)). What follows about
Gatekeeper applies to the free edition. ArcForge > About ArcForge names the
edition of a copy.

## What the free edition leaves out

The free edition opens, previews, searches, tests and extracts every format that
ArcForge reads, encrypted and multi-volume archives included. It creates ZIP and
TAR archives and adds and deletes files in them. Compared with the full edition
it does not have:

- **RAR, 7z, CAB and WIM for writing.** A new archive is a ZIP, a TAR with or
  without compression, or one file compressed on its own, such as a `.gz`. A
  RAR, 7z or WIM that you open is read-only, and View → Inspector →
  Information says so.
- **Protection of new archives.** No password, no split volumes and no recovery
  data.
- **Automation.** No presets, no filters and no actions after an archive is
  created or extracted.
- **Changes to files that are in an archive.** No Rename and no moving of
  entries, no saving of what you changed in another application back into the
  archive, and no Update from Disk (Update, Freshen and Synchronize). You can
  still open a file of the archive in another application, copy entries, and
  name a new folder when you create it.

These commands are not in the menus, and Settings has no pages for them. If you
used the full edition before, its presets and filters stay in the settings file
for when you go back to it. The command-line tool in the application is complete,
with every format and operation, and so is ArcForge for Windows and Linux.

Why these parts are left out, and what follows for each part of the window, is in
the decisions on [editions](decisions/macos-distribution.md) and
[build variants](decisions/build-variants.md#what-the-free-edition-has).

## Install

1. Open the disk image. Finder shows ArcForge beside the Applications folder.
2. Drag ArcForge onto Applications.
3. Eject the image (the eject button beside "ArcForge Unsigned" in the
   Finder sidebar).

### Open ArcForge the first time

Apple has not notarized this copy, so the first time you open ArcForge
macOS refuses it with "“ArcForge” Not Opened: Apple could not verify
“ArcForge” is free of malware that may harm your Mac or compromise your
privacy." Choose Done, not Move to Trash, which is the default button.
Then:

1. Open System Settings → Privacy & Security and scroll down to Security,
   which says "“ArcForge” was blocked to protect your Mac."
2. Choose Open Anyway. It is there for about an hour after you tried to
   open ArcForge; if it is gone, open ArcForge again and choose Done.
3. macOS asks "Open “ArcForge”?". Choose Open Anyway, not Move to Trash,
   which is again the default button.
4. macOS 15 and 26 then ask for an administrator's name and password:
   "You are attempting to open an app that may cause harm to your Mac or
   compromise your privacy. Enter an administrator’s username and password
   to allow this." Enter them and choose OK.

ArcForge opens, and opens normally from then on.

On macOS 12 to 14 the route is shorter. A double-click shows "“ArcForge”
cannot be opened because it is from an unidentified developer." with only
OK. Instead, Control-click ArcForge in Applications and choose Open. macOS
asks "macOS cannot verify the developer of “ArcForge”. Are you sure you
want to open it?"; choose Open, not Cancel, which is the default button.
A new copy of the same version, such as one installed again, then asks
only "“ArcForge” is an app downloaded from the Internet. Are you sure you
want to open it?"; choose Open.

### Open With

Once installed, ArcForge appears in Finder's Open With menu for the archive
formats it reads. It does not replace the app a format opens with by
default, such as Archive Utility for ZIP; to make ArcForge the default for a
format, select a file, choose File → Get Info, pick ArcForge under Open with
and choose Change All. A format no app on the Mac opened before, such as RAR
on a new Mac, opens in ArcForge on double-click.

## Quick Look

The Quick Look extension comes with the app: select an archive in Finder
and press Space. macOS registers the extension when you open ArcForge for
the first time, not when you copy it to Applications; macOS 15 and 26 may
then show the notification "Quick Look Previewer Extension Added", while
macOS 12 to 14 showed none in the tests. Until then, Space shows only the
system's generic preview.

To turn it off or on:

- On macOS 26, open System Settings → General → Login Items & Extensions
  and scroll to Extensions. Click ⓘ next to ArcForge and use the Quick Look
  switch, or choose By Category, click ⓘ next to Quick Look and use the
  ArcForge switch. Choose Done.
- On macOS 15, in the same place, click ⓘ next to Quick Look and use the
  ArcForge switch, then choose Done. There the switch shows off until you
  turn it on yourself, even while Quick Look already uses ArcForge's
  extension, so to turn ArcForge off for the first time, switch it on and
  then off.
- On macOS 13 and 14, open System Settings → Privacy & Security, click
  Extensions at the bottom of the page, then Quick Look, and use the check
  box next to ArcForge Quick Look; choose Done. Quick Look is listed only
  once an app with a Quick Look extension, such as ArcForge, has been
  opened. On macOS 14 the check box shows whether ArcForge is on. On
  macOS 13 it is clear, and the row says "Not Enabled", until you turn
  ArcForge on yourself, even while Quick Look already uses its extension;
  to turn ArcForge off for the first time, select the check box and then
  clear it.
- On macOS 12, open System Preferences → Extensions, select Quick Look in
  the list on the left and use the check box next to ArcForge Quick Look.
  It shows whether ArcForge is on. Apple documents the same place for
  macOS 11, which was not tested.

Your choice stays with the extension's identifier: it outlasts an upgrade,
and also moving ArcForge to the Trash and installing it again.

### If another app's preview appears

macOS uses one Quick Look extension per file type. When two apps preview
the same format, such as ZIP or 7z, and both are on, macOS picks one and
keeps it. Which one does not follow the order you installed them in, and
turning ArcForge's switch on does not always change it. Switching the other
app's Quick Look extension off does: the format then goes to ArcForge.
Formats only ArcForge previews, such as TAR or RAR, are not affected.

To see where ArcForge's extension stands, run in Terminal:

```sh
/Applications/ArcForge.app/Contents/MacOS/afc quicklook status
```

It lists each copy of ArcForge's extension that macOS knows, whether it is
on and whether its executable is there, then the other extensions that are
on for the same file types, and says what to do next. It only reads, and
`--json` prints the same for a script. If it still reports a problem after
you followed its steps, see [repair](#repair-the-quick-look-extension).

## Find files inside archives with Spotlight

Choose **ArcForge → Install Spotlight Importer…** to let Spotlight find an
archive by the names of the files in it: a search for `invoice.pdf` then
also lists the 7z or RAR archive that holds a file of that name. ArcForge
copies its importer to `~/Library/Spotlight`, for your account only, and
Spotlight indexes your archives again in the background, which can take a
while. macOS indexes the names inside ZIP and TAR archives itself, with or
without ArcForge.

The importer reads only the list of names, and skips any archive that needs
a password and ArcForge's temporary copies. **Remove Spotlight Importer…**
deletes it; Spotlight then indexes those archives again without the names,
and until it is done, a search can still find them. The free and paid
downloads have the importer; the App Store editions do not. Details are in
the [importer's README](../crates/spotlight-macos/README.md).

## Make an archive from the Share menu

Select files or folders in Finder, or share a file from another app, and
choose **Share → ArcForge**. ArcForge opens New Archive with them, as
**Compress with ArcForge** in Finder's Services menu does: choose the name,
format and folder, and ArcForge writes the archive with progress and Stop.
The shared files are not changed.

macOS adds ArcForge to its sharing extensions the first time ArcForge is
opened, and leaves it off. Turn it on in **System Settings → General → Login
Items & Extensions → Sharing**, or with **Edit Extensions…** at the bottom of
the Share menu, and off the same way. The free and paid
downloads have it; the App Store editions do not yet. Details are in the
[extension's README](../crates/share-macos/README.md).

## Shortcuts

On macOS 15 and later, the Shortcuts app has three ArcForge actions:
**Create Archive**, **Extract Archive** and **Test Archive**. Search for
"ArcForge" or "archive" in the action list, or find them under Apps →
ArcForge. macOS adds them the first time ArcForge is opened; the free and
paid downloads have them, the App Store editions do not yet.

| Action | What you give it | What it gives the next action |
| --- | --- | --- |
| Create Archive | Files and folders, the folder for the archive, a format and level or a preset, a name | The archive |
| Extract Archive | An archive, the folder to extract into, a folder name or a preset | The new folder |
| Test Archive | An archive | A result with Status, Message and the damaged items |

The actions work in the background, without opening ArcForge, and show
their progress on the action. Stopping the shortcut stops the action, and
nothing it was writing is kept. Two examples:

- **Make and check an archive.** Select Files (or Get Selected Files in
  Finder) → Create Archive, with a folder → Test Archive. Test Archive takes
  the new archive; with Stop If Damaged on, the shortcut ends if it is
  damaged.
- **Extract into a chosen folder.** Select Archive → Extract Archive, with the
  folder to extract into. The action gives the new folder to the next
  action.

An action never replaces anything. If the archive or folder already exists,
it stops and says so, unless **Keep Both** is on, which adds a number to the
new name. An extraction is complete or not there at all; turn on **Keep
Partial Result** to keep the files that could be extracted from a damaged
archive, from one that ends too early, or from one with files that ArcForge
cannot read. Either way the shortcut stops and says what is wrong and which
files are missing.

The actions cannot ask questions while a shortcut runs, so some work stays in
the app:

- Encrypted archives, and presets that set a password: the actions do not
  read your saved passwords and stop with a message.
- Presets with a filter, steps after the archive is written, or one archive
  per item. Put those steps in the shortcut instead, for example with Repeat
  with Each.
- Multi-volume archives, whose other parts the action cannot reach.
- The free edition creates ZIP and TAR archives and has no presets, as in the
  app.

Shortcuts gives the actions the files and folders you pass, and nothing
else, so the archive or the extracted folder goes to the folder you choose
in the action. The actions read presets from ArcForge's settings and change
nothing there. macOS marks the files they write as coming from a sandboxed
program, so an application inside an extracted archive asks before its
first start, as a downloaded one does. To see what an action did, run
`log show --last 10m --predicate 'subsystem == "com.stokaro.arcforge.shortcuts"'`;
it logs counts and results, not file names. The
[decision record](decisions/shortcuts.md) explains the limits.

## Use the command-line tool

The app contains a standalone tool at
`ArcForge.app/Contents/MacOS/afc`. You can run it by its full path
even when the app is closed.

For a direct download, move ArcForge to Applications, open it there and
choose **ArcForge → Install Command-Line Tool…**. Choose where to put the
link to the tool.

- **Only for Me** puts the link in `~/.local/bin`. It needs no administrator
  approval.
- **All Users…** puts the link in `/usr/local/bin`. The app must be in
  `/Applications`. Approve the change in the macOS prompt or cancel to
  leave the link alone.

Open a fresh Terminal window and run `afc --version`. ArcForge
warns if it cannot find the folder on its own `PATH`. Your shell may use
a different one. If the shell cannot find the command, add the line for
the location you chose to `~/.zshrc` and open a new window.

```sh
export PATH="$HOME/.local/bin:$PATH"  # Only for Me
export PATH="/usr/local/bin:$PATH"    # All Users
```

ArcForge never edits your shell startup files. A replacement app at the
same path keeps the link working. If you moved the app or the link points
to a missing copy, choose Install again from the copy you intend to use,
select the same location and confirm **Repair Link**. To undo the install,
choose **ArcForge → Remove Command-Line Tool…**, select the location and
confirm **Remove**. The executable stays inside the app.

ArcForge leaves existing files and manually created links alone. Another
program called `afc` keeps its place: the alert names it and gives the full
path of ArcForge's tool, which you can run without a link. When another
`afc` comes first on ArcForge's `PATH`, the report after the install names
it, and `afc doctor` says which one a shell runs. Run
`ls -l ~/.local/bin/afc /usr/local/bin/afc` to see what is there. You can
keep a manual link or remove it yourself after checking the target. The Mac
App Store edition has no link commands.

Versions before the rename called the tool `arcforge-cli`. Installing or
removing `afc` also removes the `arcforge-cli` link that ArcForge made in
the same place, and only that one; the report says so. When only the old
link is there, **Remove Command-Line Tool…** offers to remove it.

## Upgrade

Quit ArcForge, open the newer disk image and drag ArcForge onto
Applications again. Finder asks whether to replace the ArcForge that is
there; choose Replace. Your settings stay. macOS drops the replaced copy's
Quick Look extension at once and registers the new one when ArcForge
opens, so until you have opened the new copy once, Space shows the
system's generic preview for archives. Shortcuts, too, can report
ArcForge's actions as missing ("an action could not be found") until the
new copy was opened once. In tests that removed the app and copied it
back, macOS 15 needed that every time, and macOS 26 in two of five runs.

The new copy is a download Apple has not notarized, so macOS refuses it
again the first time you open it. Choose Done, then go through
[Open Anyway](#open-arcforge-the-first-time) as on the first install:
Privacy & Security, Open Anyway, Open Anyway again in the alert, and an
administrator's password. This repeats after every update of the free
edition.

The free edition and other development builds are signed ad hoc, so each
build is a different app to macOS: after an upgrade, macOS asks once before
ArcForge can read an archive password it saved (choose Always Allow), and
it may ask again for access to folders you allowed before. Every version
of the paid direct download is signed with the same Developer ID, which
macOS recognizes as the same app, and it is notarized, so it does not go
through Open Anyway.

### Repair the Quick Look extension

If a copy stopped midway, the app was changed after it was installed, or
Quick Look shows nothing for an archive after you opened ArcForge, install
it again: open the disk image, drag ArcForge onto Applications, choose
Replace, and open ArcForge once. `codesign --verify --deep --strict
/Applications/ArcForge.app` prints nothing for an intact copy; for a
damaged one it names the file that changed. Afterwards `afc
quicklook status` lists one copy, from `/Applications`, and no repair step.

## Uninstall

Before moving the app to the Trash, use **Remove Command-Line Tool…**
for each location you chose, and **Remove Spotlight Importer…** if you
installed it. Moving an app to the Trash cannot run its
uninstaller. If you already removed the app, check the exact link with
`readlink ~/.local/bin/afc` or `readlink /usr/local/bin/afc`.
Only if that prints the path to the removed app's CLI, use
`unlink ~/.local/bin/afc` or `sudo unlink /usr/local/bin/afc`
for that link. Leave an unrelated entry alone. A link of an earlier version
is called `arcforge-cli`; check and remove it the same way.

Quit ArcForge and move it from Applications to the Trash. macOS then stops
offering it in Open With, gives each format back the default it had before
ArcForge was installed, and removes its Quick Look extension, already while
the app is in the Trash. Archives you opened or created are not touched.
A shortcut that uses ArcForge's actions then stops with a message, which
Shortcuts words in different ways: "This action requires ArcForge to be
installed.", "The shortcut could not be run because an action could not be
found." or "The operation couldn’t be completed. (WFActionErrorDomain error
16.)".

ArcForge and macOS keep a few files in your Library, which stay until you
remove them:

| What | Where |
| --- | --- |
| Settings, once you change one | `~/Library/Application Support/ArcForge` |
| Preferences macOS keeps for the app, such as window sizes | `~/Library/Preferences/com.stokaro.arcforge.plist` |
| The Quick Look extension's sandbox folders | `~/Library/Containers/com.stokaro.arcforge.quicklook` and `~/Library/Application Scripts/com.stokaro.arcforge.quicklook` |
| Saved archive passwords | Keychain Access, items named `org.stokaro.arcforge.archive-password` |
| A remaining CLI link | `~/.local/bin/arcforge-cli` or `/usr/local/bin/arcforge-cli` |
| The Spotlight importer, if you installed it | `~/Library/Spotlight/ArcForgeSpotlight.mdimporter` |
| The Share extension's sandbox folder | `~/Library/Containers/com.stokaro.arcforge.share` |
| The Shortcuts actions' sandbox folder | `~/Library/Containers/com.stokaro.arcforge.shortcuts` |

To remove everything:

```sh
rm -rf ~/Library/"Application Support"/ArcForge \
  ~/Library/Containers/com.stokaro.arcforge.quicklook \
  ~/Library/"Application Scripts"/com.stokaro.arcforge.quicklook
defaults delete com.stokaro.arcforge
```

and delete the password items in Keychain Access. macOS may refuse to
delete the extension's folders while Quick Look still uses them; log out
and in, then remove them.
