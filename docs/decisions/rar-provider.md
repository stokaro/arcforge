# Decision: RAR provider

Status: accepted, 2026-12-03. Issues: #5, #81, #82. Implementation: #83, #423.
Evidence: [RAR provider evaluation](../verification/rars-evaluation.md).

## Context

ArcForge needs to read RAR archives of every generation, create RAR 5
archives, edit them (rename, delete) and repair them from recovery records.
Until now the plan was to read RAR natively and to create RAR only through
an optional external `rar` program.

The options were:

- **External `rar` and `unrar` only.** Complete and authoritative, but
  proprietary, not redistributable with ArcForge, not available on every
  target, and driven through a command line instead of an API with progress,
  limits and cancellation.
- **libarchive.** Reads RAR 4 and RAR 5 archives in C, but cannot create,
  edit or repair them, does not decode RAR 1.4 to 2.0 compression and refuses
  solid RAR 4 archives.
- **The UnRAR source.** Its license forbids using it to recreate the RAR
  compression algorithm, and it only reads.
- **rars**, a Rust crate under Apache-2.0: reads RAR 1.3 to RAR 7, writes the
  same range with encryption, volumes and recovery records, edits and
  repairs, with resource limits and cancellation through its API.

## Decision

ArcForge adopts rars for all four operations, through its own build on the
[`arcforge` branch of stokaro/rars](https://github.com/stokaro/rars/tree/arcforge),
and keeps the external `rar` program as an optional, versioned fallback. Each operation is decided separately.

### Reading: adopt

rars reads 131 of 137 independent archives exactly as UnRAR 7.23 does, from
RAR 1.3 (DOS) to RAR 7.23, including solid archives, PPMd, all filters,
encryption, encrypted headers, volumes, links and SFX archives. Of the six
exceptions, four are malformed or crafted archives that rars refuses and
UnRAR accepts; refusing returns an error, never wrong bytes. The adapter
(#83) shows an older file version the way UnRAR does (`name`, with the
version separately) rather than rars's `name;N`.

Reading stays inside rars's resource limits (dictionary, output, header
count), and the adapter sets them. Cancellation reaches a reading member in
about 3 ms.

rars reads RAR 7 archives with dictionaries over 4 GiB. On RAR 7.23's
archive with a 4224 MiB dictionary it lists, tests and extracts the same
names, sizes and SHA-256 as UnRAR 7.23 with `-md4224m`, in the same test
time (2.3 s) and 0.8 s more for extraction (5.0 s), with the whole dictionary
in memory, as UnRAR holds it (4,252 MiB against 4,237 MiB). RAR and UnRAR
refuse such an archive unless `-md` or `-mdx` allows it. Until #583 the
provider kept the same 4 GiB default and refused each such entry before
decoding. #583 met the conditions #405 set for reading larger dictionaries:

- The user allows it, as RAR's `-md` does: a read whose window needs more
  than 4 GiB waits for the desktop's memory alert or `--max-memory-bytes`,
  even when the memory is there, and names the amount.
- The memory is there: the need is checked against available memory by the
  [decoder memory rule](decoder-memory.md) before rars decodes anything.
  The need is what the window can hold, the smaller of the dictionary and
  the data it reaches, since rars grows the window with the output; a small
  file with a huge declared dictionary takes little memory.
- The work runs off the UI thread with progress and cancellation, as it
  does now.
- Evidence beyond 4224 MiB: RAR 7.23's archive with a 4224 MiB dictionary
  for files of 10 and 64 MiB, the same archive with its headers patched to
  64 GiB, and patched test archives for the 64 GiB maximum, solid streams
  and windows over 4 GiB (see the
  [evaluation](../verification/rars-evaluation.md#rar-7-dictionaries-over-4-gib)).
  A real archive whose data reaches more than 4224 MiB back is not tested:
  writing one needs RAR's 2.5 times the dictionary in memory.

A dictionary over RAR 7's 64 GiB is refused for its entry as unsupported,
as UnRAR reads such a file as an unknown version.

### Writing: adopt, with RAR's levels by default

ArcForge creates RAR 5 archives with rars and keeps its output as close to
official RAR as it can, without pretending to be RAR: the producer record
rars adds names ArcForge's build (`rars/0.13.3+arcforge`), and official RAR
drops it when it updates the archive.

- **Levels follow RAR.** The rar-like ladder, which ArcForge added and
  upstream merged (bitplane/rars#1001) and made its only one, with
  ArcForge's level 3 to 5 settings on top (#403), makes levels 1, 2, 4 and 5 pack
  within 0.9 percent of RAR 7.23 at the same level on the evaluation's
  benchmark set. Level 3, which parses lazily since rars `fda3ff61` where
  that packs smaller or codes faster, packs that set 1.3 percent smaller
  than RAR, but source code and executables about 8 percent larger, as it
  did before (#403). UnRAR 7.23 reads every archive rars
  wrote in the evaluation: all levels, solid, volumes, passwords, encrypted
  headers, comments, BLAKE2, lock, quick open and recovery records.
- **A smaller path is offered separately.** rars 0.13.2's own ladder
  packs 3 to 5 percent smaller than RAR at the same level, at 3.4 to 5.9
  times RAR's CPU time. Upstream dropped it (bc9c9009); ArcForge keeps its
  level 5 as a row of its own levels and offers it for RAR 5 as "Smallest
  (slower than RAR)" after RAR's five levels, which stay
  the default: in New Archive and as `create --level smallest` in the CLI.
  Against RAR 6.24 at `-m5` it packs 4.3 to 4.5 percent smaller at 6 to 9
  times RAR's wall time, and its archives open in official RAR and UnRAR
  like any other.
- **ArcForge decides its RAR 5 levels.** Each level, and Smallest, is a
  row of settings in ArcForge's own code (`crates/core/src/archive/rar/levels.rs`)
  that it hands to rars knob by knob through `Rar50Settings`, an API its
  build of rars adds and that upstream can take (#629). Before, the levels
  were values in commits of the fork, so every sync had to carry them and
  a knob upstream turned on for its own ladder reached ArcForge's. The fork
  now keeps only the mechanisms, as knobs no level of rars's ladder turns
  on. The move changed no byte ArcForge writes, and a test pins what each
  level packs.
  RAR 4 still packs at rars's levels.
- **Older formats are a compatibility option.** RAR 7 no longer creates RAR
  1.5 to 4 archives. rars can, and UnRAR reads all of them. ArcForge offers
  them only as an explicit choice for old readers, never by default, and
  offers passwords only for RAR 2.9 and later, because the older ciphers are
  broken. libarchive refuses solid RAR 4 archives, official RAR's included,
  so when the user picks RAR 4 with solid packing, ArcForge says that tools
  built on libarchive (bsdtar, several Linux file managers) will not open
  the archive. ArcForge reads RAR through rars, not libarchive. Non-ASCII
  names are a second limit: RAR 1.5 and 2.0 cannot store them portably, and
  rars writes RAR 2.9 names without the Unicode name field, so Windows
  readers show them in the OEM code page. ArcForge warns about such names
  in these formats until #410 fixes RAR 2.9.
- **The RAR 7 target is not offered.** It matters only for dictionaries
  over 4 GiB: RAR 7.23 writes RAR 5's member format up to 4 GiB. rars
  cannot write such an archive on a real machine. For the smallest size,
  4224 MiB, its writer asks for 72 GiB of working memory, where official
  RAR uses 10.2 GiB. Stock rars also declared the requested dictionary for
  small input, which RAR fits down, so RAR and UnRAR refused such an
  archive without `-md`. ArcForge's build fits it as RAR does and writes a
  v50 member up to 4 GiB (#443). ArcForge could offer the target once rars
  writes a real archive over 4 GiB within about RAR's memory (2.5 times the
  dictionary at 4224 MiB) and UnRAR 7.23 tests the result.

With the RAR-like tuning, levels 1 and 2 create archives as fast as official
RAR. At adoption levels 3 to 5 took 1.3 to 2.2 times its wall and CPU time
on a quiet machine. Since #403 they take 0.73 to 1.17 times its wall time
and 0.90 to 1.17 times its CPU time, except non-solid level 3, which used
1.25 to 1.36 times its CPU time until its lazy parse (rars `fda3ff61`). On
the same data level 3 now takes 0.74 and 0.72 times RAR 7.23's wall time
and 0.82 and 0.63 times its CPU time, non-solid and solid, and up to 1.2
times either on word text and source code. Executables, which it codes as
before, take 1.3 to 1.6 times RAR's time, and on source code levels 4 and 5
still take 2.5 and 3.0 times its CPU time (#403).

### Editing: adopt, through ArcForge's build

rars rewrites an archive with members renamed or deleted. Its rewrite
builder keeps every member's properties and the archive's settings, and the
headers, comment, quick-open data and recovery record are written anew. In a
non-solid archive the retained members keep their packed data
(`rewrite_builder_copying`, upstream since bitplane/rars#1005 and #1013,
used since #448), so deleting one file from a 177 MB archive reads and
writes about 171 MB once and takes about as long as `rar d`. A solid
archive's members are decoded and packed again, as RAR packs them again.
Stock rars 0.13.2 refused every archive that RAR for macOS or Linux writes.
ArcForge fixed that in its copy and upstream merged the fix
(bitplane/rars#996), so 10 of 11 RAR 7.23 archives now edit with all
properties kept, and the evaluation checks each result with UnRAR. Since
upstream writes the RAR 2.0 protect header and the RAR 2.9 to 4 recovery
record again (afdc33e6), archives with one edit too; a RAR 1.5 record
still turns editing off.

Encrypted archives are saved with the password the session holds (the prompt
and the credential store are #49): behind encrypted headers, with the
quick-open record (#402), and with encrypted files behind readable headers,
each with its own cipher, from RAR 1.5's to AES-256 (#507). RAR itself no
longer writes the RAR 1.5 and 2.0 ciphers; rars codes such a file again with
it, so a renamed file keeps the protection it had. The save asks for a missing
password and checks the password against every encrypted file it keeps
before it writes anything: by RAR 5's check value, which costs a key
derivation per salt, or by decoding a RAR 1.5 to 4 file, which has no check
value. A file under another password is named and refused, since rars writes
an archive again with one password. Still refused, before anything is
written: volume sets (#84). ArcForge also turns editing off for locked
archives, for RAR 1.3 archives, which record no CRC32 to check the output
against, and for solid archives with files packed with RAR 7 compression,
which a save would pack again with output ArcForge has not verified yet. A
non-solid archive's RAR 7 files are copied as they are. A failed or canceled
edit leaves the source unchanged.

Save, Save As and the CLI's `delete`, `rename`, `move` and `comment` use this
path for RAR 1.5 to 5 (`crates/core/src/archive/rar/rewrite.rs`). The stage is
read back and compared with the source before it is published: files packed
again are decoded, and copied files must list the source's size, CRC32,
packed size, method and dictionary and keep its coding and packed bytes. A
source with a recovery record is checked against it before files are
copied, so damage does not pass into the new archive under a new record;
see [Editing RAR archives](../zip-browser.md#editing-rar-archives).

rars refuses to rewrite an archive behind a self-extractor program, which
its writer does not write again. ArcForge leaves that check in its build
(#423). It hands rars a view of the file that starts where the archive
starts, so rars reads and rewrites the archive alone, and the save copies the
program in front of the new archive byte for byte. The read-back checks the
program bytes and that the archive starts right after them. Refusing to edit
self-extracting archives was the alternative; keeping the program costs one
copy and one comparison of at most 8 MiB, and the rewritten archive is
verified the same way as any other.

### Repair: adopt

rars repairs archives from their recovery records, both its own and RAR
7.23's, into a new file and leaves the damaged input unchanged. When the
damage exceeds the record's capacity it refuses with an error. Official RAR
repairs archives rars made. Creating a recovery record is a writing feature
and is not counted as repair.

rars also rebuilds volume sets from recovery volumes (`.rev`), into new
files. From RAR 5 recovery volumes it finds damaged and missing volumes by
itself, skips a damaged recovery volume and rebuilds every volume byte for
byte, as RAR's `rc` does, for sets from RAR 7.23 and from rars. Stock rars
needed the caller's help with RAR 3 recovery volumes (RAR 4 sets) and
trusted every file it was given. ArcForge's build reads each recovery
volume's trailer, leaves out one that fails its CRC32, rebuilds a volume
whose end block's CRC32 does not match, and checks every volume it rebuilds
(#442), so a RAR 6.24 set is rebuilt byte for byte as RAR's `rc` does. RAR
3.0 recovery volumes and RAR 3.00 volumes, which record no CRC32, carry less
to check, and a set with encrypted headers is refused, since none of its
volumes can be checked without the password. ArcForge's build also writes
RAR 5 recovery volumes for a new set, a stripe at a time, which RAR 7.23
rebuilds from byte for byte, and its RAR 5 writer gives the main, end, Quick
Open and recovery record headers the skip-if-unknown flag RAR gives them, so
RAR's repair of an ArcForge archive returns it byte for byte (#83). ArcForge
offers repair, rebuilding and writing recovery data under the repair rules:
new files only, each checked before it is published, the files read never
changed, and no size or time limit on work the user started. Writing
recovery volumes for RAR 4 sets, and a recovery record into a RAR 4 set, are
not offered, as rars writes neither.

### External `rar`: optional, versioned fallback

When the user has official RAR installed, ArcForge may offer it for what
rars refuses: editing volume sets, editing archives whose files use more than
one password, creating RAR 7 archives with dictionaries over 4 GiB,
and recovery data for RAR 4 sets. It is never used silently. The capability
report names the program's path and version, and the evaluation records the
version it covers (RAR 7.23).
ArcForge does not bundle RAR.

### ArcForge's build of rars

ArcForge takes the crate from the `arcforge` branch of its fork,
stokaro/rars, as a Git dependency pinned to one commit, so it can fix what
blocks it without waiting for a release. The branch is upstream `master`
with ArcForge's modifications on top, one commit each, and is rebased onto
upstream periodically; fixes upstream may want can be offered there, and
paths upstream removed on purpose stay ArcForge only. The owner decides what
is offered. The branch's `ARCFORGE.md` records the policy and the steps of a
sync, and its CI runs rars's tests on ArcForge's six targets. The
[inventory](../reference/rars.md) lists every modification with its fork
commit, tests and upstream status, and `cargo xtask rars-pin` checks that
the pin is on the branch and that the inventory names it and its upstream
base ([syncing with upstream](../reference/rars.md#syncing-with-upstream)).
Until 4 December 2026 ArcForge kept a copy of the crate in `vendor/rars`.
Where upstream replaced a modification, ArcForge takes upstream's version
when it is at least as good and keeps its own only when it is measurably
better. ArcForge's changes follow rars's own rules: no UnRAR or 7-Zip RAR
source is read, parallel work goes through rayon, and output is the same at
any thread count.

## Provenance

ArcForge uses rars as a published Apache-2.0 crate, in good faith. ArcForge
did not write rars and did not reverse engineer RAR. rars's contributor
rules require clean-room work: no UnRAR source and no 7-Zip RAR code. Any
claim by RARLAB about how rars was made concerns the rars authors. The RAR
format itself is not protected, and the UnRAR license restricts the use of
UnRAR's source code, which ArcForge does not use. EU law also permits work
for interoperability (Directive 2009/24/EC, Article 6). Provenance does not
block adoption.

ArcForge's own changes use rars's code, rarlab's public RAR 5.0 format
description, and the bytes official RAR writes.

## Consequences

- RAR reading, creation, editing and repair become native and work on all
  six release targets, without a display server and without official RAR.
- ArcForge maintains a branch of rars on top of upstream `master` in its
  fork and rebases it onto upstream periodically.
- `rars` is a product dependency since the provider landed
  (`crates/core/src/archive/rar`), and its notices ship with ArcForge.
- The format support records list RAR reading, testing, extraction and
  creation as partial, with the remaining work linked: passwords #49,
  volumes #84, and repair #83; editing is partial, without adding files or
  new folders. Creation writes RAR 5 or RAR 4 with the `RarLike` levels, so
  sizes match RAR's at each level; RAR 5 also offers Smallest. Links, hard links and file copies are
  extracted under the shared link rules since #417.

## Follow-ups

Existing issues: #83 (the adapter, its UI and its limits), #84 (volume sets),
#49 (passwords for convert mode). New work found by the evaluation:

- #402: write quick-open data under header encryption, so archives with both
  can be edited. Done: upstream merged ArcForge's change as
  bitplane/rars#1096, and ArcForge edits RAR 5 archives with encrypted
  headers.
- #403: bring the RAR-like levels 3 to 5 to RAR's time: the match finder and
  a parallel lazy parse. Level 3 parses lazily since rars `fda3ff61` where
  that packs smaller or codes faster; source code and executables at level
  3, and levels 4 and 5 on source code, remain.
- #404: warn about solid RAR 4 in tools built on libarchive, and follow
  [libarchive/libarchive#3936](https://github.com/libarchive/libarchive/pull/3936)
  to a release.
- #405: evidence for RAR 7 dictionaries over 4 GiB and for recovery volumes
  (`.rev`), recorded in the evaluation. It found the conditions above for
  reading larger dictionaries, and the rars issues listed below.
- #583, done: read RAR 7 dictionaries over 4 GiB by the decoder memory
  rule, asking past 4 GiB as RAR's `-md` does.
- #406: read less of the archive to list it.
- #448, done: a save copies the packed data of the files a non-solid archive
  keeps, so a delete or rename does not pack every file again.
- #441, fixed in ArcForge's build: `extract_volumes_with_links` did not
  check RAR 5 volume numbers, so a missing volume showed as a decoding error
  instead of "volume is out of order", which `test_volumes_with_options`
  reports. It now checks the whole set before decoding. Upstream has since
  added the check to its generic entry points; ArcForge's build keeps it in
  the typed ones.
- #442, fixed in ArcForge's build: `repair_rev3_volumes_to` returned
  success with wrong volumes when it was given whole RAR 3 recovery
  volumes, a damaged recovery volume or a damaged data volume, since rars
  had no parser for the RAR 3 recovery volume trailer. It now parses and
  checks the trailer and the volumes' own CRC32s.
- #443, fixed in ArcForge's build: the RAR 7 writer declared a named
  dictionary for any input, so a small file written with 4224 MiB needed
  `-md` in RAR and UnRAR. It now fits the dictionary to the input and
  writes a v50 member up to 4 GiB, as RAR does.
- Not filed yet, in rars: the writer's memory need for dictionaries over
  4 GiB (72 GiB for 4224 MiB) and writing recovery volumes.
