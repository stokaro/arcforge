# ArcForge Spotlight importer

`arcforge-spotlight-macos` lets Spotlight find an archive by the names of the
files inside it (#104). Search for `invoice.pdf` and Spotlight also lists the
`.7z` or `.rar` that holds a file of that name, although it was never unpacked.

The user turns it on and off: **ArcForge → Install Spotlight Importer…** and
**Remove Spotlight Importer…** in the direct-download editions. Why it works
this way, and what it leaves to macOS, is in the
[decision record](../../docs/decisions/spotlight-importer.md).

## What it indexes

For each archive, the importer gives Spotlight the paths of its entries, one
per line, as the archive's text content (`kMDItemTextContent`). Spotlight
matches a plain search against that text.

- It reads the same bounded listing as the Quick Look extension: at most
  100,000 entries, 5 seconds, and the work limits of the
  [preview model](../../docs/native-preview-model.md). It writes nothing and
  unpacks nothing to disk. A compressed TAR is read through to list it, within
  those bounds. At most 1 MiB of names is indexed per archive.
- An archive that needs a password for any entry gives no names, and neither
  does one whose names are encrypted. The importer never asks for a password,
  and never reads a saved one.
- A damaged, unsupported or empty archive gives no names. Spotlight still
  indexes it by its own name and attributes.
- Files in the system's temporary folders give no names, including when
  Spotlight prefixes the path with `/.resolve/<number>/`. The same applies
  to ArcForge session copies under a custom temporary folder.

It claims every archive type ArcForge opens except ZIP, TAR, TAR in gzip and
CPIO: macOS's own importer, `/System/Library/Spotlight/Archives.mdimporter`,
already indexes their entry names, and Spotlight prefers it.

## How macOS runs it

`ArcForgeSpotlight.mdimporter` is a CFPlugIn bundle. Spotlight's indexing
process, `mdworker`, loads its library and calls the importer once per file.
The library is this crate built as a `cdylib`; the private `macos` module is
the only code that calls CoreFoundation, and it documents what each call
relies on. A panic in the listing returns no names and does not reach
`mdworker`.

The packager places the bundle at
`ArcForge.app/Contents/PlugIns/ArcForgeSpotlight.mdimporter`, where Spotlight
does not look. Install copies it to `~/Library/Spotlight` and runs
`mdimport -r` on it, so that Spotlight indexes the archives that already exist.
Remove deletes that copy and runs `mdimport -r` on the bundled one: no importer
reads those types any more, and their names leave the index as Spotlight
indexes each archive again. Both leave `mdimport -r` to a short process that
outlives ArcForge and waits first until `mdimport -L` shows the change, since
Spotlight indexing with the removed importer still loaded keeps the names. When a newer ArcForge starts and finds an older
importer of its own installed, it replaces it.

Check it from Terminal:

```sh
mdimport -L 2>&1 | grep ArcForge             # Spotlight knows the importer
mdimport -t -d3 archive.7z | grep TextContent # the names it gives one file
mdfind invoice.pdf                            # a real search
```

`scripts/macos_spotlight_check.py` runs the whole cycle against a packaged app:
install, search, change, delete and removal, with encrypted, damaged and large
archives. The Free package needs a Full `afc` for fixture creation only.
See [I19](../../docs/verification/macos-workspace.md#regression-cases)
for the optional desktop check that opens a matching archive.

## License

This crate is under the [PolyForm Strict License 1.0.0](LICENSE), as the other
code only the macOS application uses. See the
[license decision](../../docs/decisions/licensing.md).
