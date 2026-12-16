# Reading disk images

For files inside a partition or a volume, see [File systems](#file-systems-108).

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
arcforge-cli list "$image" --json
arcforge-cli info "$image" --entry 1 --json
arcforge-cli extract "$image" --entry 1 --output selected
arcforge-cli list "$image" --open-as raw-disk --json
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
| GPT | A single protective record and two GPT 1.0 headers of 92 bytes. Little-endian 512-byte or 4 KiB sectors. Arrays have at least 128 slots of 128 bytes each. Labels use UTF-16LE. | Check both header CRCs, both array CRCs, every byte of both arrays, the disk GUID, reciprocal positions and usable bounds. Reject hybrid MBRs, duplicate partition GUIDs, overlapping data and incomplete or conflicting copies. No automatic repair. |
| Apple Partition Map | Big-endian block zero and PM records. Logical blocks of 512, 2,048 or 4,096 bytes. ASCII labels and types. | Require the first record to cover the map, the same count throughout and disjoint block ranges including free space. Driver descriptors are unsupported. The map and Apple_Free records do not appear in the data list. |

To detect leftover GPT headers on an MBR disk, ArcForge checks both positions
for each supported sector size. It recognizes the signature with a matching
revision or recorded block position. A file starting with the same eight
letters inside a partition is insufficient by itself.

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
arcforge-cli list Journal.img --json
arcforge-cli list Journal.img --inner 0 --json
arcforge-cli extract Journal.img --inner 0 --entry FILE_ID --output selected
```

The [bundled Rust reader](../crates/core/src/archive/views/disk/) uses
the same read budget and source identity as the table. The image may
be read-only. Independent tools are needed only to make the fixtures.
These initial subsets all read regular files and directories.

| Volume | Checked data and supported layout | Limit |
| --- | --- | --- |
| FAT12, FAT16, FAT32 | Cluster count selects the width. Follow the chain through the allocation table. Validate mirrored entries, long-name order, checksums and dot records. Show first cluster, attributes and DOS modification time. | ASCII short names or UTF-16 long names. FAT32 requires version 0 with mirroring. The file system label alone proves nothing. |
| exFAT | Version 1.0 with one allocation table. Verify both boot regions, the allocation bitmap, up-case table, name hash and file sets. Follow contiguous or fragmented streams. A recorded time zone offset permits a UTC timestamp. | No TexFAT. Bytes after the valid data length read as zeros up to the logical length. |
| NTFS | Version 3.1 with 512-byte sectors, clusters through 64 KiB, 1 to 4 KiB file records and index blocks through 64 KiB. Check the master file table, mirror, sequence numbers, name index and live allocation bits. Read resident data, ordinary runs, sparse runs and the initialized length. Show record number, sequence, flags and UTC modification time. | No alternate streams, multiple names, attribute lists spanning records, reparse points, compressed or encrypted data. No recovery of deleted records. |
| ext2 | Clean revision 1 with file types in directory entries. Follow direct and indirect block maps and holes. The child inode supplies a missing file type. | Linux creator, UTF-8 names and 1 to 4 KiB blocks. |
| ext3 | The ext2 checks plus an internal journal. ArcForge reserves journal blocks and checks that no recovery is required. | An external journal or a volume needing replay cannot open. |
| ext4 | Read extent trees and legacy maps, zero-fill unwritten extents and check CRC-32C metadata where enabled. A backup descriptor can occupy an otherwise unused group. Display inode, mode, flags and UTC time. | No bigalloc, inline data, external attribute blocks, indexed directories, encryption or orphan-file feature. The ext2 and journal limits still apply. |

The ext labels describe on-disk features. A clean journal with classic
maps and no distinguishing ext4 features can look like ext3. No reader
replays a journal or repairs an image. If a link, special node or other
unsupported representation would change what gets extracted, the reader
stops. The original bytes remain available through **Raw disk image**
on a recognized image. **Test** checks referenced structures and reads
the files. It cannot certify file data without a stored checksum.

The entry ID belongs to one open listing. Directory records, file
references and inode numbers are evidence for that entry, never host
paths. The common extraction plan checks collisions and destinations
and creates ordinary files and directories with host defaults. It does
not apply volume ownership, special mode bits, device settings, ACLs or
alternate streams. Reading a sparse file counts every zero against the
output budget. A canceled operation or a replaced source stops the read.

### Reproduce the file system checks

The [fixture tools](../research/disk-fixtures/) run without privileges
on regular files. Each command needs a new output directory. The Linux
arm64 checks used these tool versions.

| Generator | Independent checks |
| --- | --- |
| [fat.py](../research/disk-fixtures/fat.py) | dosfstools 4.2, mtools 4.0.49, faketime 0.9.12 and 7-Zip 26.02. Three table widths and a complete FAT12 volume inside an MBR partition. |
| [exfat.py](../research/disk-fixtures/exfat.py) | exfatprogs 1.4.3 with original data records, fsck.exfat, fls and icat 4.14.0. |
| [ntfs.py](../research/disk-fixtures/ntfs.py) | NTFS-3G 2026.7.7 with ntfscat and icat 4.14.0. Resident text and a multi-cluster palette. |
| [ext.py](../research/disk-fixtures/ext.py) | e2fsprogs 1.47.4 with e2fsck, debugfs and icat 4.14.0. Three generations, a 4 KiB variant and a multi-group ext4 image. |

```sh
for kind in fat exfat ntfs ext; do
    python3 "research/disk-fixtures/$kind.py" "samples-$kind"
done
cargo test --locked --all-features -p arcforge-core --lib -- source::tests::filesystems:: conformance::
cargo test --locked --all-features -p arcforge-cli --test archive -- the_selected_fat_
```

In the [conformance manifest](../tests/fixtures/conformance-manifest.json),
`#disk` selects the exact uncompressed image. Its digest and entry
expectations apply to the disk bytes in both the core and packaged CLI.
Gzip only saves space in the repository. There is one packaged case per
FAT width, one each for exFAT and NTFS and one per ext generation.

The readers use the [FAT specification](https://academy.cba.mit.edu/classes/networking_communications/SD/FAT.pdf),
[exFAT specification](https://learn.microsoft.com/en-us/windows/win32/fileio/exfat-specification),
[NTFS master file table](https://learn.microsoft.com/en-us/windows/win32/devnotes/master-file-table)
and [ext data structures](https://www.kernel.org/doc/html/latest/filesystems/ext4/index.html).
