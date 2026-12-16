# Reading disk images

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

With a recognized partition table, **Open As** also offers **Raw disk
image**. Its one file, **Disk image.bin**, includes every sector and all
unallocated space. Selecting the table again restores the partition list.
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
