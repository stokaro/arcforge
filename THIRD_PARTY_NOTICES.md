# Third-party notices

ArcForge's original source is licensed under the MIT license in [LICENSE](LICENSE). The code that only the Windows and macOS applications use is licensed under the PolyForm Strict License 1.0.0 in [licenses/PolyForm-Strict-1.0.0.txt](licenses/PolyForm-Strict-1.0.0.txt); [NOTICE](NOTICE) names its folders. Third-party source and dependencies retain their own licenses.

## PhotoCraft source adaptations

ArcForge adapts Cargo process-environment handling and dependency-boundary checks from:

- Repository: <https://github.com/storytold/photocraft>
- Commit: `71f0d7483eb9ec56f483a2a4dbd13c2e6a0f65af`
- Upstream paths: `xtask/src/cargo_env.rs`, `xtask/src/layers.rs`
- Copyright: **Copyright (c) 2026 ArtCraft Team and the PhotoCraft contributors**
- Selected license: **MIT**, from the upstream MIT OR Apache-2.0 choice.
- Full notice: [licenses/artcraft-photocraft-MIT.txt](licenses/artcraft-photocraft-MIT.txt).

## Craft Anything references

Workspace organization, shared command registries, generated operation catalogs, and build-tool structure were studied in:

- Repository: <https://github.com/storytold/craft-anything>
- Commit: `e7c2c36c62f798175d7b990e5c9d1580398dff82`
- Copyright: **Copyright (c) 2026 ArtCraft Team and the Craft Anything contributors**
- Available code license: **MIT OR Apache-2.0**.
- Retained MIT notice: [licenses/artcraft-craft-anything-MIT.txt](licenses/artcraft-craft-anything-MIT.txt).

No Craft Anything application implementation is copied in this bootstrap. The exact distinction between copied/adapted source and architectural inspiration is recorded in [docs/artcraft-reuse.md](docs/artcraft-reuse.md).

## Superpowers workflow adaptations

Four repository agent skills adapt focused workflows from:

- Repository: <https://github.com/obra/superpowers>
- Commit: `22f0b463e7a5e579904dd6211a520321035526f7`
- Upstream paths: `skills/systematic-debugging/SKILL.md`, `skills/verification-before-completion/SKILL.md`, `skills/test-driven-development/SKILL.md`, and `skills/requesting-code-review/SKILL.md`.
- Copyright: **Copyright (c) 2025 Jesse Vincent**.
- License: **MIT**.
- Full unchanged notice: [licenses/superpowers-MIT.txt](licenses/superpowers-MIT.txt).

The exact file mappings, changes, and scope are in [docs/agent-skills.md](docs/agent-skills.md). These adaptations are development instructions; no upstream hooks, installer, or plugin configuration is imported. The project-specific archive-safety skill and the skill validator/generator are original ArcForge work.

## hiewbie, Apollo, and OpenAI adaptations

ArcForge adapts focused Rust and CI instructions through [stokaro/hiewbie](https://github.com/stokaro/hiewbie) at commit `058d5b4a9775a4ee2a7ec09db9493b9dc8a3650f`. hiewbie's original repository/specification material is MIT-licensed, **Copyright (c) 2026 Stokaro**; its full notice is identical to ArcForge's root [LICENSE](LICENSE). The inherited skill components retain their upstream terms. Document-generation, checked-offset, and release-verification ideas are adapted from its specification. No hiewbie application implementation or build script is copied.

The underlying third-party skill sources retain their own terms:

| Material | Original source | Terms and full notice |
| --- | --- | --- |
| `arcforge-rust/SKILL.md` and nine unchanged `references/chapter_*.md` files | [apollographql/skills](https://github.com/apollographql/skills), `8d0129fdc96a1b80d999a6682e48fc11e137dc09`, `skills/rust-best-practices/` | **MIT**, **Copyright (c) 2024 Apollo Graph, Inc.**; [licenses/apollo-MIT.txt](licenses/apollo-MIT.txt) |
| Modified `arcforge-ci/SKILL.md` | [openai/skills](https://github.com/openai/skills), `49f948faa9258a0c61caceaf225e179651397431`, `skills/.curated/gh-fix-ci/SKILL.md` | **Apache-2.0**; [licenses/openai-skills-Apache-2.0.txt](licenses/openai-skills-Apache-2.0.txt) |

Paths above are relative to `.agents/skills/` in ArcForge. The Rust entry is rewritten for ArcForge and the CI entry is modified to use exact revision/run evidence and repository checks. The CI instruction is a development component under Apache-2.0; the project MIT license does not replace those terms. Its generated Claude entry point loads the canonical instruction. The Python helper, upstream agent metadata, hooks, and plugin configuration are not imported. Exact intermediate paths, revisions, changes, and architectural references are in [docs/hiewbie-reuse.md](docs/hiewbie-reuse.md).

## ZIP filename mapping

The CP437 high-byte mapping in `crates/core/src/archive/names.rs` is adapted from [zip-rs/zip2](https://github.com/zip-rs/zip2/blob/37a9a8156893c7bce8ac3bf5c3c7cf264f7242ba/src/cp437.rs), commit `37a9a8156893c7bce8ac3bf5c3c7cf264f7242ba` (published zip 9.8.2). The match table becomes a 128-character lookup table with an ASCII branch. Copyright **(c) 2014 Mathijs van de Nes**; **MIT**. The full unchanged [upstream license](licenses/zip-rs-MIT.txt) is retained. See [provider rationale](docs/zip-browser.md#provider-and-source-provenance) for the adapter boundary.

The CP850 high-byte table in the same file is derived from Microsoft's `cp850_DOSLatin1` table 2.00 (1996-04-24), distributed by [Unicode](https://www.unicode.org/Public/MAPPINGS/VENDORS/MICSFT/PC/CP850.TXT). The unchanged source data is retained in `tests/fixtures/unicode-cp850.txt`; the full [Unicode License v3](licenses/Unicode-3.0.txt), **Copyright © 1991–2026 Unicode, Inc.**, accompanies the data and derived table. [Filename codec provenance](docs/filename-codecs.md#cp850-provenance-and-verification) records source hashes, transformation and independent verification. Binary bundles include the complete license.

The tables of CP737, CP775, CP852, CP857 and CP862 in `crates/core/src/archive/names/dos_pages.rs` hold the mappings of Microsoft's `CP737.TXT`, `CP775.TXT`, `CP852.TXT`, `CP857.TXT` and `CP862.TXT`, distributed by Unicode in the same place under the same license. `scripts/generate_filename_codec_vectors.py` writes them from the codecs of CPython, which are generated from these files. No Python code is copied. [Provenance](docs/filename-codecs.md#cp737-cp775-cp852-cp857-and-cp862-provenance).

## EFF large word list

New Archive's Suggest button builds a passphrase from the Electronic Frontier Foundation's large word list for dice-generated passphrases ([#49](https://github.com/stokaro/arcforge/issues/49)):

- Source: <https://www.eff.org/files/2016/07/18/eff_large_wordlist.txt>, described in Joseph Bonneau, "EFF's New Wordlists for Random Passphrases" (EFF, 2016-07-19), <https://www.eff.org/deeplinks/2016/07/new-wordlists-random-passphrases>.
- Path: `crates/core/src/archive/passphrase/eff_large_wordlist.txt`, unchanged: 7,776 lines, SHA-256 `addd35536511597a02fa0a9ff1e5284677b8883b83e986e43f15a3db996b903e`. ArcForge leaves out the four words that contain a hyphen when it reads the list; the file itself is not modified.
- Copyright: **Electronic Frontier Foundation**.
- License: EFF's original material is under the Creative Commons Attribution license. EFF's [copyright page](https://www.eff.org/copyright), read on 2026-12-05, names [CC BY 4.0 International](https://creativecommons.org/licenses/by/4.0/) in its text and links its badge to [CC BY 3.0 US](https://creativecommons.org/licenses/by/3.0/us/), the license of the site when the list was published. Both permit redistribution with this attribution and the license's URI.

The selection policy and how the file is checked are in [docs/reference/passphrase-words.md](docs/reference/passphrase-words.md).

## OpenZip design reference

OpenZip is the secondary interface/implementation reference for details unresolved by BetterZip 6 evidence. The reviewed source is [burakgon/openzip-mac](https://github.com/burakgon/openzip-mac/tree/83f27d3fd2d753779797b60311c2986f8f034e04), commit `83f27d3fd2d753779797b60311c2986f8f034e04`, MIT, **Copyright (c) 2026 Burak Goncu**. The complete [MIT notice](licenses/openzip-MIT.txt) is retained. [Source paths and adaptation boundaries](docs/reference/openzip-reuse.md) distinguish source-informed UX from copied implementation. No OpenZip application code, icon assets, system symbols, helpers, or Swift dependencies are copied by this slice. BetterZip remains a visual/behavior reference, with original ArcForge code and artwork.

## PDF renderer source

The desktop PDF preview uses [hayro](https://github.com/LaurenzV/hayro) 0.10.0
(**MIT OR Apache-2.0**, Copyright (c) The Hayro Authors) by way of `uturis-pdf`
from [stokaro/uturis](https://github.com/stokaro/uturis). Four of its crates are
changed copies in that repository: `uturis-hayro`, `uturis-hayro-interpret`,
`uturis-hayro-syntax` and `uturis-hayro-font`. The
[record of the renderer](https://github.com/stokaro/uturis/blob/1d0c60c93c4e2da6953eb9c3a3038af279263d46/docs/pdf-renderer.md)
names the changes. The [bundled dependency notices](licenses/dependency-source-notices.md)
have the licenses of all crates and of the embedded fonts, color profile and
character maps. The [PDF preview page](docs/reference/pdf-renderer.md) says how
ArcForge uses it.

## 7z parser source

ArcForge uses the published
[`sevenz-rust2` 0.30.0](https://crates.io/crates/sevenz-rust2/0.30.0)
(Apache-2.0) without changes to parse 7z headers and to write archives, with
its `compress` and `aes256` features. ArcForge decodes blocks and packed
headers itself, including their AES-256 layer. sevenz-rust2 brings its own
`lzma-rust2` 0.27.0, the encoder of new 7z archives. The
[dependency source notices](licenses/dependency-source-notices.md) include
the license texts of both.

## XZ decoder source

[`vendor/lzma-rust2`](vendor/lzma-rust2/) contains the library source from
[`lzma-rust2` 0.27.0](https://crates.io/crates/lzma-rust2/0.27.0), published
from [upstream commit `c573964a`](https://github.com/hasenbanck/lzma-rust2/tree/c573964a5cb31f9414a97ccacf21915932969fe4).
ArcForge adds `XzStream::set_dictionary_limit` in
[`src/xz/reader.rs`](vendor/lzma-rust2/src/xz/reader.rs). The caller can cap
each block's LZMA2 dictionary before decoding, and the memory check uses
the retained window. Block checks and index verification still use the
original stream. The same file adds `XzStream::set_stop_between_blocks`,
`between_blocks` and `resume`, so that a decoder can start at a later block.
The index is then compared with the blocks that this decoder read. `XzStream`
decodes a block with several filters before LZMA2, through `StreamFilters` in
[`src/filter.rs`](vendor/lzma-rust2/src/filter.rs), and compares a block with
the sizes that its header has. [`src/xz.rs`](vendor/lzma-rust2/src/xz.rs)
checks a block header in one place for all readers. It refuses a number with
more bytes than it needs and an impossible packed size, and reports an unknown
filter or field as unsupported. All readers compare the size of the index in the
footer with the index. In [`src/decoder.rs`](vendor/lzma-rust2/src/decoder.rs),
ArcForge requests inlining for `LengthCoder::decode` on ARM64 in the
[LZMA and LZMA2 decoding loop](research/linux-archive-folder/solid/README.md).
For Linux and macOS on ARM64, ArcForge also specializes forward bit trees
by array size in [`src/range_dec.rs`](vendor/lzma-rust2/src/range_dec.rs).
[The comparison](research/linux-archive-folder/solid/decisions.md) includes
the experimental x86-64 variant as a patch for research only.
When the LZMA2 dictionary is smaller than a raw chunk,
[`lzma2_writer.rs`](vendor/lzma-rust2/src/enc/lzma2_writer.rs) requests the
same extra history that the memory estimate includes. This applies at
startup and each reset. [`encoder.rs`](vendor/lzma-rust2/src/enc/encoder.rs)
retains that history across window moves. The
[LZMA](vendor/lzma-rust2/src/enc/lzma_writer.rs) and
[MicroLZMA](vendor/lzma-rust2/src/enc/microlzma.rs) callers request no
additional history.
The fork omits upstream examples, benchmarks, and tests.
The [upstream Apache-2.0 license](vendor/lzma-rust2/LICENSE) is unchanged.

## ZIP writer source

[`vendor/zip`](vendor/zip/) contains the library source from
[`zip` 9.10.1](https://crates.io/crates/zip/9.10.1), published from
[upstream commit `2751e6df`](https://github.com/zip-rs/zip2/tree/2751e6df15df32d56d545951ce9a8333bbe2510c).
ArcForge adds the `deflate-miniz-oxide` feature to its `Cargo.toml` and
[`src/write/miniz_deflate.rs`](vendor/zip/src/write/miniz_deflate.rs), and
routes a Deflated entry whose level is negative to that writer in
[`src/write.rs`](vendor/zip/src/write.rs): `miniz_oxide_level(n)` asks for
miniz_oxide 0.9.1 at level `n`, called directly, where flate2 builds zlib-rs
for the whole program. ArcForge writes ZIP entries at Deflate levels 1 and
2 that way ([#875](https://github.com/stokaro/arcforge/issues/875)). ArcForge uses the
original library source and build manifest without importing upstream
examples, benchmarks, or tests; the published `Cargo.toml.orig` is kept as
it was. For ordered ZIP creation, ArcForge adds
[`src/write/prepared.rs`](vendor/zip/src/write/prepared.rs) and writer
methods in [`src/write.rs`](vendor/zip/src/write.rs). A worker can
compress a small unencrypted entry using the writer's existing backend
and level. The archive writer still owns the entry order, headers and
directory. The [upstream MIT license](vendor/zip/LICENSE) is unchanged.

## winit source

ArcForge builds `winit` 0.30.13 from a pinned commit of the
[`arcforge/public-macos-api` branch of stokaro/winit](https://github.com/stokaro/winit/tree/arcforge/public-macos-api),
a fork of [rust-windowing/winit](https://github.com/rust-windowing/winit)
that fixes X11 input method preedits after a commit, control characters
committed during a composition, Escape during a composition, Windows
mouse presses that arrive before the move to their position, and the place
of a Windows window after a change of DPI. It exposes the
active Wayland pointer press for native drag sources, and uses only public
macOS API, which the Mac App Store requires. The
[winit inventory](docs/reference/winit.md) names the commit, its upstream
base and the modifications. The crate stays under the **Apache-2.0**
license, and the [dependency notices](licenses/dependencies.md) include it.

## Uturis source

The desktop application decodes the pictures of previews with
`uturis-picture` and draws PDF pages with `uturis-pdf`. Both use
`uturis-base`, and all three come from
[stokaro/uturis](https://github.com/stokaro/uturis). The root `Cargo.toml`
pins a commit as a Git dependency. These three crates have the same owner
and the same [MIT license](LICENSE) as ArcForge, and most of their code
comes from ArcForge. The repository's
[list of origins](https://github.com/stokaro/uturis/blob/1d0c60c93c4e2da6953eb9c3a3038af279263d46/ORIGINS.md)
names the rest. The [dependency notices](licenses/dependencies.md) include
the crates that they use, and the changed copies of hayro.

## rars source

ArcForge builds the `rars` crate from the
[`arcforge` branch of stokaro/rars](https://github.com/stokaro/rars/tree/arcforge),
a fork of [bitplane/rars](https://github.com/bitplane/rars) that carries
ArcForge's modifications on top of upstream `master`. The root `Cargo.toml`
pins a commit of that branch as a Git dependency, and the
[rars inventory](docs/reference/rars.md) names the commit, its upstream base
and the modifications. The crate is under the **Apache-2.0** license, in the
branch's [`COPYING`](https://github.com/stokaro/rars/blob/arcforge/COPYING).
ArcForge's RAR provider builds it into the product, so the dependency notices
in [`licenses/dependencies.md`](licenses/dependencies.md) include `rars` and
the crates it uses; the RAR provider evaluation in `research/rars-eval`
builds it too.

ArcForge's tests read copies of some rars test archives from
[`tests/fixtures/rars`](tests/fixtures/rars/README.md), copied unchanged
from the pinned commit. Most were made for rars and are under its
Apache-2.0 license, whose full text is in
[`tests/fixtures/rars/COPYING`](tests/fixtures/rars/COPYING); three come
from libarchive (BSD-2-Clause) and two from rarfile (ISC), and the README
there lists them with their full notices.

The RAR 5 sample `tests/fixtures/rar-encrypted-comment.hex` was written by
the pinned rars from data this project wrote: two plain files and a comment
encrypted with the test password, as `encrypted_comment` in
`crates/core/src/archive/rar/encrypted_edit_tests.rs` writes them. The
RAR sample `tests/fixtures/rar-field-notes.hex` was made by the official
RAR 6.24 from text this project wrote; `scripts/generate_rar_fixture_inputs.py`
records how. The RAR 7 sample `tests/fixtures/rar-v70-dictionary.hex` was
made by the official RAR 7.23 for Linux, downloaded at run time into a
scratch container, from data this project wrote: a sparse 4400 MiB
`big.bin`, `a.txt` (3000 lines of `alpha line`), `b.txt` (3000 lines of
`beta line`) and `c.txt` (`gamma`), with
`rar a -m1 -mt2 -md5g v70.rar big.bin a.txt b.txt c.txt`, after which
`rar d v70.rar big.bin` removed the large file. Of the members left, RAR
packed `a.txt` and `b.txt` with RAR 7 compression and stored `c.txt`, all
with the 4480 MiB dictionary it chose for the large file. The RAR sample
`tests/fixtures/rar-v50-compat.hex` was made by the official RAR 7.23 for
Linux from words a xorshift generator picked (seeds 101, 202 and 303):
`first.txt` (20,000 bytes) and `second.txt` (30,000 bytes) with
`rar a -s -m1 -md128k -ds -qo- -y compat.rar first.txt second.txt`, then
`third.txt` (25,000 bytes) and a sparse 4100 MiB `zz.bin` appended with
`rar a -s -m1 -md4224m -ds -qo- -y compat.rar third.txt zz.bin`. RAR kept
the first two files' RAR 5 coded data and gave them RAR 7 headers with the
RAR5-compat flag and the 4224 MiB dictionary; the `zz.bin` file block was
then cut out, leaving every other byte as RAR wrote it. The same archive is
a fixture of the pinned rars. The solid RAR 7
sample `tests/fixtures/rar-v70-solid.hex` was made by the official RAR 7.23
for Linux in a scratch container, from text this project wrote: `a.txt`
(1000 lines of `alpha line`), `b.txt` (900 of `beta line`), `c.txt` (700
of `gamma line`), `d.txt` (500 of `delta line`) and a sparse 4100 MiB
`zz.bin`, with `rar a -s -m3 -md4224m -ds -qo- solid7.rar a.txt b.txt c.txt
d.txt zz.bin`. RAR packed the four text files in one solid stream with RAR 7
compression and the 4224 MiB dictionary it chose for the large file. As
`rar d` would pack a solid archive again, the `zz.bin` file block was cut
out instead, leaving RAR's other bytes as it wrote them; UnRAR 7.23 tests
the result with `-md4224m`. The RAR 4 volume
set `tests/fixtures/rar4-stdin-volumes.hex` (three volumes, each as its name
and then its bytes in hexadecimal) was made by the official RAR 6.24 for
macOS from standard input: 5000 bytes from Python's `random.Random(84)`
(SHA-256 `e9ce086ae75dc73c943de4be920d9387659c3db17d8350210e07d0ec9b66449b`),
with `rar a -ma4 -m0 -idq -sistdin.bin -v2k set.rar`. The recovery volume
sets `tests/fixtures/rar-recovery-volumes.hex` (twelve files in the same
form) were made by the same RAR 6.24 for macOS from 3000 bytes from
Python's `random.Random(491)` named `data.bin` (SHA-256
`360822d9ac30b81ff69fdeb094dce9c80641bb9f79ef27b1f320fbae6f79eea2`), with
`rar a -ma4 -m0 -idq -v1k -rv2 ../out/rev3.rar data.bin` and the same
command with `-ma5` and `rev5.rar`: four volumes and two recovery volumes
each. With the second volume of each set deleted, `rar rc` rebuilt it from
the recovery volumes byte for byte. The RAR 5 archives
`tests/fixtures/rar-header-encrypted-quick-open.hex` (three files in the
same form) were made by the official RAR 7.23 for macOS from a folder
`Quick Open` this project wrote: `alpha.txt` (the lines `alpha line 1` to
`alpha line 120`), `beta.txt` (`beta line 1` to `beta line 80`), an empty
`empty.txt` and `notes/gamma.txt` (`gamma`), with the comment
`A header-encrypted sample for ArcForge.`, with
`rar a -ma5 -m3 -hpquick-open -qo+ -rr5% -zcomment.txt -idq services.rar "Quick Open"`,
the same command without `-rr5%` and `-zcomment.txt` for `bare.rar`, and
that one with `-s` for `solid.rar`. No RAR program is part of the
repository.

The evaluation downloads its third-party test archives at pinned commits
instead of committing them: libarchive's RAR fixtures (BSD-2-Clause) and the
rars repository's legacy fixtures (Apache-2.0). The archives it commits under
`research/rars-eval/corpus/reference` were made by RAR 7.23 from data the
harness generates.

## burnout-wim decompressors

The XPRESS, LZX and LZMS decompressors of the WIM reader, in
`crates/core/src/archive/wim/codec/`, are adapted from the published crate
[`burnout-wim` 3.4.1](https://crates.io/crates/burnout-wim/3.4.1) by Stiven
Gjekaj, SHA-256
`d5cb37a45c1bf7804a4e528714008ac549cf7fa8b988fe252c49fea2673a197a`, under the
[MIT license](licenses/burnout-wim-MIT.txt). Its LZMS code is a port of
wimlib code by Eric Biggers, who permitted the port under the MIT license on
2026-11-13. The upstream repository is GPL-3.0 since 2026-12-07, so ArcForge
takes nothing newer than that crate. The
[reuse inventory](docs/burnout-wim-reuse.md) lists the files and changes.

## unretro StuffIt reader

The StuffIt reader in `crates/core/src/archive/views/mac/stuffit/` is a port
of the StuffIt modules of the published crate
[`unretro` 0.3.0](https://crates.io/crates/unretro/0.3.0), SHA-256
`b5b8d5d167956e07702ea6bc1ff0aea9cd9b9d428d2558ee5abb502b9bcf6442`, revision
[`9f4eddada24be567202a789912a0df2e1ece8390`](https://github.com/rickardp/unretro/tree/9f4eddada24be567202a789912a0df2e1ece8390).
Copyright (c) 2025 Rickard L. The crate is under MIT OR Apache-2.0; ArcForge
takes it under the [MIT license](licenses/unretro-MIT.txt). The
[reuse inventory](docs/reference/unretro.md) lists the files and changes.

## unretro ARJ decoders

The decoders of ARJ methods 1 to 4, in `crates/core/src/archive/arj/decode.rs`,
and the header layout in `format.rs` beside it are ported from the published
crate [`unretro` 0.3.0](https://crates.io/crates/unretro/0.3.0), SHA-256
`b5b8d5d167956e07702ea6bc1ff0aea9cd9b9d428d2558ee5abb502b9bcf6442`. ArcForge
selects **MIT** from the upstream MIT OR Apache-2.0 choice; copyright (c) 2025
Rickard L, [full notice](licenses/unretro-MIT.txt). The
[reuse inventory](docs/reference/unretro.md) lists the files and changes.

## deark ARC layout and decoders

The layout of classic ARC archives in `crates/core/src/archive/arc/format.rs`
and the decoders of methods 3 to 6 in `decode.rs` beside it follow
[deark](https://github.com/jsummers/deark), revision
[`316a2c52a3c54ec7fc81a211f2ffd376329026c0`](https://github.com/jsummers/deark/tree/316a2c52a3c54ec7fc81a211f2ffd376329026c0).
Copyright (C) 2016-2026 Jason Summers, [full notice](licenses/deark-MIT.txt).
The [reuse inventory](docs/reference/deark.md) lists the files and changes.

## acefile ACE decoder

The layout of ACE archives, their decoders and their cipher in
`crates/core/src/archive/ace` are ported from
[acefile](https://github.com/droe/acefile), revision
[`11ed076ae19e8228148731cfbc05f019a395b3b9`](https://github.com/droe/acefile/tree/11ed076ae19e8228148731cfbc05f019a395b3b9).
Copyright (c) 2017-2026 Daniel Roethlisberger and contributors, BSD-2-Clause,
[full notice](licenses/acefile-BSD-2-Clause.txt). The
[reuse inventory](docs/reference/acefile.md) lists the files and changes.

## chm-rs CHM parser

The headers, the directory and the compressed section of CHM files, in
`crates/core/src/archive/chm/format.rs` and `lzx.rs` beside it, are ported from
the published crate [`chm-rs` 0.3.0](https://crates.io/crates/chm-rs/0.3.0),
SHA-256 `b741c3aff2893635ddadfc0b07c7242183afd29f4350c135063eb6d6f1f55f07`.
ArcForge selects **Apache-2.0** from the upstream Apache-2.0 OR
LGPL-2.1-or-later choice; copyright 2026 Mikhail Gusarov,
[full notice](licenses/chm-rs-Apache-2.0.txt). ArcForge changed both files; the
[reuse inventory](docs/reference/chm-rs-reuse.md) lists the changes.

## unshield layout of InstallShield cabinets

The layout of InstallShield cabinets and the decoding of their files in
`crates/core/src/archive/installshield/cab` follow
[unshield](https://github.com/twogood/unshield), revision
[`6f14d7a7a8273ba0fffb21bfd4d0c3736c4eb9ce`](https://github.com/twogood/unshield/tree/6f14d7a7a8273ba0fffb21bfd4d0c3736c4eb9ce).
Copyright (c) 2003 David Eriksson. [MIT license](licenses/unshield-MIT.txt).
The [reuse inventory](docs/reference/installshield.md) lists the files and
changes.

## ISx layout of InstallShield Setup programs

The records of Setup programs and the decoding of their files in
`crates/core/src/archive/installshield/setup` follow
[ISx](https://github.com/lifenjoiner/ISx), revision
[`3c4177ddd0519244490ff8e78d380110c8dacdc8`](https://github.com/lifenjoiner/ISx/tree/3c4177ddd0519244490ff8e78d380110c8dacdc8).
Copyright (c) 2017 lifenjoiner. [MIT license](licenses/ISx-MIT.txt). The
[reuse inventory](docs/reference/installshield.md) lists the changes.

## Gentee decoder and archive layout of CreateInstall setups

The LZGE decoder in `crates/core/src/archive/installers/lzge.rs` is ported from
[c-gentee](https://github.com/gentee/c-gentee), revision
[`f231d698ef7ed54406888619427db7432dccec0e`](https://github.com/gentee/c-gentee/tree/f231d698ef7ed54406888619427db7432dccec0e),
and the layout of the launcher and of the GEA archive in `createinstall.rs`
beside it follows the same sources. Copyright (c) 2006-2014 The Gentee Group.
[MIT license](licenses/gentee-MIT.txt). One file in the test setup
`tests/fixtures/installers/createinstall.exe` was packed by the encoder of that
revision. The [reuse inventory](docs/reference/gentee.md) lists the changes.

## Inno Setup layout of installers

The records of Inno Setup installers, their password check and keys, the rule
for constants in a path and the filter for programs, in
`crates/core/src/archive/package/inno`, follow the Pascal sources of
[Inno Setup](https://github.com/jrsoftware/issrc) at the tags `is-5_5_0` to
`is-7_1_1`, the last of which is revision
[`2527da77ff7983514f535d19391a748c5d898336`](https://github.com/jrsoftware/issrc/tree/2527da77ff7983514f535d19391a748c5d898336).
The table of records in `tests/fixtures/inno/records.txt` is made from them.
Copyright (C) 1997-2026 Jordan Russell, portions copyright (C) 2000-2026 Martijn
Laan, https://jrsoftware.org/. [Inno Setup License](licenses/inno-setup.txt).
ArcForge's code is not the original software: it is written in Rust and only
reads. The [reuse inventory](docs/reference/inno-setup.md) lists what was taken.

## NSIS installer layout

The layout of NSIS installers, their string codes and their instructions in
`crates/core/src/archive/package/nsis.rs` and `nsis` beside it follow the source
of [NSIS](https://nsis.sourceforge.io/) 3.11, and so does the table of languages
in `crates/core/src/archive/code_page.rs`. `input/nsis_bzip2.rs` follows its form
of bzip2. Copyright (C) 1999-2025 Contributors, and for bzip2
(C) 1996-2000 Julian R Seward.
[zlib/libpng and bzip2 licenses](licenses/nsis-Zlib.txt). The
[reuse inventory](docs/reference/nsis.md) lists the files and changes.

## StormLib decoders of MPQ archives

[`huffman.rs`](crates/core/src/archive/engines/mpq/huffman.rs) and
[`adpcm.rs`](crates/core/src/archive/engines/mpq/adpcm.rs) are ported from
[StormLib](https://github.com/ladislav-zezula/StormLib), revision
[`d60b7e6d3501474f4d92c7b9c752a37e78385f67`](https://github.com/ladislav-zezula/StormLib/tree/d60b7e6d3501474f4d92c7b9c752a37e78385f67),
and the reader beside them follows its description of the format. Copyright (c)
1999-2013 Ladislav Zezula. [MIT license](licenses/stormlib-MIT.txt). The
[reuse inventory](docs/reference/stormlib.md) lists the changes.

## blast decoder and unshield layout of InstallShield archives

The decoder of the PKWARE Data Compression Library in
`crates/core/src/archive/installshield/dcl.rs` is an altered version of
`blast.c` 1.3 from
[zlib's `contrib/blast`](https://github.com/madler/zlib/tree/v1.3.1/contrib/blast).
Copyright (C) 2003, 2012, 2013 Mark Adler.
[zlib license](licenses/blast-Zlib.txt).

The layout of InstallShield 3 archives in `z.rs` beside it follows
[unshield 0.2.0](https://github.com/agrif/unshield), revision
[`118bc362b576f68ac4fad59237585aa8cc541bc9`](https://github.com/agrif/unshield/tree/118bc362b576f68ac4fad59237585aa8cc541bc9).
Copyright (c) 2020 Aaron Griffith.
[MIT license](licenses/agrif-unshield-MIT.txt). The test archive
`tests/fixtures/installshield/demo.z` comes from the same revision.

The test archives `medium.Z` and `stored.Z` in the same folder come from
[wfr/unshieldv3](https://github.com/wfr/unshieldv3), revision
[`4e5700fb97ba9f0338b49c1031834ce42177f265`](https://github.com/wfr/unshieldv3/tree/4e5700fb97ba9f0338b49c1031834ce42177f265),
unchanged but for their names. Copyright (c) 2019 Wolfgang Frisch.
**Apache-2.0**; the archives themselves hold the
[text of the license](licenses/chm-rs-Apache-2.0.txt). They are used by tests
only.

The [reuse inventory](docs/reference/installshield.md) lists the files and
changes.

## lhasa LHARK decoder

The LHARK decoder in `crates/core/src/archive/lha/lhark.rs` is a port of the
LHARK parts of [lhasa](https://github.com/fragglet/lhasa), revision
[`75ed83559f23e9538e0045c62f53f77ab03d03d6`](https://github.com/fragglet/lhasa/tree/75ed83559f23e9538e0045c62f53f77ab03d03d6).
Copyright (c) 2011-2025, Simon Howard. [ISC license](licenses/lhasa-ISC.txt).
The other LHA decoders come from the `delharc` crate, which is based on lhasa,
so this notice is for them too. The
[reuse inventory](docs/reference/lhasa.md) lists the files and changes.

## lhasa LHA test archives

The LHA tests read 20 archives from lhasa's test suite at the same revision,
unchanged but for their names, in
[`tests/fixtures/lhasa-lha`](tests/fixtures/lhasa-lha/README.md). They are
under the same [ISC license](licenses/lhasa-ISC.txt). Several hold the text of
a GNU license or of the MIT license as the file to pack.

## libarchive LHA test archives

The LHA tests read seven archives from libarchive's test suite, uudecoded
and otherwise unchanged, at commit `313aa1fa10b657de791e3202c168a6c833bc3543`
(tag `v3.7.4`), in
[`tests/fixtures/libarchive-lha`](tests/fixtures/libarchive-lha/README.md).
They are under libarchive's **BSD-2-Clause** license; the test sources that
use them carry "Copyright (c) 2008, 2010 Michihiro NAKAJIMA" and "Copyright
(c) 2011 Michihiro NAKAJIMA", and the README there gives the full license
text. ArcForge does not ship or link libarchive.

## Midnight Commander compatibility host

The optional [Midnight Commander compatibility patch](integrations/midnight-commander/host/README.md)
adapts the `lib/util.h`, `lib/utilunix.c`, and `src/vfs/extfs/extfs.c`
sources from upstream Midnight Commander 4.8.33, commit
`e7e21869da5a2651ebccce5274e47fb3e607eba6`. The upstream copyright notices
are retained. The complete [GNU GPL version 3](integrations/midnight-commander/host/COPYING)
accompanies the GPL-3.0-or-later patch. The patched executable is built
and run separately from the ArcForge programs.

## Windows App SDK runtime

The Windows builds carry files of Microsoft's Windows App SDK in their
original form. [`release/windows/winui.json`](release/windows/winui.json) has
the packages, their versions and the hash of each file. They are under
[Microsoft's license terms](release/windows/windows-app-sdk/LICENSE.txt), not
under a license of ArcForge, and have
[notices of their own](release/windows/windows-app-sdk/NOTICE.txt).
[ArcForge for Windows terms](release/windows/TERMS.txt) accompany both
the installer payload and the portable build. No source
of the Windows App SDK is in this repository.

## Assets and dependencies

ArtCraft marks, wordmarks, and the shared raven app icon are excluded from the upstream code licenses and are not included in ArcForge. The renderer uses the PDF base fonts and other assets listed in its inventory.

Rust dependencies remain subject to their respective package licenses. `Cargo.lock` records the selected dependency graph; this file is an inventory of direct source reuse, not a claim that every transitive dependency is MIT. Binary distributions must retain the notices required by the dependencies and assets they actually contain.

The desktop currently enables `default_fonts` in **egui/eframe 0.38**. The font assets supplied by `epaint_default_fonts` retain their upstream font licenses. Their complete notices and original font copyright/license metadata are retained in [licenses/fonts/](licenses/fonts/README.md).

ArcForge carries a local copy of eframe 0.38.1 under the
[eframe MIT terms](vendor/eframe/LICENSE-MIT). The
[source inventory](docs/reference/eframe-accesskit.md) records the exact
release and the changes.

ArcForge also carries a local copy of smithay-clipboard 0.7.3 under the
[smithay-clipboard MIT terms](vendor/smithay-clipboard/LICENSE). Its data
device also takes files dropped on the archive window under Wayland; the
[source inventory](docs/reference/smithay-clipboard.md) records the exact
release and the changes.

ArcForge also carries a local copy of accesskit_macos 0.27.3 from
[upstream commit `6d0a5fef`](https://github.com/AccessKit/accesskit/tree/6d0a5fef47a2b4a4395b8689eb6db9d35874f7f8/adapters/macos),
under the [MIT](vendor/accesskit_macos/LICENSE-MIT) or
[Apache-2.0](vendor/accesskit_macos/LICENSE-APACHE) terms, with the
[Chromium BSD terms](vendor/accesskit_macos/LICENSE.chromium) for the parts
derived from Chromium. The [source
inventory](docs/reference/eframe-accesskit.md#outline-rows-and-panes-on-macos)
lists the changes: the state, level and index of outline rows, and panes as
groups.

ArcForge also embeds unmodified **Open Sans Regular and Semibold, internal Version 1.10**, from the fixed Debian `fonts-open-sans 1.11-2` source distribution as readable proportional fallbacks. These specific files are **Apache-2.0**, with original Google Corporation copyright records retained in [OpenSans-NOTICE.txt](licenses/fonts/OpenSans-NOTICE.txt) and the complete original [Apache license](licenses/fonts/OpenSans-Apache-2.0.txt). [Typography provenance](docs/reference/typography.md) records exact source URLs, hashes, actual weights, and the system-font selection boundary. Installed Apple/Microsoft fonts are read only at runtime on the corresponding user's system and are not redistributed in ArcForge.

On Windows, `arcforge-sfx.exe`, the program at the start of each self-extracting 7z archive ArcForge creates, is ArcForge's own MIT code built with **sevenz-rust2 0.30.0** and **lzma-rust2 0.27.0** (Apache-2.0), **crc32fast** and **cfg-if** (MIT) and the Rust standard library (MIT). Such an archive leaves the bundle with its user, so the program carries these licenses in full: `arcforge-sfx.exe --licenses` prints [crates/sfx-windows/LICENSES.txt](crates/sfx-windows/LICENSES.txt), and a test checks its versions against `Cargo.lock`.

On Linux, the `arcforge-alert-gtk` helper links dynamically against the system's **GTK 4** and **libadwaita** libraries, both **LGPL-2.1-or-later**. The bundles do not contain them: the user's distribution supplies them, and the helper uses only their public interfaces through the MIT-licensed gtk-rs bindings listed in the dependency notices.

The development AppImage uses the MIT-licensed
[type2-runtime at `dd6cebed`](https://github.com/AppImage/type2-runtime/tree/dd6cebedcbddde9c82f89b011e8e1d40b6e43868).
The runtime kit includes the upstream source, the libfuse source and its upstream runtime patch,
ArcForge's [extract-and-run fixes](release/linux/appimage-runtime-fallback.patch),
the linked library notices, and the objects and instructions for relinking.
The complete kit accompanies the AppImage and is embedded in its payload.
[AppImage packaging and toolchain](docs/release.md#linux-development-appimage)

The full selected dependency terms and crate mappings are in [licenses/dependencies.md](licenses/dependencies.md). Original packaged and pinned upstream notices are preserved in [licenses/dependency-source-notices.md](licenses/dependency-source-notices.md), including copyright information absent from generic SPDX templates. These reports cover the active locked graph across all targets and activated workspace features, conservatively including build/development dependencies.

The unmodified `option-ext 0.2.0` transitive dependency retains **MPL-2.0**. Its complete original source archive is included in every binary bundle at `licenses/source/option-ext-0.2.0.crate`, with [source availability and extraction instructions](licenses/source/README.md). The MPL terms apply to that dependency; ArcForge's original source remains MIT.

The complete `licenses/` directory accompanies binary bundles. [licenses/dependencies.lock.json](licenses/dependencies.lock.json) records the input/output hashes checked by `cargo xtask notices`. See [maintenance instructions](licenses/README.md) for the pinned generator and regeneration procedure.
