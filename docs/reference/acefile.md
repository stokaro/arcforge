# acefile reuse inventory

The [ACE reader](../ace.md) is a port of acefile. This page records what was
taken, what ArcForge changed, and what running ACE 2.0 showed.

## Pinned source

| | |
| --- | --- |
| Project | [acefile](https://github.com/droe/acefile) |
| Revision | [`11ed076ae19e8228148731cfbc05f019a395b3b9`](https://github.com/droe/acefile/tree/11ed076ae19e8228148731cfbc05f019a395b3b9), version 0.6.15-dev |
| License | BSD-2-Clause; [notice](../../licenses/acefile-BSD-2-Clause.txt) |
| Author | Copyright (c) 2017-2026 Daniel Roethlisberger and contributors |

acefile is written in Python and is not a dependency. Only `acefile.py` was
used. The source of unace, of WinACE and of unarc-rs's ACE module was not read.

## Files

Paths are relative to `crates/core/src/archive/ace/`.

| ArcForge file | From `acefile.py` | Changes |
| --- | --- | --- |
| `format.rs` | `Header`, `MainHeader`, `File32Header`, `File64Header`, `RecoveryHeader` and the parser in `AceVolume` | Headers are read one at a time within the length of the archive. Damage ends the list with a reason, and nothing is searched for after it. |
| `bits.rs` | `BitStream`, `Huffman` | Bits come from a bounded reader with cancellation. A tree with codes that do not fit is an error. |
| `lz77.rs` | `LZ77` | The window grows with the output, to 4 MiB at most. |
| `blocks.rs` | `ACE`, the delta and EXE parts of `LZ77` | Output goes out in pieces. Three rules differ, see below. |
| `sound.rs` | `Sound` | A size that is no multiple of 4 ends. |
| `picture.rs` | `Pic` | Only two rows are held, and the length of a row is limited. |
| `cipher.rs` | `AceBlowfish`: the key and the chain of blocks | The key is written as SHA-0 with a padding of its own, which is what it is. |
| `blowfish.rs` | `AceBlowfish`: the tables and the rounds | The usual Blowfish, but for three words of its first table. |

`listing.rs`, `mod.rs` and the shared reader of volumes are ArcForge's own.
`research/legacy-archives/make_ace.py` imports acefile to write the fixtures. It
is not part of the product.

## What ACE 2.0 showed

ACE 2.0 for DOS was run in DOSBox, without a network, on archives that it wrote
and on archives of `make_ace.py`. Its output was compared; the program was not
taken apart.

- **Difference blocks** split bytes into planes. When the length is no multiple
  of the number of planes, the first planes have one byte more. ACE 2.0 packs
  files that way, and then its own test reports a wrong CRC for them, and
  acefile stops with an error. With the rule, all 47 files of such an archive
  equal the packed ones.
- **A call at the end of a program block** can have fewer than 4 bytes after
  it. It waits for the next program block. If another kind of block or the
  end follows, it stays unchanged.
- **Program blocks of different width in a row.** ACE 2.0 unpacks them all with
  the width of the last one. Its packer never wrote two such blocks in a row,
  so ArcForge gives each its own width, as acefile does.
- **Sound** with a size that is no multiple of 4 makes acefile run without an
  end. ACE 2.0 and ArcForge read it.
- **A repeated difference block** can be longer than the rest of a file, if
  another block follows before its data.
