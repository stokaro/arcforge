# Windows images (WIM, ESD, SWM)

ArcForge opens Windows imaging files on every system. It does not mount them
and needs no administrator rights. The [decision record](decisions/wim-provider.md)
says why the provider is ArcForge's own.

| File | Read | Write |
| --- | --- | --- |
| `.wim` with stored, XPRESS or LZX data | Yes | Create with one image; edit files in every image |
| `.wim` with LZMS data | Yes | No |
| `.wim` or `.esd` with solid data | Yes | No |
| Split set: `name.swm`, `name2.swm`, … | Yes | No |
| Encrypted `.esd` of Windows Update | No: named and refused, its key is not in the file | No |
| Pipable WIM of wimlib | No: named and refused | No |

ArcForge Unpacker Free has none of this.

## What the window shows

A file with one image shows its files at the top. A file with several images
shows a folder for each, named by number and name, such as
`Image 1 - Windows 11 Pro`. These folders stand for the images: they cannot be
renamed or deleted.

Info for the file lists its images with their names, descriptions and Windows
editions, the compression, the parts, the identifier and whether it has an integrity table.
Info for an entry shows what Windows recorded:

- Creation, access and modification times.
- Attributes and the short (8.3) name.
- The owner, the group and the number of access rules.
- Alternate data streams with their sizes.
- The number of names of a hard-linked file, and the target of a link.
- The SHA-1 and how the data is stored.

Test decodes the data of every file and alternate data stream and compares it
with the SHA-1 the image records. The metadata of each image is compared when
the file opens. The integrity table is a list of checksums over the file as
stored; ArcForge says whether there is one and does not compare it.

## Split sets

Open any part. ArcForge looks for the others beside it by name: `install.swm`,
`install2.swm`, `install3.swm`. Parts with other names can be chosen with
**Choose File…** or with `--sidecar` on the command line. A missing part is
named. A part that belongs to another image, or to another place in the set, is
named and not used. A set cannot be saved or created.

## Files whose data is in another WIM

`wimlib-imagex capture --delta-from=base.wim` writes a WIM with only the data that
`base.wim` does not have ([#1116](https://github.com/stokaro/arcforge/issues/1116)).
The file does not say so, and it does not name the other WIM. ArcForge lists all
files, says how many have no data here, and extracts the others. Those without
data are left out with the reason, and the exit code of `afc extract` is 11.

The app asks for the other WIM when such a file opens
([#1139](https://github.com/stokaro/arcforge/issues/1139)). **Choose File…** shows
the system's open panel. Without that WIM the archive stays open, and ArcForge does not
ask again for it until you quit. The button is in Info too, and in the preview of a
file without data. Opening such a file also asks for the WIM. When data is still
missing, because the other WIM was made the same way, the button takes the next one.
Info names the files that were chosen under **Based on**. Preview, Open, Quick Look, Test
and extraction read from them, and a change of one of them is noticed like a change of
the archive.

On the command line, name the other WIM with the option for a missing file:

```sh
afc extract new.wim --output new/ --sidecar base.wim=/images/base.wim
afc list new.wim --sidecar base.wim=/images/2025.wim --sidecar base2.wim=/images/2026.wim
```

The names before `=` are always `base.wim`, `base2.wim` and so on, whatever the
files are called. Each needs the one before it. `afc test` and `afc extract` name a
file that was given for another name, because it has no effect.

A chosen file that is not a WIM, that is damaged, or that has none of the missing data is
refused by name, and another one can be chosen. `afc` ends with exit code 18. The data
is compared with the SHA-1 in the new WIM, so a wrong base gives no wrong files.

With the other WIM chosen, the archive cannot be changed. Without it, a save works: it
copies what the file has, and the new WIM is based on the same other WIM as before. In
an archive inside another one, no other WIM can be chosen.

## Extract

Extraction writes files and folders through the same placement, name and
conflict rules as every other format. Of the metadata it applies only what is
safe without rights:

| Recorded | On extraction |
| --- | --- |
| Modification time | Restored with **Preserve metadata** (`--preserve-metadata`), in whole seconds |
| Creation and access times | Shown, not restored |
| Attributes, short names | Shown, not applied |
| Owner, group, access rules | Shown, never applied |
| Alternate data streams | Listed and tested, not written |
| Hard links | Made again |
| Symbolic links and junctions | Made when the target stays inside the destination; others are left out and reported |
| Other reparse points, such as cloud files | Left out and reported |
| Files encrypted by EFS | Left out and reported |

In an ESD file many files share one compressed chunk of 64 MiB. Extraction and
Test go through the files in the order of their data and decode each chunk
once. With **Preserve metadata** the extraction goes folder by folder, and a
large ESD can then take much longer.

## Create

Choose **WIM** in the list of formats in New Archive, or use the command line:

```sh
afc create Documents.wim Documents/
afc create Documents.wim Documents/ --compression xpress
```

The new file has one image, named after the file. Data is compressed with LZX
in chunks of 32 KiB. The command line also takes `--compression xpress`, which
is faster and slightly larger, and `--compression stored`. Presets and New
Archive always use LZX.

- Files with equal data share it.
- The modification time is kept. The creation and access times get the same
  value.
- Files get the Archive attribute. No owner and no access rules are stored: the
  program that applies the image gives both its own defaults.
- Symbolic links and special files on disk are not added.
- A name that Windows does not allow, such as `what?.txt` or `con`, stops the
  creation before anything is written.

ArcForge reads the new file back and compares it with the selected files before
it publishes it. A file that exists is not replaced.

## Edit and save

Rename, delete, move, add and replace files, and make folders, inside any image
of a WIM in one file with stored, XPRESS or LZX data. Save replaces the file;
Save As writes a copy.

What a save does:

- It copies compressed data as it is stored, and the metadata of every image
  that did not change stays equal byte for byte.
- It keeps the times, attributes, owners, access rules, alternate data streams,
  hard links, reparse points and unknown records of what it keeps.
- A renamed file loses its short name, because Windows makes that from the long
  one.
- A replaced file keeps its attributes, access rules and streams. It takes the
  data and time from disk and is no hard link of its other names any more.
- Data is dropped when the edit takes its last user in all images. Data that had
  no user before stays.
- The identifier, the boot image, the names and the descriptions stay. The
  counts and the modification time in the XML of an edited image are updated. A
  file that had an integrity table gets a new one.
- New data is compressed with the method and chunk size of the file.

These stay read only, and the window says why: a split set, solid data, LZMS, a
file marked read-only in its header, one whose writer did not finish, one with
damage, and one inside another file. Images cannot be added, deleted or
renamed, and files do not move between images: extract them and add them to the
other image.

A save that fails, is canceled, finds the disk full or finds the file changed by
another program leaves the original as it was and removes its unfinished copy.
Details of saving are in [the save rules](zip-browser.md).

## Check the format

Run the tests with the pinned Rust toolchain:

    cargo test --locked -p arcforge-core --lib archive::wim::

[The fixtures](../tests/fixtures/wim/README.md) say how their files were made,
and [`research/wim-fixtures`](../research/wim-fixtures) has the scripts.
