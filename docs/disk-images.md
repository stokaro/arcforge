# Reading disk images

For files inside a partition or a volume, see [File systems](#file-systems-108).
For the disk inside a virtual machine image, see [Virtual disks](#virtual-disks-107).
For Linux compressed images, see [Compressed file systems](#compressed-file-systems-118).
For Apple disk images, see [DMG images](#dmg-images-116), and for the
volumes inside them, [Apple file systems](#apple-file-systems-117).
For CD, DVD and Blu-ray images, see [Optical images](#optical-images-106).
For CUE/BIN, NRG, MDS/MDF and ISZ images, see [Disc images with tracks](#disc-images-with-tracks-106).

Open a regular image file in ArcForge. The table view shows data partitions
as files. Select one to see its partition number, type, logical sector size,
first sector, byte offset and length in the inspector. Use the entry ID in
the current listing to read it. Partition numbers can skip empty slots, map
records and extended containers.

For example, the [4 KiB GPT sample](../tests/fixtures/disk/gpt-4096.img)
lists **Partition 2 - Files.img** at index 1. Its eight sectors occupy
32,768 bytes starting at byte 204,800.

```sh
image=tests/fixtures/disk/gpt-4096.img
afc list "$image" --json
afc info "$image" --entry 1 --json
afc extract "$image" --entry 1 --output selected
afc list "$image" --open-as raw-disk --json
```

With a recognized partition table or file system, **Open As** also offers **Raw disk
image**. Its one file, **Disk image.bin**, includes every sector and all
unallocated space. Choose the original format to return to its list.
The extension alone cannot enable the raw view. Test checks the layout
when opening the table. Reading a partition or the whole disk does not
verify the integrity of its contents. Keep the original image, especially
if you only exported the data partitions.

## Partition tables (#115)

The portable `disk-images-rs` reader opens owned byte ranges without a
mount, a device handle or an external tool. The input stays read-only.
No operation boots, repairs or writes a disk. Directory separators in names
become escaped bytes in a single component. The partition number keeps
equal labels distinct. The listing makes no filesystem claim for a type
code or GUID. Unknown types still have their full data range.

| Table | Accepted layout | How ArcForge handles a conflict |
| --- | --- | --- |
| MBR | Little-endian 512-byte sectors. Four primary slots and up to one extended chain of types 05, 0F or 85. An empty table needs a nonzero disk ID and a zero reserved field. | An extended boot record and its logical data must fit the declared range. The next link is relative to the extended partition. A repeated sector, overlapping data, an extra slot or a conflicting GPT header stops the open. |
| GPT | Version 1.0 with little-endian 512-byte or 4 KiB sectors and an array of any length, also of 16 or 1,024 slots. Labels use UTF-16LE. The size in the protective MBR does not matter. | The first header decides when its CRC and the CRC of its array are right. Otherwise ArcForge reads the backup at the end of the image, or where the first header says that it is, and says so. A backup that is lost, elsewhere or for another table is a warning, as are overlapping partitions and a GUID that occurs twice. A partition that goes on behind the end of a cut image is listed as **Not read**, and so is one that ends before it starts. No automatic repair. |
| Apple Partition Map | Big-endian block zero and PM records. Logical blocks of 512, 2,048 or 4,096 bytes. ASCII labels and types. | Require the first record to cover the map, the same count throughout and disjoint block ranges including free space. Driver descriptors are unsupported. The map and Apple_Free records do not appear in the data list. |

Some images have several tables. The MBR of a hybrid disk lists partitions of
its own beside the entry that protects the GPT: the GPT opens, and **Open As**
has the MBR. A disk that was a GPT disk before can still have that table: the
MBR opens, with a warning, and **Open As** has the GPT. A table with the right
checksums is needed for that. A file starting with the same eight letters
inside a partition is insufficient by itself. ISO images that also start from
a USB stick are [hybrid images](#hybrid-images-and-boot-images-1103), too.

An entry can open as another archive with **Open as Archive** or `--inner`.
Each child uses a checked slice of its parent. A ZIP within a partition
can open with a temporary byte budget of zero. Readers requiring a
standalone file get a bounded private copy of that range with the source
download mark when available. The [source contract](architecture.md)
explains how a replacement of the original file invalidates its children.

### Reproduce the partition checks

The [generator](../research/disk-fixtures/partitions.py) writes only new
files. Run it as an ordinary user in an empty working directory with
util-linux sfdisk 2.42.2, GNU Parted 3.8 and Sleuth Kit mmls 4.14.0.
The Ubuntu arm64 run produced byte-identical [samples](../tests/fixtures/disk/)
on two runs, including empty tables. The generator prints the original
geometry from sfdisk and mmls. The
[reference reader](../scripts/update_conformance_manifest.py) uses the
reported sector ranges to compute SHA-256 values independently of ArcForge.

```sh
python3 research/disk-fixtures/partitions.py samples
cargo test --locked --all-features -p arcforge-core --lib -- source::tests::partitions:: conformance::
cargo test --locked --all-features -p arcforge-cli --test archive -- partition_info_
cargo test --locked --all-features -p arcforge-ui-egui --lib -- the_disk_outline_
```

[tables.py](../research/disk-fixtures/tables.py) makes the disks with short,
long and hybrid tables with sfdisk, sgdisk and parted, and the
[record](../tests/fixtures/disk/tables/tables.json) of their partitions is
what `sfdisk -J` prints. The tests make a disk larger, cut it, and take away
each of its headers.

The tests also exercise a sparse partition above 4 GiB on Unix, a
synthetic source ending at the largest 64-bit offset, conflicting headers,
overlapping and cyclic records, a truncated directory outside its slice
and an input replaced after opening a child. The packaged CLI compares
listing, test and extraction against recorded samples for all four views.

Format references include the
[UEFI partition layout](https://uefi.org/specs/UEFI/2.11/05_GUID_Partition_Table_Format.html),
[Apple SCSI Manager chapter](https://developer.apple.com/library/archive/documentation/mac/pdf/Devices/SCSI_Manager.pdf#page=23)
and [sfdisk documentation](https://man7.org/linux/man-pages/man8/sfdisk.8.html).

## File systems (#108)

Open a volume file directly or choose a partition and use **Open as
Archive**. The disk type code can be wrong, so ArcForge reads the boot
records or the superblock inside the selected range. A regular disk
image is enough. No mount, kernel driver or installed file manager is
required. File names never choose another source on the host.

For example, unpack the small test image in a fresh directory, then
list the files on its first partition. Enter the ID shown next to the
file you want in place of `FILE_ID`.

```sh
gzip -dc tests/fixtures/disk/journal.img.gz > Journal.img
afc list Journal.img --json
afc list Journal.img --inner 0 --json
afc extract Journal.img --inner 0 --entry FILE_ID --output selected
```

The [bundled Rust reader](../crates/core/src/archive/views/disk/) uses
the same read budget and source identity as the table. The image may
be read-only. Independent tools are needed only to make the fixtures.

| Volume | Checked data and supported layout | Limit |
| --- | --- | --- |
| FAT12, FAT16, FAT32 | Sectors of 512 bytes to 4 KiB, 1 to 128 sectors in a cluster, any number of table copies. See [FAT](#fat-1105). | FAT32 version 0. |
| exFAT | Version 1.0 with one allocation table, clusters of up to 32 MiB. A recorded time zone offset permits a UTC timestamp. See [exFAT](#exfat-1131). | No TexFAT. Bytes after the valid data length read as zeros up to the logical length. |
| NTFS | Versions 1.2 to 3.1. See [NTFS](#ntfs-1098). | See there. |
| ext2, ext3, ext4 | Revisions 0 and 1 with every block size from 1 to 64 KiB. See [ext2, ext3 and ext4](#ext2-ext3-and-ext4-1097). | See there. |
| XFS | Versions 4 and 5. See [XFS](#xfs-1143). | See there. |
| Btrfs | Every checksum, compression and profile. See [Btrfs](#btrfs-1144). | See there. |

A partition can also be a physical volume of LVM, which most installations of
Linux for companies use. See [Volume groups of LVM](#volume-groups-of-lvm-1143).

No reader replays a journal or repairs an image. On FAT, exFAT, NTFS, ext,
XFS and Btrfs an item that cannot be read stays in the list with a **Not read**
detail that says why, and the others open. The original bytes remain
available through **Raw disk image** on a recognized image. **Test** checks
referenced structures and reads the files. It cannot certify file data
without a stored checksum. Of these volumes only Btrfs has one.

The entry ID belongs to one open listing. Directory records, file
references and inode numbers are evidence for that entry, never host
paths. The common extraction plan checks collisions and destinations
and creates files, folders and links. It sets the modification times of files
and folders ([#1130](https://github.com/stokaro/arcforge/issues/1130)). FAT and HFS have no
time zone, and exFAT need not have one: such a time is taken for the
[local time of this computer](zip-browser.md#restoring-times). ext, SquashFS, CramFS, HFS+,
APFS, ISO with Rock Ridge and UDF also give their permissions, with the [rules of
TAR](tar.md) ([discs](#permissions-of-a-disc-1140)). NTFS has access rules instead, which
are not applied. Neither are ownership, special
mode bits, device settings, ACLs, extended attributes or alternate streams. Reading a sparse file counts
every zero against the output budget. A canceled operation or a replaced
source stops the read.

### FAT (#1105)

FAT32 has no table size of 16 bits, and the number of clusters decides between
FAT12 and FAT16. The type text in the boot sector only informs. A boot sector
without the usual jump and mark, as `mkfs.fat -A` writes for the Atari, is
recognized by its layout and the start of the allocation table.

A volume that was not unmounted cleanly opens with a warning, and **State** in
Info says so. Windows and Linux mark it in the allocation table or in the boot
sector while they use it; a memory card or USB stick that was pulled out keeps
the mark. When the copies of the table are not the same, ArcForge reads the first
one, as Linux does, and says so. FAT32 can name one copy as the only one in use.
Then ArcForge reads that one, and Info names it under **Allocation table**.

A long name is Unicode. A short name is in the DOS code page of the computer that
wrote it, and the volume does not say which one. Such a name follows the rules
for the names of a ZIP: it is shown in CP437 and marked as provisional until you
choose the [filename encoding](filename-codecs.md), in `afc` with
`--filename-encoding`. A short name that Windows keeps in small letters is shown
so. A long name whose file was removed or renamed by a program for DOS belongs to
nothing; the short name is shown, with a warning.

Each item is checked on its own. A file is **Not read** when its chain of
clusters is broken or too short, when something else has the same clusters, or
when the image ends before its data. A chain that is longer than the file is
normal. A damaged folder is marked, and the rest of the volume is listed.
ArcForge ignores what the `.` and `..` records say, because `mcopy -b` writes
cluster 0 there. But a folder below the top one has to begin with them. Without
them it is marked, and its other records are listed when most of them make sense.

FAT has no checksums, so a damaged sector shows only in records that make no sense:
an impossible date together with a cluster that the volume does not have, or with a
name that has control characters. One odd field alone is not enough. Such a record is
left out and the folder is marked. When
most of the records in a sector make no sense, all of them are left out, because the
others would be names that no one gave.

### exFAT (#1131)

A card that was pulled out of a camera can have damage in one place. ArcForge
follows the same rules as for [FAT](#fat-1105): what is wrong with one item is
said there, and the others are read. On exFAT it can also check more:

- The records of a file have a checksum. A file whose checksum does not match is
  **Not read**; a folder is marked and still listed, because each item in it has
  its own checksum.
- The volume has a list of the clusters that are in use. A file with clusters
  that this list calls free is read, with a warning that other data can have
  replaced its contents.
- The volume begins with a description of itself and a copy. When the first one
  does not match its checksum and the copy does, ArcForge reads the copy.

Records of a kind that the specification lets a reader skip are skipped. The name
hash and the table of capital letters only serve a search by name, so ArcForge
does not use them.

### ext2, ext3 and ext4 (#1097)

The label says which features the volume has, not which program made it.
A volume that has nothing newer than ext3 is shown as ext3 with a journal
and as ext2 without one.

Symbolic links show their target. A second name of a file is a hard link
to the first in the list, and Info shows how many names the file has.
Devices, FIFOs and sockets are listed and never created; Info shows the
device number. Info also shows the inode, mode, owner, flags and the names
and sizes of extended attributes. Times are shown for the years 1901 to
2446. A file reads as zeros where it has a hole or space that was
reserved and never written.

The features of a volume are in Info by the names that e2fsprogs gives
them. This is what each one means for a reader:

| Features | What ArcForge does |
| --- | --- |
| `filetype`, `extent`, `64bit`, `flex_bg`, `meta_bg`, `large_file`, `extra_isize` | Reads the layout they describe. |
| `inline_data` | Reads small files, folders and long links from the inode and its attribute. |
| `bigalloc` | Reads the file maps, which still count blocks. |
| `large_dir`, `dir_index`, `casefold` | Goes through all blocks of a folder and shows each name once, as it was given. The index is not used. |
| `ea_inode`, `ext_attr` | Lists attributes from the inode, from a block and from an inode of their own. |
| `metadata_csum`, `metadata_csum_seed`, `uninit_bg` | Checks the CRC-32C of the superblock, groups, inodes, folders, extent trees and attribute blocks, or the CRC-16 of the groups. |
| `shared_blocks` | Lets two files have the same blocks, as Android images do. |
| `encrypt` | Opens the volume. An encrypted file is marked, because the key is not on the volume. In an encrypted folder the names are encrypted too, so an item is shown with its number. |
| `compression` | Opens the volume. A file with blocks of the old e2compr patch is marked. |
| `has_journal`, `needs_recovery`, `fast_commit`, `orphan_file`, `orphan_present` | Ignores the journal and the list of deleted files. See below. |
| `sparse_super`, `sparse_super2`, `resize_inode`, `huge_file`, `dir_nlink`, `quota`, `project`, `verity`, `mmp`, `stable_inodes`, `read-only`, `dir_prealloc`, `imagic_inodes`, `btree_dir`, `lazy_bg`, `exclude_inode`, `exclude_bitmap`, `snapshot`, `replica` | Nothing. They say where copies and spare space are, count something in another way, guard against writing, or keep data that no file needs. |
| `journal_dev` | Refuses it: it is a journal without files. |
| `dirdata` | Refuses the volume and names the feature. Only Lustre servers use it, and no program at hand makes one to test. |

The format has three sets of flags. A reader may go on when it does not
know a flag of the first two, and ArcForge does; Info shows its number.
An unknown flag of the third set refuses the volume by its number.

A volume that was not unmounted cleanly opens with a warning. The
journal can have changes that are not in place yet. ArcForge does not
replay it, so files and folders that changed last can be missing or
have old names, sizes and contents, and a file can have the data of another
file. Info shows this under **State**, and the report of an extraction says
it too.

What is damaged is marked, and the rest is read:

| Damage | What happens |
| --- | --- |
| The superblock, or the group of the top folder | The volume is refused, with the place. |
| Another group | The items whose inodes are in it are marked. |
| An inode, a block map, an extent tree | The item is marked with the reason. |
| Blocks that two items have, as an old inode leaves on a volume that was not unmounted cleanly | Both are marked with all of their names, because nothing says which one is right. A folder is read all the same, and says that its names can be wrong. A file with blocks of the journal or another hidden file is marked as well. |
| A block of a folder | The names that can still be read are shown. The folder and the volume say that names can be missing, so Test and an extraction of everything do not pass. |
| The end of the image is missing | The volume opens. Items that need what is not there are marked. |

The bitmaps of free space are not used. They matter to a program that
writes.

### XFS (#1143)

ArcForge reads versions 4 and 5, with blocks of 512 bytes to 64 KiB and
folder blocks of up to 64 KiB. Folders are read in each of their forms, from
the names in the inode to the tree with many blocks, and so are the maps of
files. A file reads as zeros where it has a hole or space that was reserved and
never written. Two files that share blocks both open (`cp --reflink`).

Links, devices, times and extended attributes are shown as for ext. Times go to
the year 2486 on a volume with `bigtime`. Info shows a time with a part of a
second in full under **Exact time**.

On version 5 every block of metadata has a checksum, its own address and the
number of its owner, and ArcForge checks them. An item with a wrong one is
marked, and the others are read. Version 4 has no checksums, so ArcForge checks
only that the numbers fit. No version has a checksum of the data.

These are named and not read:

- files whose data is in the area for real time. The other files open
- folders of version 1, which SGI IRIX used before 1998
- a volume with a feature that a reader must know and ArcForge does not. Its
  number is in the message

The log is not replayed. A volume that was not unmounted cleanly opens with a
warning, and files that changed last can be missing or old.

### Btrfs (#1144)

ArcForge reads volumes with each of the four checksums (CRC-32C, xxHash,
SHA-256 and BLAKE2b), and extents that are compressed with zlib, LZO or
Zstandard. Holes, reserved space, shared extents and small files in the metadata
are read, and links, devices, times and extended attributes are shown.

A volume can have several subvolumes, and one of them is the default one that
Linux mounts. ArcForge shows that one. Subvolumes and snapshots in it are
folders, and Info says which of them are snapshots. When the default subvolume
is not the top one, as in an installation of openSUSE, the view **Btrfs
subvolumes** in Open As shows all of them. A snapshot does not contain the
subvolumes of its original, so there is an empty folder in their place, as in
Linux.

A volume can have several systems, each in a subvolume. So the start of an absolute
link target, such as `/usr/lib`, is not known, and an extraction does not make such a
link and says so.

Every node of the trees has a checksum and the number of the transaction that
wrote it, and each block of data has a checksum, too. Reading a file checks it.
When one copy is damaged and the volume has another one (DUP, RAID1, RAID1C3,
RAID1C4 or RAID10), that one is used. When all copies are damaged, the file is
marked. Files with the attribute `C` (no copy on write) have no checksums, and
Info says so.

A volume over several devices opens when the devices are partitions of one disk
image. If a device is missing, items with a good copy on the others are read.
ArcForge does not compute data from the parity of RAID5 and RAID6.

These are named and not read:

- a volume over several image files. The one that you open says how many devices
  are missing
- volumes for disks with zones, and the experimental second version of the extent
  tree
- the log of files that were written with `fsync` right before a crash. The volume
  opens with a warning, and these files can be missing or old

### Volume groups of LVM (#1143)

A physical volume of LVM opens as the list of the logical volumes in its group.
Each of them is an image that opens as a partition does, so the way to a file of
an installation is the disk, the partition, the logical volume and the file:

```sh
afc list server.qcow2 --inner 0 --inner 2 --inner 0
```

The group can have several physical volumes. ArcForge finds the others when they
are partitions of the same disk image, and takes the newest description of the
group. If one is missing, a warning says so. The volumes that do not need it
open, and the others are marked.

| Kind of volume | What ArcForge does |
| --- | --- |
| Linear, striped, in several segments | Reads it. |
| `mirror`, `raid1`, `raid10` | Reads a complete copy whose physical volume is there. A copy of a RAID that was still being filled, or that was left out for a time, is not used. The other copies of a `mirror` do not say so themselves, and a warning tells when the first one is not there. |
| `raid0`, `raid4`, `raid5`, `raid6` in each layout | Reads it when all parts with data are there. Nothing is computed from the parity. |
| Thin volumes and their snapshots | Reads the blocks from the pool. What was never written is zeros. |
| Snapshots with a volume for their changes | Reads the snapshot. The original is read as it is now. |
| Volumes with a cache that writes through | Reads the volume without its cache. |
| Volumes with a cache that writes back, VDO, `writecache`, integrity, and a RAID whose layout is being changed | Named and marked. |

LVM keeps no checksum of the data. The checksums of the label, of the description
of the group and of the metadata of a thin pool are checked.

### NTFS (#1098)

ArcForge shows the names that are in the indexes of the folders, in their
order, as Windows does. A short name of the DOS form (`FIELDN~1.TXT`) is
not listed as a file of its own: Info shows it with the long name. A file
that has only a short name keeps it. Further names of a file are hard
links to the first, and have no short name of their own. Two names that
differ only in upper and lower case are both shown. The records of the file
system itself, such as `$MFT` and `$Extend`, stay hidden.

| What | How it is shown |
| --- | --- |
| Alternate data streams, such as `Zone.Identifier` | In Info with their sizes, as for a [WIM file](wim.md). Extraction leaves them out, and a warning on the file says so. |
| Files compressed by NTFS (LZNT1) | Read. |
| Files compressed by Windows 10 and later (`compact /exe`, Compact OS) | Read: XPRESS in chunks of 4, 8 and 16 KiB, and LZX. The stream with the compressed data (`WofCompressedData`) is only shown in Info. |
| Sparse files, and space that was never written | Read as zeros. |
| Symbolic links, junctions, links of the Windows Subsystem for Linux and of Interix | As links with their target. |
| Devices, FIFOs and sockets of those systems and of ntfs-3g | Listed, never created. NTFS has no mark for a FIFO or a socket of Interix or ntfs-3g: a system file with no data, or with one byte, is taken for one if it is not hidden and none of its names has a form that Windows gives. |
| Files of OneDrive and other cloud stores | Read when the volume has data for all of it. Otherwise marked: a part without data is in the cloud or only zeros, and the volume does not say which. |
| Encrypted files (EFS), deduplicated files, files whose data is in a WIM file (WIMBoot), files with another reparse point | Marked with the reason. |

Sectors of 256 bytes to 4 KiB, clusters of 512 bytes to 2 MiB and file
records of 512 bytes to 64 KiB are read. Maps in many parts, attributes in
further records and a master file table in fragments are followed. The
update sequence of each record is checked, so a record that was written
only in part is found.

A volume that was not unmounted cleanly opens with the same warning as on
ext, because the log is not replayed. ArcForge looks at the dirty flag and at
the log (`$LogFile`): Windows closes it when it unmounts the volume, and the
flag alone calls a copy of a volume in use clean. A log that cannot be read
gives the warning as well. A new log of mkntfs or ntfs-3g is empty and counts
as closed. Info shows this under **State**.

The volume is refused when its boot record, the first record of the master
file table and its copy, or the index of the top folder cannot be read, or
when its version is unknown. Damage of one file or folder is marked as for
ext. If the record of a file says that it was given to another file, the
file is marked and not read. Two files with the same clusters are both
marked, and so is one with clusters of a folder or of the file system.

### Names that are no text (#1059)

Linux keeps a name as bytes, and old volumes have names in other encodings
than UTF-8. On ext, CramFS and NTFS, ArcForge shows “�” for each byte that
it cannot read, and a warning says how many names have some. The inspector
and the JSON output of `afc list` have the stored bytes. Such a name never
stops an extraction. If two names look the same then, the second file gets a
number.

### Reproduce the file system checks

The [fixture tools](../research/disk-fixtures/) run without privileges
on regular files. Each command needs a new output directory. The Linux
arm64 checks used these tool versions.

| Generator | Independent checks |
| --- | --- |
| [fat.py](../research/disk-fixtures/fat.py) | dosfstools 4.2, mtools 4.0.49, faketime 0.9.12 and 7-Zip 26.02. Three table widths and a complete FAT12 volume inside an MBR partition. Three more, which `--unusual` makes alone, have short names in CP866, clusters of 64 KiB, and the Atari layout with three tables. `mcopy -b` filled them. |
| [exfat.py](../research/disk-fixtures/exfat.py) | exfatprogs 1.4.3 with original data records, fsck.exfat, fls and icat 4.14.0. |
| [ntfs.py](../research/disk-fixtures/ntfs.py) | NTFS-3G 2026.7.7 with ntfscat and icat 4.14.0. Resident text and a multi-cluster palette. |
| [ntfs_features.py](../research/disk-fixtures/ntfs_features.py) | mkntfs and libntfs-3g 2022.10.3, wimlib 1.14 for the chunks of files that Windows compresses, ntfscat and fsntfsinfo 20240501. Links, streams, short names, compression, attribute lists, 4 KiB sectors and 128 KiB clusters. |
| [ntfs_windows.py](../research/disk-fixtures/ntfs_windows.py) | Packs the part of a Windows volume that a test reads. The hashes are from Windows. |
| [ext.py](../research/disk-fixtures/ext.py) | e2fsprogs 1.47.4 with e2fsck, debugfs and icat 4.14.0. Three generations, a 4 KiB variant and a multi-group ext4 image. |
| [ext_features.py](../research/disk-fixtures/ext_features.py) | e2fsprogs 1.47.2. Seven volumes with the features above, and one with paths that are too long, compared with what debugfs reads: names, types, modes, owners, times, link targets, attributes, device numbers and contents. |
| [linux_volumes.py](../research/disk-fixtures/linux_volumes.py) | xfsprogs 6.13 and btrfs-progs 6.14. Linux 7.2 mounts, fills and reads the volumes; mkfs.xfs fills the one of version 4, which this kernel does not mount. Btrfs has each compression, a snapshot as the default subvolume, two copies on one device and on two partitions. It needs root and loop devices. |
| [lvm.py](../research/disk-fixtures/lvm.py) | LVM 2.03.31 and the device mapper of Linux 7.2: a group on three partitions, and one on a single physical volume. It needs root and loop devices. |
| [lvm_kinds.sh](../research/disk-fixtures/lvm_kinds.sh), [lvm_kinds.py](../research/disk-fixtures/lvm_kinds.py) | LVM 2.03.16 and Linux 7.0 on a runner of GitHub: every kind of volume, on five physical volumes. The second tool packs the start of each. |

```sh
for kind in fat exfat ntfs ntfs_features ext ext_features; do
    python3 "research/disk-fixtures/$kind.py" "samples-$kind"
done
cargo test --locked --all-features -p arcforge-core --lib -- source::tests::filesystems:: conformance::
cargo test --locked --all-features -p arcforge-cli --test archive -- the_selected_fat_
```

In the [conformance manifest](../tests/fixtures/conformance-manifest.json),
`#disk` selects the exact uncompressed image. Its digest and entry
expectations apply to the disk bytes in both the core and packaged CLI.
Gzip only saves space in the repository. There is one packaged case per
FAT width, one each for exFAT and NTFS and one per ext generation. The
volumes of the two `_features` tools are compared in the core tests, with
their records [ntfs-features.json](../tests/fixtures/disk/ntfs-features.json)
and [ext-features.json](../tests/fixtures/disk/ext-features.json).

The readers use the [FAT specification](https://academy.cba.mit.edu/classes/networking_communications/SD/FAT.pdf),
[exFAT specification](https://learn.microsoft.com/en-us/windows/win32/fileio/exfat-specification),
[NTFS master file table](https://learn.microsoft.com/en-us/windows/win32/devnotes/master-file-table),
[LZNT1 compression](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-xca/),
[reparse tags](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-fscc/),
[ext data structures](https://www.kernel.org/doc/html/latest/filesystems/ext4/index.html),
[XFS algorithms and data structures](https://git.kernel.org/pub/scm/fs/xfs/xfs-documentation.git/)
and the [on-disk format of Btrfs](https://btrfs.readthedocs.io/en/latest/dev/On-disk-format.html).
What these do not say about XFS and Btrfs was found with `xfs_db` and
`btrfs inspect-internal` on volumes made for it. BLAKE2b follows
[RFC 7693](https://www.rfc-editor.org/rfc/rfc7693). LVM has no description of its
format; the reader follows what `pvck --dump` and `vgcfgbackup` show, `lvmraid(7)`,
and the bytes of volumes that LVM and `thin_dump` wrote and showed.
XPRESS and LZX use the decoders of the [WIM reader](burnout-wim-reuse.md).
No code of the Linux kernel, e2fsprogs, xfsprogs, btrfs-progs, LVM, GRUB, ntfs-3g or
7-Zip was read or ported.

What was compared, and what was not:

- Volumes that Windows Server 2025 and Windows 11 wrote, with clusters of
  4 and 64 KiB: the contents, sizes and times of all files equal what
  Windows says, and the short names equal `dir /x`. They have compressed and
  sparse files, hard links, junctions and symbolic links. An encrypted file
  is marked.
- Three copies of a volume of Windows Server 2025 that was in use, read from
  the device: State says so for all, and no file has a wrong content. The
  dirty flag was not set on them.
- Files that Windows itself compressed, on both systems: `compact /exe` with
  its four methods and `Dism /Apply-Image /Compact`, 15 files each. All
  have the right contents. A part of one volume is a
  [fixture](../tests/fixtures/disk/ntfs-windows.ranges.gz), made by
  [ntfs_windows.py](../research/disk-fixtures/ntfs_windows.py).
- ext2, ext3 and ext4 volumes that a Linux kernel wrote, one of them copied
  while it was mounted, and an NTFS volume that ntfs-3g wrote. Contents,
  sizes, times, modes and link targets equal what Linux says.
- 51 ext volumes made with e2fsprogs 1.47.2, with the defaults of `mke2fs`
  and with its options for the layout one by one, and 39 NTFS volumes made
  with mkntfs and libntfs-3g 2022.10.3. Names, types, times, link targets
  and contents equal the folder they were made from, and on ext also what
  `debugfs` reads.
- The images of Rocky Linux 9 and 10 with LVM, and of Fedora 44 and openSUSE
  Tumbleweed for clouds, whose hashes were checked with the published ones. Every
  item on the XFS and Btrfs volumes in them, about 38,000 on the largest, equals
  what Linux shows of the mounted volume: names, types, modes, times, link targets,
  hard links and contents. The systems were not started.
- XFS volumes of version 5 with blocks of 1 and 4 KiB, folder blocks of up to 64
  KiB and inodes of 512 bytes and 2 KiB, one of version 4 from Linux 7.0, and
  Btrfs volumes with each checksum, compression and node size from 4 to 64 KiB, all
  filled by Linux with a file tree, fragmented files and names of every kind.
- Btrfs over four devices in the profiles RAID0, RAID1, RAID10, RAID1C3, RAID5 and
  RAID6, and one LVM volume of every kind, with the hashes that Linux 7.0 gave.
- Not compared with another system: files over 4 GiB that Windows
  compressed, NTFS before version 3.1, revision 0 of ext as an old kernel
  wrote it, attribute lists of the master file table and files of cloud
  stores. Changed or built samples cover them.

## Virtual disks (#107)

**Logical disk.img** is the disk the guest sees, including empty sectors.
Extract this entry for a flat copy or open it to select a partition.
**Open As → Raw disk image** instead exposes the original container,
including its own headers and allocation tables. Neither operation mounts
a disk, boots a guest or runs a converter.

| Format | Usable in ArcForge | Outside that subset |
| --- | --- | --- |
| Raw | The original byte range of a recognized disk, partition table or file system. No filename assumption. | Arbitrary files without a disk signature. |
| VirtualBox VDI | Standalone 1.1 fixed and dynamic base disks. Unallocated and explicitly empty blocks read as zeros. | Differencing, undo and extra per-block headers. |
| VMware VMDK | Sparse, stream-optimized and flat disks, in one file or split (`monolithicSparse`, `streamOptimized`, `monolithicFlat`, `twoGbMaxExtentSparse`, `twoGbMaxExtentFlat`), and the `vmfs` and `vmfsSparse` disks of ESX servers. The descriptor is in the file or in one of its own. A disk with a parent. | SESPARSE extents, and descriptors that stand for a physical disk. |
| VHD | Version 1.0 fixed disks and dynamic base disks with a sector bitmap. | Differencing disks and parent locators. |
| VHDX | Clean version 1 base disks, fixed or dynamic. The logical sector size (512 or 4,096 bytes) travels with the guest. | Active logs, partially present blocks and parent disks. |
| QCOW | Version 1 with plain and compressed clusters, also with a backing file. | Encrypted images. |
| QCOW2 | The active disk of versions 2 and 3: plain, zlib and Zstandard clusters, extended L2 entries, reference counts of 1 to 64 bits, backing files and an external data file. Info names the snapshots and says when the image was not closed cleanly. | Encrypted images. The disks of the snapshots. |
| Xen XVA | The ordinary TAR reader can list the individual members. | No guest disk view. A chunk sequence needs independent ordering, gap and digest checks before it can become a logical disk. |

All implemented cases use the portable `disk-images-rs` reader. The
[remaining formats and variants](https://github.com/stokaro/arcforge/issues/6)
include the rightmost column.

The run map stores adjacent data as ranges and empty space as lengths.
Opening a partition reads its table through that map. It does not create
a temporary guest image. A compressed cluster is decoded when something in it
is read, and the last ones stay in memory. Extracting a full logical disk
still writes and counts every byte, including zeros. Header or allocation
checks alone cannot establish that the guest data is intact. **Test** returns
`unverified` for these disks. **Hash** computes a digest of the guest bytes.

Warnings that put the contents in doubt go along with the data: that QEMU marked
an image as corrupt, that a VMDK disk was not closed, that the backup of a GPT was
read. The partitions and files inside the disk show them with the name of the
image, and the report of an extraction repeats them.

The tables of an image say what is on the disk. Reference counts are for
programs that write: when they do not match the tables, or when QEMU marked
the image as corrupt, the disk opens with a warning. An image is damaged when
its tables contradict each other or lead outside the file. When the two copies of
the grain tables of a VMDK disk are different, ArcForge reads the first one and
says so. A compressed grain that says it belongs to another place is damaged.

### Disks in several files

ArcForge finds the other files of a disk by the names in the image:

| Image | Other files |
| --- | --- |
| VMDK descriptor | The extents of a split or flat disk, `disk-s001.vmdk` or `disk-flat.vmdk`. |
| VMDK with a parent | The parent disk. Its identifier must be the one that the image has. |
| QCOW and QCOW2 | The backing file, a raw image or an image of any format in the table above, and the data file. |

A file must be in the folder of the image that you open, or below it. Links
are not followed. When a file is missing, the alert names it, and **Choose
File…** or `--sidecar base.qcow2=PATH` gives it from elsewhere. ArcForge never
shows zeros in place of a file that is missing. A disk can be based on up to 64
others, and one that leads back to itself is refused. All of this follows the
rules of the
[shared source resolver](architecture.md#sources-detection-and-nesting).

An image often has a path to another folder, such as
`/var/lib/libvirt/images/base.qcow2` or `../templates/base.qcow2`. An image and
its base are often copied into one folder, so ArcForge takes the `base.qcow2`
beside the image. It can be another file with the same name, so:

- A warning says which path the image has and which file was used. The list,
  Info, the JSON output and the report of an extraction have it, also for the
  partitions and files inside the disk.
- When the path is relative and leads to another file that exists, ArcForge
  does not guess. It asks for the file, as for a missing one. It only looks
  whether the file is there, on this computer, and does not read it.
- ArcForge does not look at an absolute path, because that could open a
  connection to another computer.
- When the file beside the image is the image itself, as for `vm1/disk.qcow2`
  on `../templates/disk.qcow2`, ArcForge asks for the base.
- When several images of a chain have one name, the plain name stands for the
  first one that is asked for. The next one is asked for by its path:
  `--sidecar ../templates/disk.qcow2=PATH`.

QEMU can store a name with options, `json:{…}`. ArcForge reads the format, and
the `offset` and `size` of raw data. An option that it does not know is named
and the disk does not open, because the option can change the data. The same is
true of a base in a format that ArcForge does not read, such as QED or
Parallels.

An image inside an archive finds its files in that archive, also in another
folder of it. When there is no file at the path that the image names, the one
beside the image is used, with the same warning. Of several members with one name
the last one counts, as for `tar`.
The disk of an OVA appliance opens from the OVA file:

```sh
afc list Station.ova
afc list Station.ova --inner 1 --inner 0 --inner 0
```

All files of a disk are read as one source, so a change to any of them ends
the document. Moving the image to the trash after an extraction takes the
extents of a split disk along, and leaves the disk that an image is based on.

### Reproduce the virtual disk checks

[virtual.py](../research/disk-fixtures/virtual.py) converts an 8 MiB disk
with a known first partition and a nonempty last sector into ten variants.
It stabilizes creation fields and converts each result back with QEMU
11.0.3. Every byte must match. The conformance cases compare the same
guest digest after reading and exporting each disk. For 4 KiB VHDX, the
additional test uses 256 as the start sector. Export through 7-Zip 26.02
and partition inspection with `sfdisk --sector-size 4096` confirmed that
layout. QEMU did not open that additional variant.

```sh
python3 research/disk-fixtures/virtual.py samples-vm tests/fixtures/disk/journal.img.gz
cargo test --locked --all-features -p arcforge-core --lib -- source::tests::virtual_disks::
cargo test --locked --all-features -p arcforge-cli --test archive -- the_virtual_disk_exports_one_file
```

[linked.py](../research/disk-fixtures/linked.py) makes the disks with
compressed clusters, snapshots, other widths of reference counts, a chain of
three levels, a data file, split and flat extents, a parent, an ESX snapshot
and an OVA file, with QEMU 10.0. QEMU reads each of them back, and the
[record](../tests/fixtures/disk/linked/linked.json) has the digest of what it
reads. The script writes two forms itself, because QEMU reads them and does
not write them: a stream with its grain directory at the end, as VMware tools
make it, and the sparse extent of an ESX server.

```sh
python3 research/disk-fixtures/linked.py linked tests/fixtures/disk/journal.img.gz
cargo test --locked --all-features -p arcforge-core --lib -- source::tests::linked_disks::
```

The CLI test opens the QCOW2 version 3 example, takes the entry ID of
**Logical disk.img** and then **Partition 1.img**, and extracts only
**Documents/Field notes.txt** from FAT12. It checks the recovered bytes,
the three layer identities and the unchanged source file.

References include the [QCOW2 format](https://www.qemu.org/docs/master/interop/qcow2.html),
the Virtual Disk Format 5.0 note of VMware for VMDK
and the [VHD specification](https://www.microsoft.com/en-us/download/details.aspx?id=23850).

## DMG images (#116)

Open a supported DMG and choose **Logical disk.img**. Browse the partition
table or file system as a nested archive. You can also export the whole
logical disk. **Open As → Raw disk image** keeps the encoded sectors and
trailer. Opening a DMG never mounts it, runs a helper or requires administrator
privileges.

| macOS format | Accepted chunks |
| --- | --- |
| UDRO | Stored bytes |
| UDZO | zlib |
| UDBZ | bzip2 |
| ULFO | LZFSE v2, LZVN and literal blocks |
| ULMO | XZ |

The portable reader accepts single-segment UDIF version 4 files with one
data fork, an XML resource list and CRC-32 checksums. Stored runs and
skipped sectors may appear alongside compressed chunks. Skipped sectors
read as zeros. The reader checks the block tables when opening the image,
then checks the data fork and each table's allocated bytes while reading
the disk. The checksums exclude skipped sectors and cannot establish who
created the file.

A compressed chunk may use at most 8 MiB each for input and output.
The resource list may use at most 8 MiB. Other limits, including the
decoder's memory allowance and the time budget, still apply. Opening the
logical disk keeps only allocated sectors in a temporary file. The
[UDZO sample](../tests/fixtures/disk/udzo.dmg) uses 20,480 temporary
bytes for a disk of 2,523,136 bytes. A nested partition keeps the original
source check. A failed decode releases the temporary allocation and still
counts the output it produced.

`hdiutil create` on macOS 27 writes images that differ from the converted
samples: the one segment is numbered 0 of 0, the data fork has no checksum
of its own, chunks are stored out of order with unused bytes between
them, and zero runs (type 0) appear next to free sectors (type 2). Such
an image opens when no two chunks share a byte; the block checksums still
cover every chunk and every zero run, and free sectors stay outside them.

Segmented images, sparse images, ADC, legacy resource forks and
unsupported layouts remain outside this subset. ArcForge never guesses
a password or opens a neighboring segment. An HFS+ or APFS partition
opens as described in [Apple file systems](#apple-file-systems-117); an
unsupported inner file system still allows exporting the logical disk or
a recognized partition. [File system coverage](#file-systems-108) is
tracked separately in [#6](https://github.com/stokaro/arcforge/issues/6).
Building release DMGs is a separate [packaging step](decisions/macos-dmg.md).

### Encrypted images (#1230)

An encrypted DMG asks for its password and then opens like any other. Info
shows the cipher. `afc` takes the password with `--ask-password` or
`--password-stdin`. A wrong one is refused before any of the data is read,
because the key in the header has a mark that only the right password gives.

| Part | Accepted |
| --- | --- |
| Data | AES-128 or AES-256 in CBC mode. Each block of 512 bytes to 32 KiB has a vector of its own, the HMAC-SHA-1 of its number. |
| Key | Derived from the password with PBKDF2 and HMAC-SHA-1. It protects the key of the data with AES-192 (macOS 26 and later) or Triple DES (macOS 15 and earlier). |
| Inside | A UDIF image as above, or the disk itself, which is what an image that can be written has. |

ArcForge decrypts the blocks that it reads, when it reads them. Partitions of
an image that can be written are read where they are. Opening the disk of a
compressed image keeps its allocated sectors in a private temporary file, as
without encryption.

An image that can be written has no checksum. AES-CBC does not show a change
of the data either, so ArcForge cannot tell whether such an image is damaged.

An image that only a certificate opens and a sparse image are refused. So is a
key that takes more than 67 million iterations, which would be over a hundred
times what `hdiutil` uses. Sparse bundles and the first version of the format
(Mac OS X 10.3) are not recognized.

The tests read images of `hdiutil` from macOS 15 and macOS 27, with generated
files in them:

```sh
mkdir -p src/Documents && printf 'Field notes\n' > "src/Documents/Field notes.txt"
seq 1 2000 > src/numbers.txt
# encrypted-des-zlib.dmg.gz, macOS 15
printf 'Field-Notes-1' | hdiutil create -stdinpass -srcfolder src -volname Field \
  -layout NONE -fs HFS+ -format UDZO -encryption AES-128 des-zlib.dmg
# encrypted-aes-lzfse.dmg.gz, macOS 27
printf 'Пароль é ключ' | hdiutil create -stdinpass -srcfolder src -volname Field \
  -layout NONE -fs HFS+ -format ULFO -encryption AES-256 aes-lzfse.dmg
# encrypted-certificate.dmg.gz, macOS 15, with a certificate made for it
hdiutil create -srcfolder src -volname Field -layout NONE -fs HFS+ -format UDZO \
  -encryption AES-256 -certificate cert.cer certificate.dmg
cargo test --locked -p arcforge-core --all-features --lib -- encrypted_dmg
```

### Reproduce the DMG checks

The [generator](../research/disk-fixtures/udif.py) used DiskImages on
macOS 27.2.1 to convert a partitioned FAT12 disk into five images.
It fixes variable identifiers, verifies the images with `hdiutil`, and
compares the output of the inverse conversion with every original sector.
The packaged CLI checks the logical bytes against the original disk on
each test target. The CLI test also follows the two inner selections
and extracts only **Documents/Field notes.txt**.

```sh
python3 research/disk-fixtures/udif.py dmg-check tests/fixtures/disk/journal.img.gz
for name in udro udzo udbz ulfo ulmo; do
  cmp "dmg-check/$name.dmg" "tests/fixtures/disk/$name.dmg" || exit 1
done
cargo test --locked -p arcforge-core --all-features --lib -- source::tests::udif::
cargo test --locked -p arcforge-cli --all-features --test archive -- the_dmg_exports_one_file
```

The [UDIF field guide](https://old-file-viewer.bobpritchett.com/docs/udif-dmg-format/)
and [block map overview](https://omniviewer.org/s/dmg/inside-a-dmg-the-koly-trailer-and-block-maps.html)
describe the layout. The five round trips define the subset tested here.

## Compressed file systems (#118)

Open a CramFS or SquashFS file directly or select its partition and use
**Open as Archive**. A file can share compressed bytes with a neighbor.
Extracting one file produces only its contents. ArcForge reads the whole
shared block and counts the other bytes as discarded work. The inspector
omits the packed size when that space cannot be attributed to one file.

| Image | Layout | Integrity and limits |
| --- | --- | --- |
| CramFS | Version 2 in either byte order, 4 KiB pages, sorted directories, standard block pointers, zlib. | Opening checks CRC-32 over the declared image including data. Each page must decode to its declared length. No boot prefix, holes flag or extended pointers. |
| SquashFS | Version 4.0 with gzip, xz (also with its filters for programs), zstd, lzo, lz4 or lzma, blocks from 4 KiB to 1 MiB, sparse runs, shared fragments, and links and special files. Images of squashfs-tools and of squashfs-tools-ng. | Check inode, directory, ID and fragment references. Stored blocks have no checksum. Versions 1 to 3 are named and not read. |

Info shows the compressor of a SquashFS image, the options that it was given,
and the extended attributes of each file. Extraction does not write the
attributes. A damaged attribute table is a warning and leaves the files
readable. A name that is not UTF-8 is shown with `�` for each byte that cannot
be read.

An AppImage is a program with a SquashFS image behind it. It opens as the
program, and **Open As → SquashFS volume** shows the files. On the command
line, `afc list Tool.AppImage --open-as squashfs`.

The portable reader uses the same block decoder and traversal limits on
all three desktops. Small files that follow each other often share a
compressed block, which is decoded once for them. The LZO decoder is
ArcForge's own, written from the
[description of the stream](https://docs.kernel.org/staging/lzo.html). Metadata expansion, output bytes, scratch space and
bytes decoded for another file count toward the corresponding budgets.
The CramFS checksum consumes read time and a temporary buffer. Listing
a large file does not use up the metadata allowance on its contents.
Links follow the extraction [link policy](zip-browser.md#links): one to an
absolute path is written as a relative link to the same place in the destination. ArcForge shows devices, sockets
and FIFOs without creating any of them. Ownership and mode bits are
informational. A name with a colon or a backslash is written as it is on
macOS and Linux. Windows cannot hold it, so extraction writes `_` for each of
them there.

The [Linux SquashFS overview](https://docs.kernel.org/filesystems/squashfs.html),
[SquashFS format notes](https://dr-emann.github.io/squashfs/) and
[Linux CramFS overview](https://docs.kernel.org/filesystems/cramfs.html)
describe the layouts. The remaining variants are outside the
[format coverage in #6](https://github.com/stokaro/arcforge/issues/6).
ArcForge never invokes a mount helper or another archive manager.

### Reproduce the compressed volume checks

[squashfs.py](../research/disk-fixtures/squashfs.py) makes one image for each
compressor, one with options, one with extended attributes, one with the XZ
filters of five processors, an empty one and two with squashfs-tools-ng. `unsquashfs` 4.6.1 reads each of them back.

```sh
python3 research/disk-fixtures/squashfs.py squashfs
cargo test --locked -p arcforge-core --all-features --lib -- source::tests::filesystems::squashfs::
```

The [generator](../research/disk-fixtures/compressed.py) uses
`mksquashfs` and `unsquashfs` 4.7.5, plus `mkfs.cramfs` and
`fsck.cramfs` from util-linux 2.42.2 with `fakeroot` for ownership.
It reads the hierarchy back and compares every regular file. Additional
images include a symbolic link, a FIFO, two names for one inode, a
directory spanning multiple metadata blocks and a compressed fragment
followed by sparse and stored data. The packaged CLI compares file
digests in both CramFS byte orders and three SquashFS layouts.

```sh
python3 research/disk-fixtures/compressed.py volume-check
for file in volume-check/*; do
  cmp "$file" "tests/fixtures/disk/${file##*/}" || exit 1
done
cargo test --locked -p arcforge-core --all-features --lib -- source::tests::filesystems::compressed::
afc list tests/fixtures/disk/fragment.sqfs --json
afc extract tests/fixtures/disk/little.cramfs --entry 0 --output selected
```

## Apple file systems (#117)

Open an HFS, HFS+, HFSX or APFS image directly, or select its partition
in a DMG, a GUID partition table or an Apple partition map and use
**Open as Archive**. ArcForge reads the volume without mounting it, on
every desktop.

| Volume | Read | Refused or left out |
| --- | --- | --- |
| HFS (Mac OS Standard) | The catalog and the extents overflow file. Names are Mac OS Roman, shown in Unicode as stored. Times are the local time of the Mac that wrote them, as HFS keeps no time zone. Each file shows its type and creator codes and whether it is locked. An HFS volume that wraps an HFS+ volume, as Mac OS 8.1 to 9 wrote them, opens as the HFS+ volume. | A volume that was not unmounted cleanly or is marked inconsistent. Names in other Mac OS scripts, such as Japanese, are read as Mac OS Roman. |
| HFS+ and HFSX | The catalog, the extents overflow file for fragmented forks, and the attributes file. A hard link shows the file behind it. A folder hard link, as Time Machine makes, stays visible and is not followed. The private folders and the journal files stay hidden, as in Finder. | A volume that was not unmounted cleanly, has journal transactions that were not written, or is marked inconsistent. |
| APFS | The newest valid checkpoint, the container and volume object maps, and each file-system tree. Every volume of a container is a folder named after it; a single volume is the root. Hard links, sparse files and holes. | Encrypted and sealed volumes are listed as items that were not read, with the reason; a single such volume refuses the image. Fusion containers and checkpoints kept in a tree. The files are the current ones; [snapshots](#apfs-snapshots-979) have a view of their own. |

Apple file compression (decmpfs) is decoded on HFS+ and APFS: zlib,
LZVN and LZFSE data kept in the attribute or in 64 KiB chunks in the
resource fork. A file's resource fork, Finder info and extended
attributes become an AppleDouble member `._name` beside it, byte for
byte as `ditto` writes it on macOS 27, with an empty attribute header
when there are no extended attributes. Extraction on macOS applies it as the file's own
metadata; elsewhere **Keep** writes the `._name` file. The private
`com.apple.system.*` attributes and the decmpfs header are not copied.

An unreadable member stays in the listing with a **Not read** detail.
An unknown Apple compression type affects only the file that uses it.
An empty attribute name, a name longer than 127 bytes or an AppleDouble
member of 4 GiB or more prevents only the synthetic `._name` file from
being built. The data fork remains available. Preview and direct reads
return the reason. Folder views retain the name and source entry without
a payload ID. Extraction skips that entry with `not_read`, preserves
other files and never writes an empty substitute. Damaged trees, invalid
compression headers, failed checksums and exhausted budgets still stop the
operation.

Opening checks every B-tree node's kind, level and record offsets and the
counts its header keeps; on APFS also each object's Fletcher-64 checksum,
type and transaction. Every catalog record or inode must be reached from
the root folder, and HFS and HFS+ folder valences, the file and folder
counts of an HFS volume, and APFS link and child counts must match the
entries found. HFS and HFS+ extents must lie in allocated blocks.
Neither file system keeps a checksum of file contents; a compressed
chunk that does not decode fails the read. HFS+ names are stored
decomposed (NFD) and APFS names as written, and ArcForge shows each as
stored. A slash in an HFS or HFS+ name is shown as a colon, as macOS
shows it.

[Data Organization on Volumes](https://developer.apple.com/library/archive/documentation/mac/Files/Files-99.html)
in Inside Macintosh: Files,
the [HFS Plus volume format](https://developer.apple.com/library/archive/technotes/tn/tn1150.html)
and the [Apple File System Reference](https://developer.apple.com/support/downloads/Apple-File-System-Reference.pdf)
describe the layouts.

### Reproduce the Apple file system checks

The [generator](../research/disk-fixtures/apple.py) runs on macOS 27.2.1.
It builds one source folder with a hard link, a symbolic link, a resource
fork, Finder info, extended attributes and a non-ASCII name, makes an
HFS+, an HFSX and an APFS image of it with `hdiutil`, then adds a
fragmented file and three files copied with `ditto --hfsCompression`.
Finally it mounts each image read-only and records what macOS reads from
every file and the AppleDouble files `ditto` writes for their metadata in
[apple-filesystems.json](../tests/fixtures/disk/apple-filesystems.json).
The tests and the conformance manifest compare ArcForge with that record.
A further image holds an APFS container with two plain volumes and an
encrypted one, stored as its first 7 MiB, and two compressed DMGs made
with `hdiutil create -srcfolder` hold a GUID partition map with an APFS
or HFS+ partition.

7-Zip 26.02 extracts the same bytes, resource forks and attributes from
the three volumes, except that it shows an HFS+ hard link as an empty
file and its data under `[HFS+ Private Data]`.

macOS no longer writes or reads HFS volumes, so the
[HFS generator](../research/disk-fixtures/hfs.py) runs on Debian 12 with
hfsutils 3.2.6. It writes a volume with folders, a resource fork, type
and creator codes, a custom icon flag, a locked file, Mac OS Roman names
and a file with eight extents, and a second volume with a slash and the
Apple logo in its names, which Windows cannot extract. hfsutils (as
MacBinary) and the Python reader machfs 1.3 each read every file; the
two must agree on the data and resource forks, the type, creator and
Finder flags, and the record
[hfs-standard.json](../tests/fixtures/disk/hfs-standard.json) keeps what
they read. 7-Zip does not read HFS volumes. The generator also puts the
HFS+ sample inside an HFS wrapper, and 7-Zip extracts the same files
from the wrapped and the bare volume. Both runs of the generator give
the same images, byte for byte.

```sh
python3 research/disk-fixtures/apple.py apple-check   # on macOS
python3 research/disk-fixtures/hfs.py hfs-check --hfsplus tests/fixtures/disk/hfsplus.img.gz   # on Debian 12
cargo test --locked -p arcforge-core --all-features --lib -- source::tests::filesystems::apple:: source::tests::filesystems::hfs::
cargo test --locked -p arcforge-core --all-features --lib -- source::tests::udif::dmgs_that_hdiutil_creates
afc list tests/fixtures/disk/apfs.dmg --inner 0 --inner 0
```

## APFS snapshots (#979)

macOS keeps snapshots of an APFS volume for Time Machine and before
updates. Info shows how many a volume has. Choose **Open As → APFS
snapshots** on the container to list them, also when it is a partition or
the disk inside a DMG. Each snapshot is an image named after it, in a
folder per volume when the container has several. Open one to browse,
preview and extract the files as they were at that time.

An extracted snapshot image is a copy of the whole container in which only
that volume is listed and is marked to go back to the snapshot. It is as
large as the container. macOS mounts it, read-only or for writing. The
first mount for writing goes back for good and removes the later snapshots
from the copy. ArcForge never changes the source image.

The copy keeps every block of the source. Newer files and the other volumes
in it are hidden, not erased, and special tools can recover them. Info and
the extraction report say so. To pass on files from a snapshot, open the
snapshot and extract the files, not the image.

A snapshot that is damaged or half removed stays in the list as **Not
read**, with the reason, and the others open. So does one volume of several
when it is encrypted or sealed, or when its list of snapshots is damaged. The view is offered only
when a volume that ArcForge reads has snapshots.

On the command line, name the view for the file or for the entry that
holds the container:

```sh
afc list disk.img --open-as apfs-snapshots
afc list tests/fixtures/disk/apfs-snapshots.dmg --inner 0=apfs-snapshots --inner 0
```

### Reproduce the snapshot checks

Only programs with an Apple entitlement can create a snapshot, so the
[generator](../research/disk-fixtures/apfs_snapshots.py) lets Time Machine
do it. That also makes a snapshot of the Mac's own disk: run it in a
disposable VM.

```sh
python3 -B scripts/macos_test_vm.py run 27 --put research/disk-fixtures \
  --get out:. -- 'cd disk-fixtures && python3 -B apfs_snapshots.py ../out'
```

On macOS 27.3 it mounts every snapshot with `mount_apfs -s` and records the
files in
[apfs-snapshots.json](../tests/fixtures/disk/apfs-snapshots.json). It then
builds the image of each snapshot on its own, runs `fsck_apfs` on it and
mounts it read-only and for writing. It records the image's SHA-256 only
when macOS reads the files of the snapshot both times. The tests require
the same bytes from ArcForge. The set has one container with two snapshots,
bare and in a DMG, and one with two volumes.

```sh
cargo test --locked -p arcforge-core --all-features --lib -- source::tests::filesystems::apfs_snapshots::
```

## File systems and images that ArcForge names (#1106)

ArcForge does not read these, and says what they are instead of "not an archive",
for a file as well as for a partition of a disk:

- EROFS, F2FS, ReiserFS, Reiser4, JFS, NILFS2, Minix, UFS, romfs, JFFS2, UBIFS and
  UBI images
- Linux swap space and LUKS volumes
- Android sparse and boot images, U-Boot images and device trees
- CHD, EnCase (E01), QED and Parallels disk images

A magic number has two to eight bytes, and other data can have them by accident. So
each name needs a second sign: a checksum, a size that fits, or a field that repeats
what is known. The [generator](../research/disk-fixtures/unread.py) makes the samples
with the program that usually writes each kind. Reiser4 has no sample.

## Optical images (#106)

Open an `.iso` file, or another file that holds an ISO 9660 or UDF
volume, to see the files on the disc. ArcForge reads the volume
descriptors at byte 32,768 itself. It does not mount the image and needs
no administrator rights. A hybrid image that also starts with an MBR, GPT
or Apple partition map opens its file system first; choose the
[partition table](#hybrid-images-and-boot-images-1103) in **Open As** to see
the partitions instead.

| Volume | Read | Not read |
| --- | --- | --- |
| ISO 9660 | Level 1 to 3 names, Joliet (UCS-2 levels 1 to 3), the ISO 9660:1999 descriptor, Rock Ridge (SUSP 1.12, RRIP 1.09 and 1.12): long names, modes, owners, times, symbolic links, devices, FIFOs, sockets and relocated deep directories. zisofs files of both versions with zlib (Rock Ridge `ZF`), files that span several directory records, and 512, 1024 and 2048 byte logical blocks. An image of a later session that was made for another place of the disc. | Interleaved files, Rock Ridge sparse files and zisofs files with another method are marked **Not read**. Associated files are skipped with a warning. |
| UDF | Revisions 1.02, 1.50, 2.01, 2.50 and 2.60 with 512 to 4096 byte blocks. Type 1 partitions and the 2.50 metadata partition with its mirror. Short, long and embedded allocation descriptors, continuation extents, unrecorded extents as zeros, symbolic links, hidden files and Unicode names. | Virtual (VAT) and sparable partitions, ICB strategy 4096, extended allocation descriptors and named streams. |

ArcForge picks one directory tree, in this order: Rock Ridge when the
root has its `SP` entry and a root child has an `NM` name, then Joliet,
then the ISO 9660:1999 tree, then the plain names. The inspector names
the tree in **Names** and lists the extensions found. A Rock Ridge name that
is not UTF-8, as on many old discs, is shown in a provisional encoding; choose
the right one under [filename encoding](filename-codecs.md).

Rock Ridge has no more than eight levels of folders, so a writer moves deeper
ones to a folder such as `rr_moved`. ArcForge shows them in their real place. The
helper folder is left out when it has nothing else in it, and **Moved folders** in
Info says so.

### Discs with several file systems (#1104)

A disc can have more than one file system for the same files. ArcForge shows one
of them, Info names the others, and **Open As** offers them (`iso9660`, `udf`,
`hfs`, `hfsplus`).

- A disc for Mac and PC opens as ISO 9660, which is what most programs show. The
  HFS volume has the types, creators and resource forks of the files.
- A bridge disc with Rock Ridge names opens as ISO 9660. The UDF tree of
  genisoimage has the shorter Joliet names, and each symbolic link is an empty
  file there. A warning names a file that only UDF has.
- Any other disc with UDF opens as UDF, unless that has no top folder that can be
  read.

ISO 9660 has 32 bits for the size of a file in one part. `genisoimage
-allow-limited-size` stores only these bits of a larger size, and `hdiutil
makehybrid` stores the largest number that fits. So the size in that tree is too small
without a sign, and UDF has the right one. ArcForge compares the
two. A file that starts at the same place in UDF and is larger there by a multiple of
4 GiB, or than the largest size, gets its data and size from there, also with `--open-as iso9660`, and Info says
so. Any other difference is no sign of a lost part: xorriso changes the files of a
bridge disc in the ISO tree and leaves the old ones in UDF, so the file of ISO 9660
stays. When the data cannot be taken from UDF, as for a file that zisofs compressed,
the file is **Not read** and names `--open-as udf`. When
the UDF tree is damaged, a warning says so and names the files that can be cut:
those with the largest size, or with more than 4 GiB of free space behind their data.

### Permissions of a disc (#1140)

Rock Ridge and UDF record the permissions of files and folders, and an extraction
gives them like those of a TAR: set-ID and sticky bits never. The list and Info show
what the disc says.

`mkisofs -r`, with which most Linux discs are made, records that nobody can write to
anything, and gives every file to root. The UDF of genisoimage does the same with one
mode for all files. That describes a disc. It does not say that somebody wanted a file
to be read-only. This is what other programs make of it:

| File on the computer | On the disc with `-R` | On the disc with `-r` | bsdtar 3.7.4 and 7-Zip 25.01, from `-r` | Mounted by macOS, from `-r` | ArcForge, from `-r` |
| --- | --- | --- | --- | --- | --- |
| `0644` | `0644` | `0444` | `0444` | `0444` | `0644` |
| `0600` | `0600` | `0444` | `0444` | `0444` | `0644` |
| `0444` | `0444` | `0444` | `0444` | `0444` | `0644` |
| `0755` | `0755` | `0555` | `0555` | `0555` | `0755` |
| Folder `0755` | `0755` | `0555` | `0555`, 7-Zip `0755` | `0555` | `0755` |

The other programs leave files that their owner cannot change or save. ArcForge decides
by the whole disc. When no file or folder has a write permission for anybody, the owner
of the extracted files gets it, and Info says so under **Permissions**. A single write
permission on the disc shows that the modes are those of the files, as with `-R`. Then a
file with `0444` stays read-only, as with the other programs.

A system without owners writes -1 for user and group in UDF, and its permissions stand
for nothing. Files of such a disc get the usual permissions of new files, as those of an
ISO without Rock Ridge do. No disc that Windows wrote was compared.

### Damaged and cut images (#1104)

An image that ends too early, such as a download that stopped, lists its files
when the folders are there; most writers put them first. A file whose data is
missing is marked **Not read**, the others are read, and a test does not pass.
What is wrong with one file or folder is said there and does not hide the rest.
Rock Ridge data in front of a damaged entry is kept. A link whose target is damaged
is **Not read**, and so is a file whose data zisofs compressed when the disc does not
say how any more.

Opening checks the descriptor tags, their checksums and CRCs, the
descriptor locations and every extent against the image length. A
directory that leads back to one already listed is not read again. Listing is
iterative, and each name and path counts toward the metadata budget, so
deep trees end at that limit instead of exhausting the stack. ISO 9660
has no data checksums. UDF checks only its descriptors. A zisofs block
must decode to its declared length. Modes, owners and times are
information; extraction uses the common link policy, skips devices,
sockets and FIFOs, and leaves privileged modes alone.

ECMA-119 (ISO 9660), ECMA-167 and the OSTA
[UDF 2.60 specification](http://www.osta.org/specs/pdf/udf260.pdf)
describe the layouts. ISO creation stays unavailable until a writer has
its own decision record.

### Discs with several sessions (#1135)

A disc can be written several times. Each session has a list of all files, also of the
ones in the earlier sessions that are still there, and the image of the whole disc has
the sessions one after the other. An operating system mounts the last one, and ArcForge
opens it as well. Most programs that read images show the first one.

**Open As > Earlier disc sessions** (`--open-as disc-sessions`) lists the disc as it was
after each session before the last one. Each entry opens with its files:

```sh
afc list disc.iso --open-as disc-sessions
afc extract disc.iso --inner 0 --open-as disc-sessions --output before
```

- A session is taken when its top folder is at the place that its descriptor names,
  counted from the start of the disc. When it is not there, as in a cut image, the
  session before it opens, with a warning.
- A session can be written without the files of the earlier ones. When the last one has
  no data in front of its own start, a warning says how to open the others.
- An ISO image behind another one, as in a partition of its own, counts from its own
  start and is no session. Info has its place.
- UDF belongs to the first session, so a disc with several opens as ISO 9660.
- In a CUE sheet, an NRG or an MDS image each session has a track of its own. The last
  data track has the files of all of them. A track can also hold several sessions, as in
  a sheet with one track.
- A copy can leave out the sectors between two sessions. Raw sectors have their place on
  the disc, and a track starts at the place that its first two sectors agree on. An ISO
  image that was not made for that place counts from its own start.
- xorriso can write sessions to a medium that is overwritten, such as a hard disk. It
  puts the newest list at the start, which is the one that opens. The earlier sessions of
  such an image are not offered.
- An image of one later session alone names the files whose data is not in it.

[sessions.py](../research/optical-fixtures/sessions.py) makes the samples with
genisoimage and xorriso.

### Hybrid images and boot images (#1103)

An ISO image for a USB stick has partition tables for the firmware of a PC or
a Mac beside its file system. **Open As** offers the ones that the image has:

| View | Shows |
| --- | --- |
| `gpt`, `mbr`, `apm` | The partitions of that table. They share their data with the ISO file system, so they can overlap, and the first one of an MBR is often the whole image. Open the EFI partition to see its files. |
| `el-torito` | The images that a computer starts from the disc, with the platform, the emulation and how much is loaded. |

The El Torito catalog says where a boot image starts, and for most images not
how long it is. ArcForge takes the length of the file or partition at the same
place, or of the FAT volume that starts there. Otherwise it shows the part that a
computer loads, and says so in the list and in the report of an extraction.

The other file systems of a disc are views, too: see [discs with several file
systems](#discs-with-several-file-systems-1104).

A partition or a boot image that goes on behind the end of a cut image is listed
as **Not read**. The partition of a hybrid image that is the whole disc often ends
with a cylinder. When only that padding is missing, the partition is read, with a
warning.

```sh
afc list live.iso --open-as gpt
afc extract live.iso --open-as el-torito --output boot
```

The images for the tests come from xorriso and grub-mkrescue through
[tables.py](../research/disk-fixtures/tables.py). They keep the layout of
these tools and no code of a boot loader. One more is from `hdiutil
makehybrid -iso -joliet -hfs`, the hybrid form that macOS writes, through
`optical.py hybrid`. macOS puts a zero byte behind a Rock Ridge entry of an odd
length; ArcForge skips it.

### Reproduce the optical checks

The [generator](../research/optical-fixtures/optical.py) writes one tree
with several tools. In Debian trixie, xorriso 1.5.6 writes plain ISO 9660,
Rock Ridge with Joliet, a relocated deep directory and zisofs files, and
genisoimage 1.1.11 writes the UDF 1.02 bridge image. `optical.py writers` adds
images of bsdtar and makefs, a disc for Mac and PC, a session for sector 1000 of
a disc, zisofs2 files, a bridge disc with zisofs files and KOI8-R names, and reads them back with xorriso or
isoinfo. `optical.py modes` writes the discs for the permissions and prints what bsdtar, 7z and
a mounted disc make of them. On macOS, `hdiutil
makehybrid` writes Joliet and UDF 1.02 and 1.50 images, and `newfs_udf`
formats UDF 2.01, 2.50 and 2.60 volumes that the system driver fills
through a temporary mount. [large.py](../research/optical-fixtures/large.py)
makes a `makehybrid` disc of 9 GB with files over 4 GiB and keeps only its blocks
that are not zero. The checks then read every image with another
reader and compare paths and bytes: bsdtar 3.7.4 for ISO 9660,
[libudfread](https://code.videolan.org/videolan/libudfread) 1.1.2 for
UDF 1.02 to 2.01 (through the small [lister](../research/optical-fixtures/udfls.c)),
and a read-only macOS mount for UDF 2.50 and 2.60, whose metadata
partition libudfread cannot read.

```sh
# Debian trixie with xorriso, genisoimage, libarchive-tools and libudfread-dev
python3 research/optical-fixtures/optical.py linux optical-out
python3 research/optical-fixtures/optical.py writers writers-out
python3 research/optical-fixtures/optical.py pack writers-out
python3 research/optical-fixtures/optical.py modes modes-out
# macOS
python3 research/optical-fixtures/optical.py modes modes-out
python3 research/optical-fixtures/optical.py pack modes-out
python3 research/optical-fixtures/optical.py macos optical-out
python3 research/optical-fixtures/optical.py mounted optical-out
# Debian again
python3 research/optical-fixtures/optical.py check optical-out
python3 research/optical-fixtures/optical.py pack optical-out
cargo test --locked -p arcforge-core --all-features --lib -- source::tests::filesystems::optical::
gunzip -c tests/fixtures/disk/optical-rock-ridge-joliet.iso.gz > rock-ridge.iso
afc list rock-ridge.iso --json
afc extract rock-ridge.iso --entry 7 --output selected
```

genisoimage and makefs write the current time into their descriptors, so their
images differ from run to run; the other images follow the tree.

## Disc images with tracks (#106)

Open a `.cue` sheet, an `.nrg` Nero image, an `.mds` Alcohol 120%
descriptor or an `.isz` UltraISO image to see the tracks of the disc. Each
track is one file. A data track, `Track 01.iso`, holds the track's
2048-byte user sectors and opens as its ISO 9660 or UDF file system. A
track of Mode 2 Form 2 sectors, as on a Video CD, is `Track NN.dat` with
2324 bytes a sector. An audio track is a WAV file, or AIFF when the image
stores big-endian samples. It holds the sound up to index 1 of the next
audio track, with the pregap between them, as a CD player plays it. An ISZ
image holds one track, `Image.iso`. The [decision
record](decisions/disc-tracks.md) explains this choice.

| Image | Read | Not read |
| --- | --- | --- |
| CUE sheet | `BINARY`, `MOTOROLA`, `WAVE` and `AIFF` files beside the sheet. Tracks `AUDIO`, `CDG`, `MODE1/2048`, `MODE1/2352`, `MODE2/2336`, `MODE2/2352`, `CDI/2336` and `CDI/2352`, with `INDEX 00`, `PREGAP` and `POSTGAP`. A sheet may name one file per track. | `MP3` files, and sound files that are compressed or not 16-bit stereo at 44.1 kHz. |
| NRG | Nero 5.5 and later (`NER5`) and older (`NERO`) images, disc at once (`DAOX`, `DAOI`) and track at once (`ETN2`, `ETNF`), with 2048-, 2336- and 2352-byte sectors and 96 subchannel bytes, and several sessions. | |
| MDS | Version 1 descriptors with one or more MDFs, several sessions, CD tracks with 2048-, 2324-, 2336- and 2352-byte sectors and 96 interleaved subchannel bytes, and DVD tracks of 2048-byte sectors. | Version 2 descriptors (DAEMON Tools MDX, encrypted). |
| ISZ | Version 1 with 2048-byte sectors: stored, zero, zlib and bzip2 chunks. Open the first segment of a split image. | Encrypted images. |

A `.bin` or `.img` file with raw sectors opens without the file that describes it
(#1106). The sectors themselves show where a track with data ends: by their address,
mode and form. Nothing in the file says where the tracks with sound start, so all of
the sound is one track, with a warning. Open the CUE sheet when you have it.

For a `CDG` track, ArcForge separates each 2,448-byte frame into 2,352 bytes
of audio and 96 bytes of raw P–W subchannel data. Extract `Track 01.wav`
(or `.aiff`) for the sound and `Track 01.sub` for the subchannels. The
subchannels retain their original bit order. ArcForge does not display
karaoke graphics.

A CUE sheet of an audio disc saved as one or more WAVE or AIFF files gives
the same tracks. The header of each file decides, not the word in the sheet:
the samples must be 16-bit stereo PCM at 44.1 kHz. With one file per track, a
pregap can be at the end of the file before (Exact Audio Copy does this), at
the start of the track's own file, or in a file of its own. In each case it
goes to the end of the earlier track, so the tracks together hold every
sample. Only a pregap in the other byte order stays out, with a warning, when
a disc mixes AIFF and WAVE files. Sound before the first track, where some discs hide a song, is
`Track 00`. ArcForge leaves it out only if it is silence of two seconds or
less, which every CD has there. A file of FLAC, Monkey's Audio, WavPack or MP3
sound is refused with its name.

A sheet does not have to be UTF-8. ArcForge ignores titles, and tries the
Windows, East Asian and Cyrillic encodings for the name of a file. It uses a
reading only if exactly one file beside the sheet has that name. Two names
that lead to the same file are refused.

An MDS descriptor can give each CD track its own MDF or list several
parts for a track. The offset applies to the first file in that list.
For split tracks each part must contribute whole sectors in the order
the descriptor gives. A split DVD must also match its declared sector count.

For a split ISZ image, open `Disc.isz` with `Disc.i01`, `Disc.i02` and so
on beside it, or open `Disc.part01.isz` or `Disc.part001.isz` with the
remaining numbered files. ArcForge uses the segment table in the first
file and checks file sizes, serial numbers, segment numbers and chunk
boundaries. It skips each continuation header even when a compressed
chunk spans two files. No combined image is written.

ArcForge resolves CUE, MDS and ISZ parts beside the selected file only,
under the same rules as the volumes of
a multi-part archive, and reads them as one source. A name with a folder,
a link or a device name is refused. Changing any of the files ends the
document.

pregap and **Start sector**, the disc sector of its index 1. Open a data
track inside the image to browse its ISO 9660 directory. Files from an
earlier session stay available when the directory points to their data
on another track. Extracting the track itself still gives you just that
track. A standalone ISO file cannot supply the other tracks.

On a Video CD, ArcForge reads the whole `MPEGAV/AVSEQ01.DAT` file from
the Mode 2 Form 2 track named by the XA directory record. Each complete
2048-byte unit in the directory size represents 2324 bytes of payload.
The output keeps the lead-in and trailing padding of the stream. A gap,
missing track or wrong sector form marks that file as **Not read**, with a
warning for the disc. Interleaved ISO files and mixed
sector forms within one track remain unsupported.

Opening checks the track layout: track numbers, modes and sector sizes,
and that every track lies inside its file. Reading a raw data track checks
each sector's sync pattern, address and mode, the two Mode 2 subheaders and
its EDC; a Form 2 sector may leave its EDC zero. A damaged sector fails
the read and names its number. A file system is found by the first sectors of its
track, so when the first one is damaged, the track is listed and does not open as a disc;
in an image without a sheet, a wrong address there refuses the image. Audio and 2048-byte sectors carry no
checks. Reading an ISZ image checks each zlib chunk's Adler-32 and each
bzip2 chunk's CRCs. ECMA-130 describes the CD sector layouts.

### Reproduce the disc image checks

The [wrapper generator](../research/optical-fixtures/wrappers.py) writes
every image itself, around the ISO 9660 images from the optical
generator: `optical-plain.iso` from genisoimage, `optical-hdiutil-joliet.iso`
and, for the second session of `mds-sessions`, an image that xorriso 1.5.6
writes with `-C 0,11596 -M optical-plain.iso`. It encodes sectors as
ECMA-130 describes, and its output is the same on macOS and Debian. The
checks run in Debian trixie: libmirage 3.2.10 (through its GObject
bindings) must return each track's bytes and disc sector and pass its own
sector check on every raw sector, and bchunk, nrg2iso, mdf2iso, libcdio's
cd-read and isoinfo read the images they support.

The fixtures cover a CUE sheet with a raw Mode 1 track and an audio track
with its stored pregap, one split over two files, `MODE1/2048`,
`MODE2/2336`, and a `MOTOROLA` file with a `CDI/2352` Form 2 track (half
its sectors without EDC) and big-endian audio; NRG disc at once with
stored pregaps, with subchannel bytes, and track at once; MDS with a CD
session, with two sessions and with a DVD track; ISZ with zlib and with
bzip2 chunks. NRG images with several sessions or 2336-byte tracks, and
MDS CD tracks of 2048 or 2324 bytes, use the same code as the covered
layouts but have no fixture of their own.

```sh
# Debian trixie with gir1.2-mirage-3.2, python3-gi, bchunk, nrg2iso, mdf2iso,
# libcdio-utils, genisoimage and xorriso
python3 research/optical-fixtures/wrappers.py session2 optical-plain.iso optical-session2.iso
python3 research/optical-fixtures/wrappers.py write optical-plain.iso optical-hdiutil-joliet.iso optical-session2.iso wrap-out
python3 research/optical-fixtures/wrappers.py check wrap-out
python3 research/optical-fixtures/wrappers.py pack wrap-out
cargo test --locked -p arcforge-core --all-features --lib -- source::tests::filesystems::discs::
afc list wrap-out/cue-mode1.cue --json
afc list wrap-out/mds-sessions.mds --inner 1 --json
# Also install ffmpeg and vcdimager to compare complete exported files.
cargo build --locked -p arcforge-cli --bin afc
AFC=target/debug/afc python3 -B research/optical-fixtures/check_disc_view.py -v
# ffmpeg, cuetools and shntool: tracks of WAVE and AIFF files.
AFC=target/debug/afc python3 -B research/optical-fixtures/check_sound.py -v
```
