# Decision: Zstandard levels from zstd-codec, dictionaries chosen by the user

Status: decided and implemented, 2026-12-17
([#380](https://github.com/stokaro/arcforge/issues/380)).
Contract: [single-file streams](../streams.md).

## What was missing

ruzstd 0.9.1 writes only its fastest level, which compresses text about
four times worse than `zstd -3`, and ArcForge refused every frame that names
a dictionary. The issue asked for more levels and for dictionary frames,
without C code or unsafe code, and with output that does not change from one
machine to the next.

## Options

| Option | For | Against |
| --- | --- | --- |
| The `zstd` crate over the C libzstd | Every level, long mode, dictionaries | A C build on all six targets, unsafe FFI, the workspace's unsafe-code prohibition |
| structured-zstd 0.5.0 | Pure Rust, many levels | About 178,000 lines, unsafe SIMD kernels, and no promise that the kernels write the same frames |
| zstd-codec 0.10.2 | Pure Rust, `#![forbid(unsafe_code)]`, no dependencies, Apache-2.0; frames depend only on the input, the level, the pledged size, the checksum flag and the dictionary, and its portable and AVX2 paths write the same bytes | Three levels (Fast, Better, Best), not the reference tool's 1 to 22; released 2026-12-06 |
| Wait for ruzstd | No new dependency | No release date for higher levels |

## Decision

- ArcForge writes Zstandard at levels 1 to 3. Level 1 stays ruzstd's fastest
  level, the frames ArcForge has always written, so a compressed TAR saved
  again keeps its header and the save review stays as it was. Levels 2 and 3
  are zstd-codec's Better and Best. They are ArcForge's level numbers, not
  `zstd -2` and `zstd -3`. The default stays 1.
- zstd-codec is pinned exactly (`=0.10.2`) and built without default
  features, with `std` only. ArcForge Unpacker Free does not link it.
- ruzstd keeps decoding, including frames with a dictionary: it already
  takes a dictionary (`FrameDecoder::add_dict`), so the reader gains no
  second decoder.
- A frame names its dictionary only by a 32-bit ID, never by a file name.
  When the first frame of a file the user selected names one, the open asks
  for it through the sidecar resolver as a "Zstandard dictionary", which is
  never looked for beside the file. The desktop alert offers Choose File…,
  and the CLI names `--sidecar $'dictionary ID'=PATH`, or
  `--sidecar "dictionary ID=PATH"` on Windows. The chosen file is
  read whole, up to 32 MiB, and must have the dictionary magic number, the
  same ID and tables that decode, or it is refused and another can be
  chosen. It is kept in memory for the session and counts toward the frame's
  memory.

## Trade-offs and limits

- Level 3 compressed the 188,000-byte interoperability text to 2,355 bytes,
  level 2 to 3,200 and level 1 to 13,324. Incompressible input stays the
  same size at every level. Which level is smallest depends on the data: on
  the TAR test sample's pseudo-random file, level 2 wrote about 9% more
  than level 1, and level 3 less than a quarter of either.
- A raw-content dictionary, which has no magic number, cannot be told from
  any other file, and is refused. A frame inside another archive has no
  files beside it, so it is refused with its dictionary ID, as before. Only
  the first frame's dictionary is asked for. A later frame that names
  another one is refused with its ID.
- A save of a compressed TAR writes level 1, whatever level wrote the
  source. Its review names the window when it changes.
