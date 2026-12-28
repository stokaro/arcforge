# Decision: three levels of the app for the Mac

Status: the owner decided the levels and their names on 27 December 2026
([#1161](https://github.com/stokaro/arcforge/issues/1161)). Buying them is
[#1162](https://github.com/stokaro/arcforge/issues/1162).

ArcForge in the Mac App Store is one app that can be tried and bought inside.
[The table](../levels.md) says what each level has. ArcForge Unpacker stays a
separate app ([#643](https://github.com/stokaro/arcforge/issues/643)): some people
avoid an app that names purchases.

## Rules behind the table

- What only reads a format is free with that format. What writes into an archive, or
  works without asking what the user does by hand, is Pro.
- The formats of ordinary archives are Pro, and special ones are Ultimate. A format
  that opens a document or a program to look inside (PDF, OLE, MHT, PE, ELF, Mach-O)
  is special.
- The tables and file systems in a DMG, an ISO or a UDF image are what the image is
  for, so they need only Pro. A mailbox in a DMG still needs Ultimate. A DMG that can
  be written to is a raw disk by its content, and goes by its name.
- The level of a TAR is the level of the compressed stream around it. The stream by
  itself, such as a `.gz`, is Pro.
- An archive that a higher level made still opens where its format is part of the
  level.
- Moving, renaming and deleting the file of an archive changes nothing in it, and is
  free.

## A file above the level

One alert names the format and the level that opens it, with one button and Cancel.
The button is **Try Free for N Days…** while the trial is available, **See ArcForge
Pro…** or **See ArcForge Ultimate…** after that, and **About ArcForge Pro** or
**About ArcForge Ultimate** in the build on GitHub, which has no store and opens
[the page about the levels](../levels.md). The text never says that the file is
damaged or unknown. A file that ArcForge does not recognize, and a damaged file of a
format that the level has, is never answered with an offer. Whether a file above the
level is damaged is not known at that point, because only its format was recognized.
The trial shows it before anybody pays.

The format is recognized before the level is asked, and the list of the archive is not
read. A program that has a ZIP inside is that ZIP for a level that does not read
programs, and Open As lists only what the level has.

There are no other reminders. A command of a higher level is not in the menus, not in
the command search and not in Shortcuts, and it is never shown disabled to
advertise.

## How it is asked

The level is known only while the app runs, so it cannot be a variant of the build. It
is one value of the process, `arcforge_core::level`, next to the
[variant](build-variants.md). Both together are an `Edition`, and everything that
depends on what the user has asks that one value: the window for its commands, forms
and jobs, the registry of the readers for a format, Quick Look, the Spotlight importer
and the Shortcuts actions.

- `EditionFeature::level`, `CreateFormat::level` and the `level` of each
  `FormatRecord` have the table. They have no wildcard and no default, so a new
  feature or format does not compile without a level. A test opens every conformance
  fixture with every level.
- A process has Ultimate until it says otherwise. So `afc`, the libraries and the apps
  for Windows and Linux never ask, and only the app for the Mac and the extensions in
  its bundle call `level::start` or `level::of_the_app`.
- The store calls `level::set_store_access` when it has an answer and when it changes. The
  windows follow without a restart.
- The store app publishes the purchased level and trial deadline to Quick Look
  through its App Group. Quick Look checks the deadline on each request, even
  if ArcForge has quit. Missing or older policy files default to Free. This
  local preference is a hint for previews only. A change to it cannot unlock
  the desktop app. The store bundle omits Spotlight and Shortcuts.
- An open archive keeps the highest level that it had until it is closed, so that
  staged changes can be saved. A job keeps the level that it began with. A window that
  opens another file asks for the level of now.

The Mac App Store app starts at Free. Only verified StoreKit purchases can
raise the level, including the transactions StoreKit holds on the Mac offline.
Finder requests stay queued until that first local result arrives. ArcForge
keeps drawing and accepting input. If StoreKit has not answered ten seconds
after launch, the queue proceeds at Free. The next verified result still
updates the level. Loading prices does not block opening archives. The
desktop never reads its own level back from the extensions' preferences.

## Alternatives

- **A build for each level** was rejected. Buying would then mean another download, and
  the App Store has no way to exchange an app for another one. Separate apps for Pro
  and Ultimate can still be added later from the same code.
- **Two levels** were rejected by the owner: the special formats cost much work and few
  people need them.
- **Read everything and sell only the writing**, as the build on GitHub did before
  ([#784](https://github.com/stokaro/arcforge/issues/784)), was rejected. The formats
  are what ArcForge has more of than others.
