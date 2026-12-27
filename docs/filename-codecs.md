# Explicit filename codec registry

[Native application captures](../screenshots/archive-usability/README.md) show
explicit CP850 selection and the resolved filename on macOS, Windows and Linux.

`FilenameEncoding::ALL` and `FilenameEncoding::codec()` in the shared core define
the supported choices, selector order, canonical serialized names, UI labels,
accepted aliases and mapping descriptions. GUI selectors, CLI help, parsing and
unsupported-label diagnostics consume that registry. `FilenameEncoding`
serializes through the canonical registry name, preserving all previously
serialized policy names. A name-policy override remains scoped to the current
document; persistent preferences are a separate feature.

Labels are matched ASCII case-insensitively, with no whitespace trimming or
operating-system alias expansion. `auto` is an archive policy, not a codec. It
reads undeclared names that are UTF-8 as such, and uses provisional CP437 for the
others. CP850 is an explicit choice and does not change that fallback.

## Names in UTF-8 without a mark

`zip` on Linux, the Finder and Perl's Archive::Zip write names in UTF-8 without the
flag for it ([#1110](https://github.com/stokaro/arcforge/issues/1110)). The bytes
say what they are, because bytes of an older encoding form valid UTF-8 only by
accident. So `auto` reads a name that is not ASCII, is valid UTF-8 and has no
declared encoding as UTF-8, and the name needs no choice. A name keeps the form it
has in the archive, composed (NFC) or decomposed (NFD), as the Finder stores it. The
metadata of such a file is found under `__MACOSX` as for any other. Info shows **Filename
encoding** with the number of such names. An encoding that you choose still wins.
The names of the same archive that are not UTF-8 follow the CP437 rule.

For short names the accident is not that rare. In CP866 the Russian word `рак`
(crayfish) is one Samaritan character in UTF-8. So in a ZIP a name is only sure when it has
**four or more characters** outside ASCII, or when the entry says that it does not
come from DOS, Windows or OS/2 (systems 0, 6, 10, 11 and 14 in "version made by").
A shorter name from these systems is provisional. It is shown as UTF-8, or in CP437
when another undeclared name of the archive is not UTF-8. RAR 1.5 to 4 has the same
rule for names without the Unicode field, except that a short one keeps the encoding
that is detected from all names. The short names of a FAT volume follow the rule of a
ZIP from DOS; its long names are Unicode. TAR, CPIO, AR, LHA from Unix, ARJ, ARC, ACE, CAB,
ISO 9660 images and the installer formats read every valid UTF-8 name as UTF-8.

The limit comes from a measurement with
[`scripts/measure_utf8_accidents.py`](../scripts/measure_utf8_accidents.py). It
encodes the words of a language in its DOS and Windows code pages and counts those
that are valid UTF-8, by the number of characters that UTF-8 makes of them.

| Language | Encoding | Words | UTF-8 with 1 to 3 characters | in capitals | with 4 or more |
| --- | --- | --- | --- | --- | --- |
| Russian | CP866 | 146,269 | 0.308% | 0 | 0.0027% |
| Russian | Windows-1251 | 146,269 | 0 | 0.0014% | 0 |
| German | CP850 | 77,580 | 0 | 0 | 0 |
| German | Windows-1252 | 77,580 | 0 | 0 | 0 |
| Polish | CP852 | 122,663 | 0 | 0.0041% | 0 |
| Polish | Windows-1250 | 122,663 | 0.033% | 2.220% | 0 |
| Greek | CP737 | 827,783 | 0.026% | 0.013% | 0 |
| Greek | Windows-1253 | 828,806 | 0 | 0.0006% | 0 |
| Japanese | CP932 | 340,170 | 0.044% | | 0 |
| Chinese | CP936 | 349,040 | 1.497% | | 0.0315% |
| Chinese | CP950 | 130,903 | 0.360% | | 0.0008% |
| Korean | CP949 | 99,745 | 0.192% | | 0.0020% |

Two random words with a space between them are UTF-8 in 0.023% of the cases in
CP936, in 0.0007% in CP866, and never in the others.

The words are those of hunspell for Russian, Polish, Greek and Korean, of
`wngerman`, of the SKK dictionary L and of jieba, all from Debian 13. Capitals
matter: in Windows-1250 `ÓŁ` is one Cyrillic letter in UTF-8, so 2.2% of the
Polish words in capitals are valid UTF-8, and nearly all of them with one
character. No German word is. With four characters the most is 0.03%, for Chinese
in GBK, and a whole archive of such names does not happen.

| Canonical name | Accepted aliases | Exact mapping |
| --- | --- | --- |
| `utf-8` | `utf8` | Strict UTF-8; BOM remains U+FEFF |
| `cp437` | `ibm437` | Retained zip-rs 9.8.2 CP437 table; ASCII/control bytes retain their code points |
| `cp737` | `ibm737` | Unicode's Microsoft `CP737.TXT` table, from CPython's `cp737` codec; all 256 bytes defined |
| `cp775` | `ibm775` | Unicode's Microsoft `CP775.TXT` table, from CPython's `cp775` codec; all 256 bytes defined |
| `cp850` | `ibm850`, `850`, `csPC850Multilingual` | Unicode `cp850_DOSLatin1` table 2.00, 1996-04-24; all 256 bytes defined |
| `cp852` | `ibm852` | Unicode's Microsoft `CP852.TXT` table, from CPython's `cp852` codec; all 256 bytes defined |
| `cp857` | `ibm857` | Unicode's Microsoft `CP857.TXT` table, from CPython's `cp857` codec; 0xD5, 0xE7 and 0xF2 are undefined |
| `cp862` | `ibm862` | Unicode's Microsoft `CP862.TXT` table, from CPython's `cp862` codec; all 256 bytes defined |
| `cp866` | `ibm866` | `encoding_rs` 0.8.44 IBM866 (WHATWG) |
| `windows-874` | `cp874` | `encoding_rs` 0.8.44 windows-874 (WHATWG), including C1 mappings for historical undefined bytes; 0xDB–0xDE and 0xFC–0xFF are undefined |
| `windows-1250` | `cp1250` | `encoding_rs` 0.8.44 windows-1250 (WHATWG), including C1 mappings for historical undefined bytes |
| `windows-1251` | `cp1251` | `encoding_rs` 0.8.44 windows-1251 (WHATWG), including 0x98 → U+0098 |
| `windows-1252` | `cp1252` | `encoding_rs` 0.8.44 windows-1252 (WHATWG), including C1 mappings for historical undefined bytes |
| `windows-1253` | `cp1253` | `encoding_rs` 0.8.44 windows-1253 (WHATWG), including C1 mappings for historical undefined bytes; 0xAA, 0xD2 and 0xFF are undefined |
| `windows-1254` | `cp1254` | `encoding_rs` 0.8.44 windows-1254 (WHATWG), including C1 mappings for historical undefined bytes |
| `windows-1255` | `cp1255` | `encoding_rs` 0.8.44 windows-1255 (WHATWG), including C1 mappings for historical undefined bytes and 0xCA → U+05BA; 0xD9–0xDF, 0xFB, 0xFC and 0xFF are undefined |
| `windows-1256` | `cp1256` | `encoding_rs` 0.8.44 windows-1256 (WHATWG), all 256 bytes defined |
| `windows-1257` | `cp1257` | `encoding_rs` 0.8.44 windows-1257 (WHATWG), including C1 mappings for historical undefined bytes; 0xA1 and 0xA5 are undefined |
| `windows-1258` | `cp1258` | `encoding_rs` 0.8.44 windows-1258 (WHATWG), including C1 mappings for historical undefined bytes |
| `koi8-r` | none | `encoding_rs` 0.8.44 KOI8-R (WHATWG) |
| `koi8-u` | none | `encoding_rs` 0.8.44 KOI8-U (WHATWG), including 0xAE/0xBE → U+045E/U+040E |
| `shift-jis` | `shift_jis` | `encoding_rs` 0.8.44 Shift_JIS (WHATWG) |
| `gbk` | none | `encoding_rs` 0.8.44 GBK (WHATWG) |
| `big5` | none | `encoding_rs` 0.8.44 Big5 (WHATWG) |
| `euc-kr` | none | `encoding_rs` 0.8.44 EUC-KR (WHATWG) |

All codecs decode without replacement, BOM switching, Unicode normalization or
best-fit substitution. Invalid UTF-8/multibyte sequences leave an invalid name
and the original byte evidence. Defined control characters remain controls in
the interpreted value and are escaped for display; destination validation still
rejects unsafe names. Decoding completes before any separator/path checks, so
the valid Shift JIS bytes `95 5c` yield `表`, not a path boundary.

A byte that the table above calls undefined makes a name invalid, as an invalid
multibyte sequence does. The name shows its bytes, for example `\x61\xd5`, and
an extraction uses that name, or on Linux the bytes, until you choose an encoding
that defines them. Windows-1258
has separate bytes for some Vietnamese tone marks. They stay separate
characters in the name, because nothing is normalized.

The order is UTF-8, the DOS code pages, the Windows code pages, KOI8 and then
the East Asian encodings, each group by number. The label of a code page names
its languages, for example **CP852 (DOS Central European)** and **Windows-1253
(Greek)**.

Names are only decoded with these codecs. A name that ArcForge writes, in a new
archive, a rename or a conversion, is in UTF-8 or in what the format prescribes.
A TAR archive without PAX headers whose names are in an older encoding takes
only ASCII for a new name, and another name is refused with this reason.

## Historical code pages and web mappings

The web-oriented mapping is an exact contract, not a claim that every historical
decoder with a similar name agrees. Existing `cp1251` and `cp1252` aliases retain
their previous ArcForge semantics. The mapping in the registry names WHATWG, and
the label in the menu names the languages.

- [WHATWG windows-1251](https://encoding.spec.whatwg.org/index-windows-1251.txt)
  assigns U+0098 to historical undefined byte 0x98.
- [WHATWG windows-1252](https://encoding.spec.whatwg.org/index-windows-1252.txt)
  assigns the corresponding C1 code points to 0x81, 0x8D, 0x8F, 0x90 and 0x9D.
  At 0x80 it yields the euro sign; true ISO-8859-1 yields U+0080. Consequently
  `iso-8859-1` and `latin1` are rejected instead of selecting Windows-1252.
- The other Windows pages agree with the codecs of CPython, except that their
  undefined bytes 0x80–0x9F have the corresponding C1 code points, and that
  [WHATWG windows-1255](https://encoding.spec.whatwg.org/index-windows-1255.txt)
  assigns U+05BA to 0xCA. Undefined bytes from 0xA0 on stay undefined.
- [WHATWG KOI8-U](https://encoding.spec.whatwg.org/index-koi8-u.txt) assigns
  Belarusian `ў`/`Ў` at 0xAE/0xBE; historical KOI8-U decoders such as Python's use
  box-drawing characters there. Current decoding is preserved and labelled.
- The [WHATWG multibyte algorithms and indexes](https://encoding.spec.whatwg.org/)
  include mappings beyond historical base encodings. For example `81 60` in
  Shift JIS yields U+FF5E, Big5 `88 62` yields U+00CA followed by U+0304, and
  EUC-KR `81 41` yields U+AC02. Strict invalid/truncated sequences are rejected.

`cp932`, `cp936`, `cp949`, `cp950` and their `windows-...` spellings are not
registered. No complete equivalence to these Windows mapping tables has been
established; an approximate label match or a few agreeing vectors is insufficient
to add an alias. In particular, valid WHATWG labels do not enable the much broader
[web label alias set](https://encoding.spec.whatwg.org/#names-and-labels).

These choices affect filenames only. They do not decode file contents, comments
or passwords, rewrite header bytes, bypass valid EFS/Unicode Path declarations,
or weaken extraction validation. Explicit recovery remains a separate action.

## CP850 provenance and verification

The source is Microsoft's `cp850_DOSLatin1` mapping distributed by Unicode:

- [Original CP850.TXT](https://www.unicode.org/Public/MAPPINGS/VENDORS/MICSFT/PC/CP850.TXT),
  Unicode version 2.0, table version 2.00, dated 1996-04-24.
- An unchanged copy is retained in
  [`tests/fixtures/unicode-cp850.txt`](../tests/fixtures/unicode-cp850.txt).
  SHA-256: `ffdcc3c1c72f1aef600a63547100ef3dc452a09ad84923d382085519751c7479`.
- The production high-byte lookup table in
  [`names.rs`](../crates/core/src/archive/names.rs) is derived from rows 0x80–0xFF.
  Bytes 0x00–0x7F use the matching identity mapping. No other source code is copied.
- Full [Unicode License v3](../licenses/Unicode-3.0.txt), copyright
  © 1991–2026 Unicode, Inc., accompanies the data and derived table. Retrieved
  from [Unicode](https://www.unicode.org/license.txt) on 2026-11-28; license SHA-256
  `e7a93b009565cfce55919a381437ac4db883e9da2126fa28b91d12732bc53d96`.
  The complete `licenses/` directory is already included in development bundles.

## CP737, CP775, CP852, CP857 and CP862 provenance

The tables in
[`names/dos_pages.rs`](../crates/core/src/archive/names/dos_pages.rs) are
written by
[`scripts/generate_filename_codec_vectors.py`](../scripts/generate_filename_codec_vectors.py)
from the codecs of CPython 3.12.16. Each of these codecs says that it is
generated from Unicode's file `VENDORS/MICSFT/PC/CP….TXT`, of the same series
as CP850.TXT. The Unicode License v3 above covers them. The files themselves are
not in this repository.

The test vectors of these five pages come from the same codecs, so they show
that the tables are used correctly and not that they are right. For that,
`--compare-iconv` compares all DOS pages with the `iconv` program, byte by byte,
undefined bytes included. The tables of glibc 2.41 agree.

## Tests

Tests compare every CP850 byte against the published file, and every supported
single-byte codec against vectors generated by CPython 3.12.16 plus
the explicitly documented WHATWG differences. The offline generator is
[`scripts/generate_filename_codec_vectors.py`](../scripts/generate_filename_codec_vectors.py);
normal Rust tests consume the committed vector file without Python or network
access. Registry tests check accepted aliases and rejected near-matches; CLI tests
check canonical policy serialization, generated help, diagnostics, payload/source
preservation and identical results under `C`, `C.UTF-8` and `tr_TR.UTF-8` environment
values. The CLI does not initialize or consult an OS locale. Provider tests verify
that CP850 interpretation precedes path preflight and that nothing is written
outside of the destination.
