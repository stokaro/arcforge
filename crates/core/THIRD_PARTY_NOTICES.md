# Third-party notices of arcforge-core

ArcForge's own code in this crate is under the MIT license in
[LICENSE](LICENSE). The parts below come from other projects and keep their
notices. The files in [licenses/](licenses/) are copies of the files of the
same name in the repository's `licenses/` folder; `cargo xtask check` keeps
them identical. The repository's
[THIRD_PARTY_NOTICES.md](https://github.com/stokaro/arcforge/blob/main/THIRD_PARTY_NOTICES.md)
records the revisions and changes in full.

## CP437 filename table

The CP437 high-byte mapping in `src/archive/names.rs` is adapted from
[zip-rs/zip2](https://github.com/zip-rs/zip2/blob/37a9a8156893c7bce8ac3bf5c3c7cf264f7242ba/src/cp437.rs),
commit `37a9a8156893c7bce8ac3bf5c3c7cf264f7242ba` (zip 9.8.2).
Copyright (c) 2014 Mathijs van de Nes. MIT license:
[licenses/zip-rs-MIT.txt](licenses/zip-rs-MIT.txt).

## CP850 filename table

The CP850 high-byte table in `src/archive/names.rs` is derived from
Microsoft's `cp850_DOSLatin1` table 2.00 (1996-04-24), distributed by
Unicode at <https://www.unicode.org/Public/MAPPINGS/VENDORS/MICSFT/PC/CP850.TXT>.
Copyright © 1991-2026 Unicode, Inc. Unicode License v3:
[licenses/Unicode-3.0.txt](licenses/Unicode-3.0.txt).

The tables of CP737, CP775, CP852, CP857 and CP862 in
`src/archive/names/dos_pages.rs` hold the mappings of Microsoft's files of the
same names, distributed by Unicode in the same folder under the same license.
They are written from the codecs of CPython, which are generated from these
files.

## WIM decompressors

The XPRESS, LZX and LZMS decompressors in `src/archive/wim/codec/` are
adapted from the published crate
[burnout-wim 3.4.1](https://crates.io/crates/burnout-wim/3.4.1) by Stiven
Gjekaj. MIT license: [licenses/burnout-wim-MIT.txt](licenses/burnout-wim-MIT.txt).
Its LZMS code is a port of wimlib code by Eric Biggers, who permitted the
port under the MIT license on 2026-11-13.

## StuffIt reader

The StuffIt reader in `src/archive/views/mac/stuffit/` is a port of the
StuffIt modules of the published crate
[unretro 0.3.0](https://crates.io/crates/unretro/0.3.0). Copyright (c) 2025
Rickard L. MIT license: [licenses/unretro-MIT.txt](licenses/unretro-MIT.txt).

## ARJ decoders

The decoders in `src/archive/arj/decode.rs` and the header layout in
`src/archive/arj/format.rs` are ported from the published crate
[unretro 0.3.0](https://crates.io/crates/unretro/0.3.0). Copyright (c) 2025
Rickard L. MIT license: [licenses/unretro-MIT.txt](licenses/unretro-MIT.txt).

## ARC reader

The layout in `src/archive/arc/format.rs` and the decoders of methods 3 to 6
in `src/archive/arc/decode.rs` follow
[deark](https://github.com/jsummers/deark), revision
`316a2c52a3c54ec7fc81a211f2ffd376329026c0`. Copyright (C) 2016-2026 Jason
Summers. MIT-style license: [licenses/deark-MIT.txt](licenses/deark-MIT.txt).

## ACE decoder

The headers, the decoders and the cipher in `src/archive/ace` are ported from
[acefile](https://github.com/droe/acefile), revision
`11ed076ae19e8228148731cfbc05f019a395b3b9`, with changes. Copyright (c)
2017-2026 Daniel Roethlisberger and contributors. BSD-2-Clause:
[licenses/acefile-BSD-2-Clause.txt](licenses/acefile-BSD-2-Clause.txt).

## CHM parser

The headers and the directory in `src/archive/chm/format.rs` and the
compressed section in `src/archive/chm/lzx.rs` are ported from the published
crate [chm-rs 0.3.0](https://crates.io/crates/chm-rs/0.3.0), with changes.
Copyright 2026 Mikhail Gusarov. Apache License 2.0:
[licenses/chm-rs-Apache-2.0.txt](licenses/chm-rs-Apache-2.0.txt).

## InstallShield readers

The layout and the decoding of cabinets in `src/archive/installshield/cab`
follow [unshield](https://github.com/twogood/unshield), revision
`6f14d7a7a8273ba0fffb21bfd4d0c3736c4eb9ce`. Copyright (c) 2003 David Eriksson.
MIT license: [licenses/unshield-MIT.txt](licenses/unshield-MIT.txt).

The records of Setup programs and the decoding of their files in
`src/archive/installshield/setup` follow
[ISx](https://github.com/lifenjoiner/ISx), revision
`3c4177ddd0519244490ff8e78d380110c8dacdc8`. Copyright (c) 2017 lifenjoiner.
MIT license: [licenses/ISx-MIT.txt](licenses/ISx-MIT.txt).

The LZGE decoder in `src/archive/installers/lzge.rs` is ported from
[c-gentee](https://github.com/gentee/c-gentee), revision
`f231d698ef7ed54406888619427db7432dccec0e`, and the layout of the launcher and
of the GEA archive in `src/archive/installers/createinstall.rs` follows the
same sources. Copyright (c) 2006-2014 The Gentee Group. MIT license:
[licenses/gentee-MIT.txt](licenses/gentee-MIT.txt).

The layout of NSIS installers, their string codes and their instructions in
`src/archive/package/nsis.rs` and `src/archive/package/nsis` follow the source of
[NSIS](https://nsis.sourceforge.io/) 3.11, and so does the table of languages in
`src/archive/code_page.rs`.
`src/archive/package/input/nsis_bzip2.rs` follows its form of bzip2. Copyright
(C) 1999-2025 Contributors, and for bzip2 (C) 1996-2000 Julian R Seward.
zlib/libpng and bzip2 licenses: [licenses/nsis-Zlib.txt](licenses/nsis-Zlib.txt).

The decoder in `src/archive/installshield/dcl.rs` is an altered version of
`blast.c` 1.3 from zlib's `contrib/blast`. Copyright (C) 2003, 2012, 2013 Mark
Adler. zlib license: [licenses/blast-Zlib.txt](licenses/blast-Zlib.txt).

The layout of the `.Z` archive in `src/archive/installshield/z.rs` follows
[unshield 0.2.0](https://github.com/agrif/unshield). Copyright (c) 2020 Aaron
Griffith. MIT license:
[licenses/agrif-unshield-MIT.txt](licenses/agrif-unshield-MIT.txt).

## LHA reader

The LHARK decoder in `src/archive/lha/lhark.rs` is a port of the LHARK parts
of [lhasa](https://github.com/fragglet/lhasa), revision
`75ed83559f23e9538e0045c62f53f77ab03d03d6`. The `delharc` crate, which decodes
the other methods, is based on lhasa too. Copyright (c) 2011-2025, Simon
Howard. ISC license: [licenses/lhasa-ISC.txt](licenses/lhasa-ISC.txt).

## EFF large word list

`src/archive/passphrase/eff_large_wordlist.txt` is the Electronic Frontier
Foundation's large word list for dice-generated passphrases, unchanged:
<https://www.eff.org/files/2016/07/18/eff_large_wordlist.txt>, described in
Joseph Bonneau, "EFF's New Wordlists for Random Passphrases" (2016),
<https://www.eff.org/deeplinks/2016/07/new-wordlists-random-passphrases>.
Copyright Electronic Frontier Foundation, under the Creative Commons
Attribution license: <https://creativecommons.org/licenses/by/4.0/>
(<https://creativecommons.org/licenses/by/3.0/us/> when the list was
published).

## Dependencies

The crates this crate depends on keep their own licenses. RAR support comes
from `rars` (Apache-2.0), 7z from `sevenz-rust2` (Apache-2.0) and XZ from
`lzma-rust2` (Apache-2.0), each with changes ArcForge records in the
repository's THIRD_PARTY_NOTICES.md.
