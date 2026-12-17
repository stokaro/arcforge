# Reading disk images

For files inside a partition or a volume, see [File systems](#file-systems-108).
For the disk inside a virtual machine image, see [Virtual disks](#virtual-disks-107).
For Linux compressed images, see [Compressed file systems](#compressed-file-systems-118).
For Apple disk images, see [DMG images](#dmg-images-116), and for the
volumes inside them, [Apple file systems](#apple-file-systems-117).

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
| VMware VMDK | Version 1 monolithicSparse with one embedded extent and redundant grain tables. | Separate descriptors, split or flat extents, parents and compressed streams. |
| VHD | Version 1.0 fixed disks and dynamic base disks with a sector bitmap. | Differencing disks and parent locators. |
| VHDX | Clean version 1 base disks, fixed or dynamic. The logical sector size (512 or 4,096 bytes) travels with the guest. | Active logs, partially present blocks and parent disks. |
| QCOW | Version 1 with plain data clusters. | Encrypted, compressed or backed images. |
| QCOW2 | Versions 2 and 3 with standard uncompressed clusters and 16-bit reference counts. | Snapshots, backing files, external data, extended L2 entries, compression and encryption. |
| Xen XVA | The ordinary TAR reader can list the individual members. | No guest disk view. A chunk sequence needs independent ordering, gap and digest checks before it can become a logical disk. |

All implemented cases use the portable `disk-images-rs` reader. The
[remaining formats and variants](https://github.com/stokaro/arcforge/issues/6)
include the rightmost column. Backing chains have a depth limit of zero.
The reader rejects a parent or external extent before looking up its name.
It never uses zeros in place of a missing parent. Supporting companions
would require explicit selection, tracked identity and bounded cycle checks
through the [shared source resolver](architecture.md#sources-detection-and-nesting).

The run map stores adjacent data as ranges and empty space as lengths.
Opening a partition reads its table through that map. It does not create
a temporary guest image. Extracting a full logical disk still writes and
counts every byte, including zeros. Header or allocation checks alone
cannot establish that the guest data is intact. **Test** returns
`unverified` for these disks. **Hash** computes a digest of the guest bytes.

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

The CLI test opens the QCOW2 version 3 example, takes the entry ID of
**Logical disk.img** and then **Partition 1.img**, and extracts only
**Documents/Field notes.txt** from FAT12. It checks the recovered bytes,
the three layer identities and the unchanged source file.

References include the [QCOW2 format](https://www.qemu.org/docs/master/interop/qcow2.html)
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

Segmented images, encrypted images, ADC, legacy resource forks and
unsupported layouts remain outside this subset. ArcForge never guesses
a password or opens a neighboring segment. An HFS+ or APFS partition
opens as described in [Apple file systems](#apple-file-systems-117); an
unsupported inner file system still allows exporting the logical disk or
a recognized partition. [File system coverage](#file-systems-108) is
tracked separately in [#6](https://github.com/stokaro/arcforge/issues/6).
Building release DMGs is a separate [packaging step](decisions/macos-dmg.md).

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
| SquashFS | Little-endian version 4.0 with the gzip compressor, stored or zlib blocks from 4 KiB to 1 MiB, sparse runs, shared fragments and optional export table. | Check inode, directory, ID, fragment and lookup references. Stored blocks have no checksum. No extended attributes, custom compressor options or other codecs. |

The portable reader uses the same block decoder and traversal limits on
all three desktops. Metadata expansion, output bytes, scratch space and
bytes decoded for another file count toward the corresponding budgets.
The CramFS checksum consumes read time and a temporary buffer. Listing
a large file does not use up the metadata allowance on its contents.
Links follow the extraction link policy. ArcForge shows devices, sockets
and FIFOs without creating any of them. Ownership and mode bits are
informational. A colon or backslash can appear in the Linux listing,
but the portable extraction check rejects that path before writing it.

The [Linux SquashFS overview](https://docs.kernel.org/filesystems/squashfs.html),
[SquashFS format notes](https://dr-emann.github.io/squashfs/) and
[Linux CramFS overview](https://docs.kernel.org/filesystems/cramfs.html)
describe the layouts. The remaining variants are outside the
[format coverage in #6](https://github.com/stokaro/arcforge/issues/6).
ArcForge never invokes a mount helper or another archive manager.

### Reproduce the compressed volume checks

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
arcforge-cli list tests/fixtures/disk/fragment.sqfs --json
arcforge-cli extract tests/fixtures/disk/little.cramfs --entry 0 --output selected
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
| APFS | The newest valid checkpoint, the container and volume object maps, and each file-system tree. Every volume of a container is a folder named after it; a single volume is the root. Hard links, sparse files and holes. | Encrypted and sealed volumes are listed as items that were not read, with the reason; a single such volume refuses the image. Snapshots are counted and only the current files are shown. Fusion containers and checkpoints kept in a tree. |

Apple file compression (decmpfs) is decoded on HFS+ and APFS: zlib,
LZVN and LZFSE data kept in the attribute or in 64 KiB chunks in the
resource fork. A file's resource fork, Finder info and extended
attributes become an AppleDouble member `._name` beside it, byte for
byte as `ditto` writes it on macOS 27, with an empty attribute header
when there are no extended attributes. Extraction on macOS applies it as the file's own
metadata; elsewhere **Keep** writes the `._name` file. The private
`com.apple.system.*` attributes and the decmpfs header are not copied.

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
file and its data under `[HFS+ Private Data]`. A snapshot sample needs
root on the Mac that makes it and is not part of this set.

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
arcforge-cli list tests/fixtures/disk/apfs.dmg --inner 0 --inner 0
```
