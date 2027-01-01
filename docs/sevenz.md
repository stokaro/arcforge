# 7z archives

The desktop and CLI use the same Rust reader for standalone `.7z` archives. The reader and writer ship inside ArcForge. The Files sidebar lists `.7z` files and the Open command detects the archive by its signature.

ArcForge lists files and folders, previews entries with a recorded checksum, extracts selected entries or the full archive, and tests member CRCs and the end of each decoded block. The test checks decoded content and block framing. Packed-stream CRC records are outside this subset. The methods, filters and encryption a block may use are in the [matrix](#methods-filters-and-encryption) below. After a member with a wrong CRC, the rest of its block is decoded and each later member is checked with its own CRC. Data that does not decode ends the block, and an encrypted block ends at its first wrong CRC, because the password can be the cause ([Damaged files](zip-browser.md#damaged-files)). Delta supports distances 1 through 256. A solid selection may require decoding earlier members. ArcForge discards that output, reports it as it goes and charges it to a nested open, keeps both the decoder and filter state between successive members, and writes selected files using shared extraction placement. The packed size of a solid block is shared, so the listing omits a packed size for individual members in that block.

The reader checks the signature and next-header ranges, and checks the memory of the decoded header and of each block's dictionary before it allocates them. A decoder takes what the data needs: an LZMA or LZMA2 dictionary larger than its block's unpacked size takes only that size, as the window never holds more than the data decoded, so `7z -md=1536m` on a small file reads with little memory. An archive the user opens, also inside another archive, has no fixed bound: the header and the blocks take what they need while it fits in the memory available, and past it nothing is decoded, the desktop asks with the amount and the CLI names `--max-memory-bytes` ([decision](decisions/decoder-memory.md), [size and work limits](reference/limits.md)). A block's need is that of all its coders, which work at the same time: the window of an LZMA or LZMA2 decoder with its literal tables and state, the memory that PPMd asks for, the window of Zstandard, and 1 MiB for BCJ2. An extraction checks the largest need of its selected blocks once, before it creates anything. An encoded header is decoded with the same cut dictionary, and one whose decoded size and decoder together are past the bound is refused before decoding it, naming that sum. A header may be packed, encrypted or both. Work with a metadata budget, such as an automatic preview, keeps a header allowance of at most 2 MiB and 256 MiB for a block. The open reports the header bytes read against their total, and then the entries listed, and Cancel stops it between reads and between entries. The total is the 32-byte start header and the header the start header names; when that header is a packed one, as the bundled writer and 7-Zip write it, the packed bytes it names are added to the total as soon as that header is read (#563). It also reports how many bytes of the file it read, so a script's read limit is one budget for the open and the work after it. An automatic preview reads the header again, so the desktop holds it back and offers Load Preview when the header or the entry count is over what an open under the preview's budget accepts, or when the members before the entry in its solid block, what the filters read ahead or the packed bytes to its end are over the preview's limits. Preview bounds compressed input and decoded output, including earlier solid members and what the filters read ahead. A limit can therefore prevent a preview whose member size alone would fit. Extract and Test honor cancellation. Extract uses the shared destination free-space reserve. Default extraction uses destination settings. The explicit metadata option restores recorded UTC modification times on verified outputs. AppleDouble `._` files follow the [macOS metadata choice](apple-double.md); an extraction that applies or leaves them out reads them first, decoding a solid block once up to the last of them.

A 7z stored in another archive, such as a ZIP or a TAR, opens through a private copy of that entry (`--inner` in the CLI), and `--open-as 7z` names it among a file's interpretations.

The list can describe entries outside this read subset: a file in a method ArcForge does not decode is listed, and a read of it names the method. A symbolic link of Unix, as `7z a -snl` and `bsdtar --format=7zip` store it, has its target as its data. It is created under the [link rules](zip-browser.md#links) of ZIP and TAR ([#1111](https://github.com/stokaro/arcforge/issues/1111)). The list has the target when at most 1 MiB has to be decoded for all of them; the others are read by the extraction. A pipe, a device, a deletion mark or a reparse point of Windows, whose data is no text, is left out with a note, and the others are extracted. A file that 7-Zip read from a pipe has the type of a pipe and data, and is a file. Volumes as 7-Zip writes them (name.7z.001, name.7z.002, …) are numbered byte splits of one archive: they open from any part as the joined 7z, as any byte split does, and a missing or misordered part is named or refused there (#84). `afc split` writes them from a 7z; New Archive does not offer 7z volumes. A split 7z opens read-only and saves only as a new file. ArcForge writes a self-extracting 7z only when asked, on Windows ([below](#self-extracting-archives-for-windows)); an ordinary 7z it writes is never one.

## Methods, filters and encryption

Decoding a method does not mean ArcForge writes it. Every row was checked against archives 7-Zip 26.04 or 26.06 wrote, and every written row against 7-Zip 26.04 reading ArcForge's output back.

| Coder | Read | Written by Create | Written by a save |
| --- | --- | --- | --- |
| Copy | yes | level 0 | for a Copy block it codes again |
| LZMA2 | yes | levels 1 to 9 | for every other block it codes again, and new files |
| LZMA | yes | no | no: copied as it is, or coded again as LZMA2 |
| BZip2, Deflate, Deflate64, PPMd | yes | no | no: copied as it is, or coded again as LZMA2 |
| Zstandard, Brotli, which the forks of 7-Zip add | yes | no | no: copied as it is, or coded again as LZMA2 |
| LZ4, LZ5, Lizard and the rest | named and refused | no | copied when kept unchanged; refused if it needs recoding |
| BCJ2 | yes | no | copied as it is, or coded again with BCJ x86 |
| BCJ x86, ARM, ARM Thumb, ARM64, PowerPC, SPARC, IA-64, RISC-V | yes | no | kept on a block it codes again, if it is the only filter and starts at 0 |
| Delta, distances 1 to 256 | yes | no | kept on a block it codes again, if it is the only filter |
| Swap2, Swap4 | yes | no | no: copied as it is, or coded again without it |
| 7zAES (AES-256, SHA-256 key) | yes, with the password | with a password | kept on ordinary saves, or set, changed or removed explicitly |
| Encrypted header | yes, with the password | with encrypted names | kept on ordinary saves, or changed explicitly |

7-Zip uses BCJ2 for programs at its highest level (`7z a -mx=9`). It splits the code into four streams, and each of them has a method, and AES if there is a password. A block can also have several filters or methods in a row (`-m0=Delta:4 -m1=BCJ -m2=LZMA2`). ArcForge follows the connections that the header records, from the data of the block to its packed streams, for up to 32 coders ([#1112](https://github.com/stokaro/arcforge/issues/1112)). Each coder asks the one below it for bytes when it needs them, all on one thread. Every coder has to give the size that the header records and to use its input to the end. Info lists the filters, the one next to the method first.

A window of Zstandard over 128 MiB is known only when its frame is read, so its memory is checked then. All coders of a block count together, and what methods give each other counts as well: a preview that starts by itself stops at its limits, and Stop and a time limit end a block that gives nothing for long. A frame that needs a dictionary is refused. Properties that are longer than the method needs, as py7zr writes them for PPMd, are read up to that length. Brotli is read as one stream, and with the frame of the 7-Zip forks before each stream. Archives of the forks themselves were not at hand: the Zstandard and Brotli fixtures were written by py7zr, and the frames follow the [description by their author](https://github.com/mcmilk/zstdmt#brotli-frame-definition).

A preview counts what filters read ahead against its limit: 16 bytes for BCJ, up to 64 KiB for Swap and up to 1 MiB for BCJ2.

[`research/sevenz-coders/compare_coders.py`](../research/sevenz-coders/compare_coders.py) packs random files with 7-Zip in random ways and compares what ArcForge reads, saves and says about a damaged copy. With 1,000 archives of 7-Zip 25.01 there was no difference. For 148 MB of Windows programs, packed in ten ways, `afc test` took 0.4 to 1.45 times as long as one thread of 7-Zip.

### Passwords

An archive whose header is encrypted needs the password to list; without one the open asks for it (`PasswordRequired`), and with a wrong one it fails as `WrongPassword`. An archive whose header is plain lists without a password, and a file in an encrypted block asks for one when it is read. 7z has no password check value: a wrong password shows only as data that does not decode or does not match its CRC, which ArcForge reports as Wrong password (evidence: checksum), as damage would also cause. Once the password has opened a file of the archive, an extraction or a test takes a later mismatch for [damage](zip-browser.md#damaged-files) and goes on; for another block than that of the file, it adds that the block can have a password of its own. The password status is Checked once an encrypted file matched its CRC, or once the encrypted header decoded with it. The key derivation runs SHA-256 2^`power` times, up to 2^24, as 7-Zip allows; it cannot be stopped midway, so Cancel takes effect after it. The password must be valid UTF-8, which 7-Zip encodes as UTF-16. A derived key is kept for the next block in one place, and Forget Password clears it. `afc extract` and the application on macOS and Linux read up to 64 MiB of the first encrypted block that the extraction needs before it makes an output. A wrong password then writes nothing: the application asks again, and the command ends with exit code 14. Only a stored file that is longer than that shows it at its end. The Windows application does not check it yet, and a program that uses the library turns it on with `ExtractionOptions::check_password`.

## Edit and save

Delete, Rename, Move, New Folder, and Add or Replace from disk save a 7z through the same staged and verified transaction as the other formats, as a new file or over the source, with progress and Stop and no size or time limit unless a script sets one.

An ordinary save walks the source's blocks in their order. A block that keeps all its files and has a CRC for each is copied as it is coded: its packed bytes, coders, sizes and CRCs, with its files under their new names. That needs no password, keeps a block in a method ArcForge does not decode, and takes no memory for a dictionary. A block that loses a file, or holds one being replaced, is decoded and every file in it checked against its CRC, then coded again with the files it keeps as one block: Copy stays Copy, every other method becomes LZMA2 at level 5, a single BCJ or Delta filter is kept, BCJ2 becomes BCJ x86, and an encrypted block is encrypted again with the session's password, with a new salt and IV. Entries without data keep their records. Folders and files from disk follow, coded as Create codes them, one block each; when anything in the archive is encrypted, they are encrypted with the session's password, which must first have decoded an encrypted file of the archive, so a save never mixes two passwords. The header keeps every entry's name, times, attributes (with the Unix mode 7-Zip stores in them) and the empty-file and anti-item flags, and is encrypted again when it was.

Refused before anything is written:

- splitting a block in a method ArcForge does not decode, or copying one without a CRC for every file;
- an archive whose header holds archive properties or file properties the reader skips, such as entry comments, or whose records have a size that does not match them, since the save would drop what it does not see; it opens with editing turned off and says why;
- a new file in an encrypted archive without the password, or with a password that does not decrypt it;
- a comment (7z has none), filename conversions and copies.

Before publishing, the save opens the stage with its own reader: every entry must have its planned name and fields, a copied block its coders and the same packed bytes, and every file of a block the save coded must decode to its CRC. Files in copied blocks are not decoded; the report counts them as copied without a check, and Test decodes them. A failure or Stop at any point leaves the source as it was and removes the stage.

[`sevenz-rust2` 0.30.0](../THIRD_PARTY_NOTICES.md#7z-parser-source) parses headers and writes new archives, with its `aes256` feature for 7zAES. It is the published crate, without changes of ArcForge ([#958](https://github.com/stokaro/arcforge/issues/958)). ArcForge decodes blocks and packed or encrypted headers itself and gives the parser the plain header. So a header follows ArcForge's memory limits, and ArcForge sees the records that the parser skips. An archive with such records opens, but editing is off. The crate enables `optimization` in its `lzma-rust2` 0.27.0, which compresses new blocks. ArcForge's own source keeps the workspace's unsafe-code prohibition. The installed binaries link the codecs and filters in process.

## Change a 7z password

Choose **Archive > Set Password…**, then choose whether to encrypt the files,
encrypt the files and their names, or remove the password. Save or Save As
applies the staged change. The save review shows whether names will be
readable and how many files are encrypted or decrypted.

The CLI uses the same operation as the desktop.

```sh
afc password private.7z --ask-password --ask-new-password --encrypt-names --output rekeyed.7z
afc password private.7z --ask-password --remove-password --output readable.7z
```

Use --no-encrypt-names with a new password to leave the names readable.
Without either name option, a new password preserves the source's header
setting. When both passwords come from standard input, pass the old
password on the first line and the new password on the second.

Setting a password encodes every retained block again. Removing a password
decodes the encrypted blocks and can copy retained plaintext blocks. An
unsupported block that would need recoding stops the operation before a
stage is created. The same applies if a retained payload in a recoded
block has neither a file nor a block CRC-32. The save reads back the new archive and verifies the
planned encryption, entries and checksums before publishing.

## Create a standalone 7z archive

Choose **File > New Archive…** and, on the page Purpose, **As small as
possible**, or **7z** under **I choose the format myself**. The page
Compression has the level, from no compression to the smallest, and the block
size, dictionary and threads under **Advanced**. The page Protection has a
password for the files, and one that hides their names too.

The CLI accepts `afc create Example.7z InputFolder`. Use `--ask-password`
or `--password-stdin` and optionally `--encrypt-names`. Level 0 stores
files. Levels 1 through 9 compress with LZMA2. The default is level 5,
one worker and a separate block for each nonempty file.

Set `--dictionary-size` and `--threads` for LZMA2. A file or block that is
larger than a dictionary under 64 KiB gets one of 64 KiB. With `--solid`, use
`--solid-block-size` to group whole files up to a target of at most
256 MiB. A larger file gets its own block. The same choices are available
in [creation presets](presets.md#use-one-in-the-window). See the
[limits, memory estimates and independent checks](verification/creation-settings.md).

`--volume-size` cuts a new 7z into `name.7z.001`, `name.7z.002` and on, as 7-Zip
does ([archives in volumes](zip-browser.md#archives-in-volumes)).

With a password, every block is encrypted with AES-256 under one random salt for the archive and a random IV for each block, with 2^19 rounds of SHA-256 for the key, as 7-Zip does. With encrypted names the header is encrypted too, and the archive does not list without the password. The staged archive is opened again with the password before it is published, and every entry must read as encrypted. KArchive 6.24, which Dolphin and Ark read 7z with, does not open an encrypted 7z from ArcForge: it reads a coder property byte 0xFF as the end of the header, and the AES properties ArcForge writes always hold one, the sizes of a 16-byte salt and a 16-byte IV. 7-Zip's own encrypted archives fail in it the same way when their random IV holds that byte.

The writer preserves names, empty files, directories, representable modification times and [permissions](#permissions). It drops owners, ACLs and other filesystem-specific metadata. The header is packed with LZMA when that makes it smaller, with its CRC-32 in its block's record, where 7-Zip writes it. KArchive 6.24, which KDE's Dolphin and Ark read 7z with, needs it there: in an archive from an earlier ArcForge build, which keeps it in a substreams record, KArchive takes that record's size for the first file with data and gives each other file the size and offset of the one before it. Links and special files are ineligible under the shared input plan. Creating a 7z is work the user started: it has no entry count, size or time limit unless the caller sets one (`--max-entries` and the other `--max-*` options of `create`), it shows progress, and Stop or Ctrl+C ends it without publishing anything. Its header, estimated before writing, takes what it needs while that fits in the memory available, as an open the user starts reads it. Its stage keeps the free-space reserve of its volume, 256 MiB or a twentieth of a volume under 5 GiB, so a create that would fill the disk stops with the shortage and publishes nothing. Creation checks the inputs while reading, reopens and verifies the staged archive, then publishes exclusively at the chosen path, as a new ZIP is published, also on FAT and exFAT, which have no hard links. A failure before publication leaves the destination and inputs intact.

### Permissions

Every entry that Create, a save or a conversion writes has attributes, as 7-Zip
and bsdtar write them ([#1149](https://github.com/stokaro/arcforge/issues/1149)):

- The lower half has the attributes of Windows: Directory for a folder, Archive
  for a file, and Read-only if nobody may write.
- The upper half has the type and the Unix permission bits, at most 0777. The
  set-user-ID, set-group-ID and sticky bits are not stored, as in a ZIP. An
  archive made on Windows gets 0644 for a file, 0755 for a folder, and no write
  bits for a read-only one.

Without attributes, bsdtar gives a folder the mode 0644, and nobody can enter
it. bsdtar is the `tar` of macOS and Windows. Archives of earlier builds have no
attributes, and a save leaves the entries that it keeps as they are.

Extraction restores the permissions with the
[rules of all formats](zip-browser.md#times-and-permissions-of-what-is-extracted):
less the umask and without the privileged bits
([#1151](https://github.com/stokaro/arcforge/issues/1151)).
An archive that Windows made has no Unix permissions. A read-only file gets 0444
from it, and everything else has those of any new file or folder. On Windows the
destination supplies permissions, and attributes such as Hidden are not applied.

A save that would put new bytes into an existing plaintext block of an
encrypted archive is refused before a stage file is created. This keeps
replacement data from being published without the archive's password.

## Self-extracting archives for Windows

A self-extracting 7z is a Windows program with a 7z archive after it: run, it extracts the archive into a new folder beside itself (#120). ArcForge for Windows writes one when asked: choose **Self-extracting 7z** in the list of formats in New Archive, or type a name ending in `.exe` on its page Save. The page Protection says that it has no password and offers 7z. New Archive on macOS and Linux does not list the format. Or run

```sh
afc create Photos.exe Photos --format 7z --self-extracting
```

Use `--level` and `--solid` as for a 7z. On Windows on Arm, New Archive has **Runs on** for the processor, under **Advanced** on the page Compression. Choose **Arm64** for an Arm PC, including Windows 10 on Arm. Choose **x64** to share with Intel or AMD PCs. [Windows 11 on Arm](https://learn.microsoft.com/en-us/windows/arm/apps-on-arm-x86-emulation) can also run that version through emulation.

```sh
afc create Photos.exe Photos --format 7z --self-extracting=x64
```

The bare flag and `--self-extracting=native` use the package's own processor. The x64 package already creates x64 archives. Attach the value with `=` so the next file name stays an input. ArcForge copies the selected program byte for byte from the installation directory, then writes the 7z immediately after it. The Arm64 package includes `arcforge-sfx-x64.exe` alongside the native `arcforge-sfx.exe`. The app refuses a missing program or one for the wrong processor. `--json` reports its name, processor, size, SHA-256 and the archive offset.

The program is a console program. Run without options, it extracts into a new folder named after itself, next to the `.exe`: `Photos`, or `Photos (2)` and so on when that name is taken, as File Explorer names copies. `-o FOLDER` puts that folder in another one, `-l` lists the archive and `-t` tests it, `-y` does not wait for Enter at the end, and `--licenses` prints the licenses of the program and of the code it includes. It exits 0 when it succeeds, 1 when the archive is damaged or holds something it does not extract, 2 for a wrong option or no archive, and 3 when it cannot write.

Before it writes anything, the program checks every entry and refuses the archive when an entry is a link, a reparse point, a device or a deletion mark, when a name is absolute, has `..`, a drive, a reserved device name such as `CON`, a character Windows does not allow or a trailing dot or space, when two names differ only in case, or when a file stands where a folder must go. It never overwrites: each file is created new, checked against its size and CRC as it is written, and removed when it does not match. It starts nothing it extracts, runs no command, changes no setting and asks for no administrator rights.

New Archive and the CLI refuse before writing anything:

- a password: the program decodes storing, LZMA and LZMA2 with their filters, and does not decrypt;
- a name that does not end in `.exe`;
- a missing program, or a file in its place that is not a bare, unsigned x64 or Arm64 console program.

The creation is the same staged transaction as a 7z's: Stop or a failure leaves nothing, and an existing file keeps its bytes. Before publishing, ArcForge checks the new file as the program will read it: its first bytes are the program's, the program finds the archive where it was written with nothing after it, and every block uses a method the program decodes.

ArcForge opens a self-extracting 7z, its own or another writer's, as the program first, with the archive a choice of Open As (`--open-as 7z@OFFSET`), as a ZIP after a program opens. The archive counts when its start header and next header match their CRCs within 64 KiB of the end of the program, which its headers give for Windows, Linux and macOS programs ([#1084](https://github.com/stokaro/arcforge/issues/1084)); the 7z signature alone, which every 7z reader holds, never counts. Info shows where the archive starts. Editing is off, as a save would leave the program out.

Limitations, open:

- Follow [#572](https://github.com/stokaro/arcforge/issues/572) for signing. Both extraction programs must stay unsigned. Sign the finished self-extracting archive only.
- There is no window with a folder picker, no creation on macOS or Linux, and no encrypted self-extracting archive.

The [decision](decisions/sevenz-sfx.md) records why ArcForge has its own program.

## Reference fixtures

`tests/fixtures/7zip-26.06-*.hex` encodes three archives made by the official 7-Zip 26.06 writer on macOS ARM64. Each contains `Docs/Guide.txt` with `ArcForge 7z reference fixture` and a line feed, `README.txt` with `archive members stay separate` and a line feed, `Empty/`, and a zero-byte `Blank.txt`. From inside that directory, the reference commands were:

```sh
7zz a -mtm=off -mtc=off -mta=off -m0=LZMA2 -ms=on ../solid.7z Blank.txt Docs Empty README.txt
7zz a -mtm=off -mtc=off -mta=off -m0=LZMA -ms=off ../independent.7z Blank.txt Docs Empty README.txt
7zz a -mtm=off -mtc=off -mta=off -m0=Copy ../stored.7z Blank.txt Docs Empty README.txt
```

The links fixture uses `7zz a -mtm=off -mtc=off -mta=off -m0=Copy -snl links.7z alias.txt regular.txt`, where `alias.txt` is a relative symlink to `regular.txt`.

The solid filter fixtures each hold `01.dat` and `02.dat`. Repeat the
pattern for the format and truncate it independently to 4,093 and 5,009
bytes. The BCJ2 fixture uses the x86 pattern and lengths 37 and 51.
Use these methods with the same 7-Zip writer.

| Fixture suffix | Pattern | Methods |
| --- | --- | --- |
| `bcj-x86` | `e8 01 00 00 00 90` | `-m0=BCJ -m1=LZMA2` |
| `bcj-arm64` | `01 00 00 94` | `-m0=ARM64 -m1=LZMA2` |
| `delta4` | Bytes 32 through 126, ascending | `-m0=Delta:4 -m1=LZMA` |
| `bcj2` | `e8 01 00 00 00 90` | `-m0=BCJ2 -m1=LZMA2` |

Pass `-mtm=off -mtc=off -mta=off -mmt=1 -mhc=off -ms=on`, the methods,
the output filename, and `01.dat 02.dat` to `7zz a`. Inspect the block
with `7zz l -slt` and check its contents with `7zz t`.

`tests/fixtures/sevenz-corpus.txt` has the archives with the other coders. [`scripts/generate_sevenz_fixtures.py`](../scripts/generate_sevenz_fixtures.py) writes them with 7-Zip and py7zr.

Run `cargo test -p arcforge-cli --test archive sevenz::` to check the archives through the installed command interfaces. These tests read checked-in fixtures and require no reference writer.
