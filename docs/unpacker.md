# ArcForge Unpacker

ArcForge Unpacker is a separate application for the Mac App Store
([#643](https://github.com/stokaro/arcforge/issues/643)). It opens ZIP archives
and TAR archives compressed with gzip (`.tar.gz` and `.tgz`), shows the files
and folders in them, previews files, and extracts all of them or a selection
into a folder that you choose. It never changes the archive it opens.

It installs beside ArcForge. It has its own name, icon, bundle identifier
(`com.stokaro.arcforge.unpacker`), sandbox container and settings, so the two
applications do not replace each other and do not share settings.

[Screenshots of the packaged application](../screenshots/unpacker-free/README.md)

## Open, preview and extract

1. Choose **File > Open…** and select a ZIP or TAR.GZ file.
2. Select a file in the list. Choose **View > Preview Selected** to see it in
   the Inspector. **File > Quick Look** opens a separate preview.
3. Choose **Archive > Extract Selected…** or **Archive > Extract All…**. Choose a
   destination folder in the macOS panel and review the extraction options.
   If a file already exists there, check the conflict choices before continuing.

**Help > ArcForge Unpacker Help** opens this guide.
**File > Create Archives with ArcForge** and the same command in Help lead to
[ArcForge in the Mac App Store](https://apps.apple.com/app/id6844269021).

## What it opens

- ZIP and ZIP64 archives without encryption.
- TAR archives in a gzip stream.
- An archive inside one of these, if it is one of these too.

ArcForge Unpacker looks at the content of a file, not at its name. A ZIP
archive named `archive.dat` opens, and a RAR archive named `archive.zip` does
not. Open As offers TAR for a TAR archive in gzip and nothing else.

Finder offers the application for ZIP files and for gzip files. macOS gives
`.tar.gz` the type of a gzip file, `org.gnu.gnu-zip-archive`, from its last
extension, and `.tgz` its own TAR-in-gzip type, so both types are declared, as a
viewer. A `.gz` file without a TAR archive in it therefore opens too, and the
window says that ArcForge Unpacker does not open a gzip file alone.

## What it leaves out

| Left out | What happens instead |
| --- | --- |
| RAR, 7z, TAR without gzip, TAR with bzip2, xz, Zstandard or another compression, and a gzip file without a TAR archive in it | The window says which format the file is in and that ArcForge Unpacker does not open it. The same applies to a dropped file, to Open As and to an archive inside another one. |
| Encrypted ZIP archives | The window says that the archive is encrypted. There is no password prompt, and no password is remembered. |
| Encrypted PDF files inside an unencrypted archive | Choose **View in Hex** in the Inspector to read the verified bytes. Extract Selected writes the original encrypted PDF unchanged. |
| TIFF pictures with LZMA or Zstandard compression | The preview says that it cannot show this kind of TIFF. Hex shows their bytes. Few programs write such files. |
| New Archive, Add Files, Add Folder, New Folder, Delete, Rename, moving entries, Edit Comment, Save, Save As, Convert Filenames to UTF-8, Portable Cleanup, Repair Archive and Rebuild Volumes | No menu item, toolbar button, shortcut or drop does these. A file dropped on an open archive opens as an archive and is not added. |
| Rename, Move To and Move to Trash for the archive file | Finder does these. |
| Copy and Paste of files between an archive and Finder or another window | Extract Selected writes the selected files and folders into a folder. Paste in an empty window still opens an archive. |
| Editing a file of the archive in another application and writing it back | Open With opens a copy. What the other application saves stays in that copy. |
| Presets, filters and the actions after an archive operation | Not in the menus or in Settings. |
| Open as Folder in Finder | Not in the menus or in Settings. The App Sandbox does not let it attach a volume. |
| `afc` and the Quick Look extension | Not in the application. |

What it leaves out is not in the application at all, not only hidden. The RAR
and 7-Zip readers, the bzip2, xz, LZMA and Zstandard decoders, and the ciphers of
encrypted archives and PDF files, also the ZipCrypto cipher of ZIP, are not
compiled into it. The code that creates and changes
archives returns at its first line in this edition, so the compiler leaves out
the rest. `cargo xtask package --variant unpacker-free` checks the dependency
graph of the application and the executable it packages, and fails if one of
them has that code. The brotli decoder stays: the PDF preview uses it for the
character maps of PDF files.
[Build variants](decisions/build-variants.md#arcforge-unpacker) describes
how this works.

## ArcForge

ArcForge is another application. It is free to download and opens and creates ZIP
and TAR archives. The free level opens password-protected ZIP files.
Creating a password-protected archive requires Pro or Ultimate. ArcForge Pro and ArcForge
Ultimate, which are bought once inside of it, open RAR, 7z and many other formats
and change archives. The [README](../README.md) describes it.

ArcForge Unpacker works without it and points to it in three places only:

- One line at the lower edge of the empty window.
- The button **View ArcForge in App Store** in the alert about a file that ArcForge
  opens and Unpacker does not, beside OK. OK is the default. The alert names
  the level that reads the detected format. For example, the Free level reads
  password-protected ZIPs, and Pro and Ultimate read RAR archives even if
  the filename ends in `.zip`. Unknown formats and damaged ZIPs get no store link.
- **Create Archives with ArcForge** in the menus File and Help.

Nothing comes up by itself, and nothing counts or remembers how the app is used.
The line is drawn by ArcForge Unpacker, because AppKit has no control for a link
beside a picture. The accessibility tree exposes the whole line as one link.
