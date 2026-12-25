# Old archives and classic Mac envelopes: research harness

Evidence for [docs/research/legacy-archives.md](../../docs/research/legacy-archives.md)
([#113](https://github.com/stokaro/arcforge/issues/113)). It is not part of
the ArcForge workspace and no product code uses it.

```sh
cargo +1.100.1 test                      # the product candidates
cargo +1.100.1 test --features unarc     # also classic ARC, through unarc-rs
cargo +1.100.1 run -- list envelope fixtures/mac/binhex.hqx
cargo +1.100.1 run -- list unretro fixtures/stuffit/classic.sit
cargo +1.100.1 run -- export fixtures/mac/applesingle.as OUTPUT_FOLDER
```

`list` prints one line for each file or fork: name, `data`, `rsrc` or
`finder`, length, SHA-256. The readers are:

| Reader | Code | Formats here |
| --- | --- | --- |
| `envelope` | `src/envelope.rs`, written for this project; layouts of RFC 1740, RFC 1741 and the MacBinary II and III standards | MacBinary I, II, III, BinHex 4.0, AppleSingle, AppleDouble |
| `unretro` | unretro 0.3.0 (MIT OR Apache-2.0) | StuffIt, StuffIt 5, ARJ, LHA |
| `delharc` | delharc 0.8.0 (MIT OR Apache-2.0, derived from lhasa, ISC) | LHA |
| `chm` | chm-rs 0.3.0 (Apache-2.0 OR LGPL-2.1-or-later) | CHM |
| `unarc` | unarc-rs 0.8.1 (MIT OR Apache-2.0), only with `--features unarc` | comparison only: classic ARC, ACE, HA, UC2, old JAR |

Do not move `unarc-rs` into the product: several of its modules come from
sources ArcForge cannot use. The report says which.

## Fixtures

The tests compare with the generators' own input or with another reader.

| Folder | Origin | License |
| --- | --- | --- |
| `mac` | `python3 -I mac_envelopes.py fixtures/mac` on macOS 27.2.1, with the system's `macbinary`, `binhex`, `applesingle` and `ditto`. A second run gives the same bytes. | made here, MIT |
| `arj`, `arc`, `chm` | `make_archives.sh OUTPUT` in a `debian:trixie` container with arj 3.10.22-28, arc 5.21q-15 and fp-utils 3.2.2+dfsg-46 (`chmcmd`). The script lists the packages. The contents are generated words and bytes. | made here, MIT |
| `lha` | [lhasa](https://github.com/fragglet/lhasa) `test/archives` at 75ed83559f23e9538e0045c62f53f77ab03d03d6: `larc333/initial.lzs`, `generated/lzs/lzs.lzs`, `lengths/lh1-64k.lzh`, `lha_amiga_122/lh4.lzh`, `pmarc2/pm2.pma`, `unlha32/h2_lhx.lzh` (here `lhx.lzh`), `lhark04d/lh7.lzh` (`lhark-lh7.lzh`), `maclha_224/l1_subdir.lzh` (`maclha.lzh`), `regression/dotdot.lzh`, `regression/truncated.lzh` | ISC, below. Several hold the text of the GNU GPL version 2, which may be copied verbatim. |
| `stuffit` | [stuffit-test-files](https://github.com/ssokolow/stuffit-test-files) `build` at b523c64337867aee5cc07ad3a6bbfc8e06e4b3c0: `stuffit45_dlx.mac9.sit` (`classic.sit`), the same with `.password` and `.hqx`, `stuffit651_dlx.mac9.sit` (`stuffit5.sit`), `stuffit7.win.sit` (`stuffit5-windows.sit`), `stuffit7_dlx.mac9.sitx` (`mac.sitx`), `stuffit_deluxe_2010.win.backcompat.sitx` (`windows.sitx`). The password is `password`. | public domain contents, made by its author to be redistributed |

`make_arc.sh` with `make_old_arc.py`, and `make_ace.py`, write the ARC and ACE
fixtures of the product in `tests/fixtures`. `make_ace.py` needs a copy of
[acefile](../../docs/reference/acefile.md).

The lhasa files are covered by this notice:

> Copyright (c) 2011-2025, Simon Howard
>
> Permission to use, copy, modify, and/or distribute this software for any
> purpose with or without fee is hereby granted, provided that the above
> copyright notice and this permission notice appear in all copies.
>
> THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
> WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
> MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY
> SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER
> RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF
> CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN
> CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
