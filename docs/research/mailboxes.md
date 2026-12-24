# Outlook PST and OST, The Bat! TBB

Research for [#110](https://github.com/stokaro/arcforge/issues/110), done on
2026-12-18. Nothing here is a support claim. What ArcForge opens now is in
[Outlook files](../outlook.md). The prototype and fixtures are in
[research/mailboxes](../../research/mailboxes/README.md).

## Decision

1. **Build first: one native Rust reader for PST and OST.** ANSI PST, Unicode
   PST, Unicode OST and the 4 KiB-page OST of Outlook 2013 and later share the
   same trees, tables and properties. They differ in field widths, page size and
   block trailers. The prototype reads all four with one code path and streams a
   3.5 GB attachment in 2.5 MB of memory. Each layout still gets its own support
   row, because the evidence for each is different.
2. **Build in the same or the next step: the TBB message base.** It is a list of
   48-byte records, each followed by the raw message, so it can use the mail
   parser that mbox uses. Read the base only. The index adds nothing a reader
   needs, except memos.
3. **Later, when a fixture exists:** ANSI OST, WIP-protected stores, encrypted
   TBB bases, the TBN index, and recovery of deleted or damaged data.
4. **Do not ship** `outlook-pst`, its OST fork, libpff, libpst or Observer. Use
   the first two and libpff to check results in research and tests only.

## Formats and evidence

All numbers are little-endian. A PST or OST starts with `21 42 44 4E` (`!BDN`) at
offset 0. The client magic at offset 8 is `53 4D` for PST or `53 4F` for OST. The
version is the u16 at offset 10 and the encoding is the byte at offset 513
(461 in ANSI files). The file name does not decide: two of the six
sample files named `.ost` hold `53 4D` and are PST files.

"Native reader" is the prototype in `research/mailboxes`, with the operations
list, extract, check, cancel and rebuild EML.

| Variant | Identified by | Candidate | Fixture and result | Status | Next step |
| --- | --- | --- | --- | --- | --- |
| PST ANSI (Outlook 97 to 2002) | client `SM`, version 14 or 15 | native reader; `outlook-pst` 1.2.0 (MIT) | generated, 3 encodings: all parts match the generator and libpff. No openly licensed ANSI file written by Outlook was found | prototype works, on generated files only | Find or record a file from a real Outlook 97 to 2002 |
| PST Unicode (Outlook 2003 and later) | client `SM`, version 23 | native reader; `outlook-pst` 1.2.0 (MIT) | generated, 3 encodings, and 10 files from open test suites: parts match `outlook-pst` and, where it can read them, libpff | prototype works | Production reader |
| OST ANSI | client `SO`, version 14 or 15 | native reader, same code path | none | no fixture | Refuse with a clear message until a sample exists |
| OST Unicode | client `SO`, version 23 | native reader. `outlook-pst` refuses the magic, its fork refuses the client version 12 | generated, 3 encodings, and 1 real file (`SampleOstFile.ost`): 38 of 38 attachments match libpff | prototype works | Production reader; look for a second real file |
| OST with 4 KiB pages and zlib blocks (Outlook 2013 and later) | client `SO`, version 36 | native reader; `outlook-pst-ost` 1.3.0 (MIT, a third-party fork) | generated, 3 encodings, and 3 real files: 46 of 46 attachments match libpff | prototype works | Production reader |
| Encoding: none | encoding byte 0 | native reader | generated in all layouts, and the 3 real 4 KiB OST files | prototype works | With the reader |
| Encoding: permute ("compressible") | 1 | native reader | generated in all layouts, and the real PST files and Unicode OST | prototype works | With the reader |
| Encoding: cyclic ("high") | 2 | native reader | generated in all layouts, matched by libpff. No real file found | prototype works, on generated files only | Find a real file |
| WIP-encrypted store | encoding byte 16, version 37 ([MS-PST] HEADER) | none: the data is encrypted by Windows Information Protection, and the specification gives no way to decode it | none | infeasible | Detect and say why it does not open |
| Password flag | property 0x67FF of the store: a CRC-32 of the password; 0 or all ones means none | native reader | generated, and 2 real files: opens, flag reported | prototype works | Decided: open and report, see "Password" |
| TBB message base | `20 06 79 19` at offset 0, records start with `21 09 70 19` | native reader; `TheBat::Read_TBB` 0.02 (Perl terms) | generated: 4 of 4 messages match the generator and the Perl module. 1 real base: 14 records end exactly at the end of the file | prototype works | Production view over the mail parser |
| TBI index | `01 01 47 19` at offset 0 | native comparison only | 1 real index: 14 of 14 rows agree with its base | prototype works, not needed for reading | None, unless memos are asked for |
| TBN index (The Bat! 4.1 and later, per web sources) | unknown | none | none | no fixture | None: the base is enough |
| Encrypted TBB base (On-the-fly encryption, The Bat! Professional) | unknown | none | none. The vendor's pages could not be read by a script | no fixture | Needs a sample made with a trial version |
| Newer TBB record variants | unknown: the Perl module's notes say it cannot read some | none | none | no fixture | Same sample |
| Damaged store, deleted items | not applicable | libpff has recovery modes | not run; `pffexport -m all` needs the allocation maps, which the fixtures lack | candidate not run | Out of scope for the first version |

## Samples

Committed files are generated. These were downloaded, read and not committed.
Files known to hold real people's mail (the Enron stores and one OST on GitHub)
were left alone.

| Source, commit, license | Files and SHA-256 |
| --- | --- |
| `rjohnsondev/java-libpst` `f158a64a`, Apache-2.0 | `dist-list.pst` `c86841da…28ac`, `passworded.pst` `e1085e21…f217`, `example-2013.ost` `b18ff390…853d` |
| `apache/tika` `76c7d9be`, Apache-2.0 | `testPST_variousBodyTypes.pst` `24c5e6bb…5fb0` |
| `aspose-email/Aspose.Email-for-.NET` `88cb2da3`, MIT | `Outlook_1.pst` `b11f87c5…13c3`, `passwordprotectedPST.pst` `c38cac8d…c86f`, `PersonalStorage.pst` `d7d165d0…145c`, `PersonalStorageFile.ost` `4e3ac7dc…9f54`, `PersonalStorageFile.pst` and the same bytes as `test.ost` `ca2f8211…8f38`, `SampleContacts.pst` `5c8c8316…4eed`, `SampleOstFile.ost` `5ff8bc13…9866`, `Sub.pst` `b902697b…ebae` |
| `epfromer/pst-extractor` `7d08ef9b`, MIT per package.json | two OST files of the project's test accounts: `…testpdf@outlook.com.ost` `c914f1f9…3918`, `…test@outlook.com.ost` `daacd8d4…f5f0` |
| KDE `mailimporter` `c8646b4a`, LGPL-2.0-or-later | `the_bat-Inbox.tar.bz2` `21d3c6f7…5fa5`, a TBB and TBI with public mailing list mail from 2005. Only the framing was looked at |

## PST and OST

### Layout a reader needs

The source is [[MS-PST]](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-pst/),
section numbers in brackets. The specification covers ANSI and Unicode PST. The
4 KiB layout is not in it; those facts were measured on the three real files.

- The header names the roots of two B-trees: nodes by node ID, and blocks by
  block ID [2.2.2]. A node has a data block and a subnode tree. Data longer than
  one block is a tree of at most two levels (XBLOCK, XXBLOCK) whose total length
  is a u32, so one value is below 4 GiB.
- A node holds a heap [2.3.1]. On it are a property list (PC) or a table (TC).
  Rows of a table do not cross a block. A folder is nodes with the same index and
  different types: properties, hierarchy table (type 0x0D), contents table (0x0E).
- A message's body, headers, recipient table (0x692) and attachment table (0x671)
  are in its subnodes. Values above about 3,580 bytes are in a subnode too.
- Every page and block has a trailer with a CRC-32 (no inversion), its own ID and
  a signature made from the ID and offset. A reader can check all three before it
  uses the data. A block's CRC covers the bytes as stored.

| | ANSI | Unicode | 4 KiB |
| --- | --- | --- | --- |
| IDs and offsets | 4 bytes | 8 bytes | 8 bytes |
| Page | 512, trailer 12 at 500 | 512, trailer 16 at 496 | 4,096, trailer 24 at 4,072 |
| Entry count in a page | u8 at 496 | u8 at 488 | u16 at 4,056 |
| Block alignment and trailer | 64, 12 bytes | 64, 16 bytes | 512, 24 bytes |
| Largest data in a block | 8,180 | 8,176 | 65,512 |
| Table row index value | 2 bytes | 4 bytes | 4 bytes |

In the 4 KiB layout a block entry has two sizes, stored and inflated. When they
differ the block is one zlib stream. The three files have 62 of 310, 586 of 1,009
and 888 of 1,469 blocks compressed. The encoding byte is 0 in all three. Heap
pages held up to 1,629 items, and every heap had one page.

A heap ID in this layout has 14 bits for the item and 13 for the page, not 11 and
16. libpff documents that and XstReader reads it so. No sample has a heap of
several pages, so the evidence is a generated store with 2,100 properties in two
pages, which `pffexport` reads.

The top folder of a PST is in store property 0x35E0. An OST has no such property.
Its root has `Root - Public` and `Root - Mailbox`, and the mail is under
`IPM_SUBTREE` of the second. Search folders (type 3) have no messages of their own.

### Encodings and password

Permute is a byte substitution. Cyclic is a substitution keyed by the low 32 bits
of the block ID. Both are fixed and have no secret, so decoding needs no password.
Only data blocks are encoded, not the trees.

The password is a checksum that a mail program compares before it opens the
store; the data is not encrypted with it. [MS-PST] 2.4.3.3 says that an
implementation must enforce it. **Owner decision (2026-12-19):** open the file,
show "This file has an Outlook password. Its contents are not encrypted." in
Info, and do not ask. Asking for the password and comparing the checksum, the
other choice, adds no protection.

### Names, identity and entries

This follows the mailbox model in [Mail](../mail.md).

- **Identity** is the node ID path: `0x200044` for a message, `0x200044/0x8025` for
  its attachment, `0x200064/0x80a5/0x80c5` for an attachment of an attached
  message, and `0x200044/0x1013` for a body (the property ID). It is unique and
  stays the same when names change.
- **Folders** keep their stored names. `Inbox` and `inbox` in one folder become
  `Inbox` and `inbox (2)`. An empty folder is a folder entry. A folder that
  contains itself is listed once with a warning.
- **Messages** are folders `0001 Subject`, in the order of the contents table.
  The stored subject starts with 0x01 and a length character when it has a prefix
  such as `RE: `; these two characters are dropped.
- **Parts** in the folder: `Headers.txt` (transport headers, received mail only),
  `Message.txt`, `Message.html`, `Message.rtf` and the attachments. An attached
  message is a folder with the same parts.
- **Attachments** use property 0x3707, then 0x3704. Method 1 is bytes (0x3701).
  Method 5 is a message in a subnode. Method 6 is an OLE object in a subnode, a
  compound file that `compound-rs` can open. Methods 2 and 4 are links: the store
  has no data, so list a warning and never fetch it.
- **Text**: UTF-16 in Unicode stores. In ANSI stores 8-bit text uses the code page
  in message property 0x3FFD. Folder names had no code page in the fixtures; offer
  the existing filename encoding choice. libpff showed the Cyrillic name in the
  ANSI fixture as Windows-1252; the prototype used the code page.

The prototype lists the folders under the top folder only. The whole tree has more:
`outlook-pst` counts 17 messages in `Outlook_1.pst` and 4 in `dist-list.pst`, the
prototype 16 and 3. Production should show the rest in a folder of its own
(`Other folders`) so that nothing is hidden.

### RTF

In the sample stores the recorded size and CRC-32 of every packed RTF stream are
right. Thirteen stored (`MELA`) streams of `passwordprotectedPST.pst` have the size of
the whole stream where [MS-OXRTFCP] wants the size of the RTF. Their RTF is
complete, so ArcForge reads it; libpff 20180714 does not. The same version of libpff
writes one zero byte after unpacked RTF.

RTF that was made from HTML or from plain text holds the original ([MS-OXRTFEX]). 5
messages of the samples have their HTML only there, and 377 messages in three of the
OST files have their text only there. What ArcForge takes out was compared with
RTFDE 0.1.2.2, a Python library: all 382 are the same, after line ends are written
alike.

### Raw and rebuilt

A PST or OST does not keep the message that was received. It keeps properties. A
production UI and CLI should name the two results differently.

| Output | What it is |
| --- | --- |
| Attachment, `Message.html`, OLE object | stored bytes |
| `Headers.txt`, `Message.txt` | stored text converted to UTF-8 |
| `Message.rtf` | stored LZFu data, decompressed ([MS-OXRTFCP]) |
| `0001 Subject.eml` | **rebuilt**: a new message made from properties |

A rebuilt EML loses the MIME structure, boundaries and transfer encodings of the
original, so DKIM and S/MIME signatures over it no longer verify. When the store
has no transport headers (sent mail, drafts), From, Subject and Date are made from
properties. It does not carry categories, flags, named properties, reactions or
links to files. The prototype also leaves out recipients when there are no
transport headers: it does not read their table, and production must. The command
prints the list. Label it "Rebuilt message" and do not list it by default beside
the parts; make it an export action (`--as eml` in the CLI).

### What was run

```sh
cd research/mailboxes && python3 generate.py fixtures && cargo +1.100.1 test   # 14 passed
arcforge-mailboxes-research list FILE | cut -f2- | diff - fixtures/outlook.tsv   # 12 variants, no difference
pffexport -f all -m items -t OUT FILE ; python3 -I independent.py FILE           # Debian 13.8
```

Independent tools: libpff 20180714 (`pff-tools`, `python3-pypff`) and readpst
0.6.76 in `debian@sha256:3cda3ca472ce45507a5109c6a3907093e24d9ae67d55954c9a07a45665dafba2`.

- Committed fixtures, `pffexport`: 11 of 12 parts have the generator's SHA-256, for
  example `data.bin` (20,000 bytes, cyclic, three blocks) `01f10a2b…88e1` and
  `Message.html` `fdd64d97…89e1`. The RTF (`882d5f92…c3f6`) has one more NUL byte at
  the end in libpff's copy and is equal without it.
- Attachments in real files, prototype and libpff: `Outlook_1.pst` 30 of 30,
  `passwordprotectedPST.pst` 12 of 12, `SampleOstFile.ost` 38 of 38, the two
  `pst-extractor` OST files 34 of 34 and 12 of 12. For `Sub.pst` this libpff
  version stops with an error after 2 messages (7 of 7 match); all 118 were
  checked against `outlook-pst` instead, with the HTML bodies: 246 of 246.
- `eml` for four messages in three layouts: the same bytes in each layout. Python's
  `email` package reads them back with the same attachments, bodies and subjects.

| Measured on an Apple M3 Pro | Time | Reads | Peak resident memory |
| --- | --- | --- | --- |
| 56 KB fixture, count and sizes | about 1 ms | 52 | not measured |
| 92 MB store, 100,000 messages: count and sizes | 0.5 to 1.0 s | 225,207 (58 MB) | 13.4 MB |
| same, hash every part | 0.9 s | not recorded | 13.4 MB |
| 3.52 GB store: count and sizes | 0.3 ms | 43 (16 KB) | 2.4 MB |
| same, extract the 3.5 GB attachment (`81429112…e2d1`, as generated) | 15.1 s | 452,979 | 2.5 MB |
| same, check all 428,559 blocks | 10.5 s | not recorded | 2.2 MB |

Both stores were generated (Unicode, permute) and deleted. A large real store was
not measured. Memory grows with the number of messages in a folder, because names
must be unique in it.

**Cancellation.** The flag is read before each file read, and a read is at most one
block. In nine runs on the two stores the reader stopped 8 to 368 microseconds
after the request. A test cancels each fixture after every possible number of
reads, and no run reads further.

**Damage.** The prototype's cases are tests over the committed stores. The other
readers got the same damage in a generated Unicode PST without encoding.

| Case | Prototype | `outlook-pst` and fork | libpff 20180714 |
| --- | --- | --- | --- |
| B-tree page whose entries point at itself, CRC correct | error after fewer than 10 reads | **process aborts, stack overflow** | `data.bin` not written, exit code 0 |
| XBLOCK that lists itself, CRC correct | that attachment fails, the rest is listed | **process aborts, stack overflow** | `data.bin` not written, exit code 0 |
| One flipped byte in an attachment | that attachment fails with "wrong checksum" | that attachment fails | **wrong bytes written, exit code 0** |
| File cut in half | error | error | `data.bin` not written, exit code 0 |

The prototype was also cut at every 512 bytes and changed at every 97th byte: no
panic, no hang, and no part listed with a hash the generator does not know.
readpst crashed (signal 11) on the first case.

Bounds in the prototype: tree levels must go down by one, so a cycle cannot repeat;
64 pages in the cache; 4 heap blocks for a table; at most 3 blocks while a value is
copied; a block inflates to its declared size, at most 65,512 bytes, or fails;
32 levels of folders and of attached messages; 2^20 subnodes of a node. RTF is
decompressed in memory, up to about 8 times its stored size. Production must
stream it and count listings against the metadata limit.

### Candidates

- **`outlook-pst` 1.2.0**, MIT, Microsoft (`microsoft/outlook-pst-rs` at `c27b280a`
  differs from it in one file). PST only: it refuses the OST magic and version 36.
  A correct walk on good files, the same bytes as the prototype. It reads an
  attachment into memory twice: 1,048 MB for a 500 MB attachment, the prototype
  2.6 MB. It was faster there (0.8 s against 1.6 s). It uses `Rc`, so a store cannot
  move to another thread, and it has no cancellation. It cannot open attached
  messages or OLE objects (36 errors in `Sub.pst`): property type 0x000D is not accepted and the list then
  ends early. Upstream issues #80, #81 and #82 describe this.
- **`outlook-pst-ost` 1.3.0**, MIT, a fork by the author of `markdown-extract`. Adds
  the OST magic and the 4 KiB layout. It read the three real 4 KiB files, and its
  values match the prototype. It refuses Unicode OST files and has the other limits
  above.
- **libpff**, LGPL-3.0. Reads every layout tried. As a worker it would need a C
  build for six targets, and the version tested does not report damaged data.
- **libpst / readpst**, GPL. Compared only as a separate program.

Not run: libpff newer than 20180714, Outlook itself on the fixtures, stores with
more than 2,047 items in a heap page, contacts, calendars and tasks beyond their
text bodies, and any target other than macOS on arm64. The Linux container ran only
the independent tools.

## The Bat! TBB

A mail folder is a directory with `MESSAGES.TBB` and an index. Sources: the
layout notes by Felix Schwarz (2006, free to use,
[archived copy](https://web.archive.org/web/20070507132558id_/http://www.felix-schwarz.name/files/thebat/tbb.txt),
SHA-256 `f2d5b125…1d47`), the MIT reader `dims12/yamlover` at `05968506`, and the
KDE sample. All values are u32.

| Record offset | Value |
| --- | --- |
| 0 | `21 09 70 19` |
| 4 | header size, 48 |
| 12 | time received, Unix |
| 16 | message number |
| 20 | flags: 1 deleted, 2 read, 4 answered, 8 parked, 16 has attachment, 64 flagged, 128 forwarded |
| 28, 32 | color group, priority (5 high, -5 low) |
| 36 | message size |
| 48 | the message, CRLF lines |

The file header is 3,080 bytes; its size is the u32 at offset 4. Records follow
without gaps. The two sources disagree on the place of the flags. In the KDE sample
the index counts 11 unread of 14, which only offset 20 gives.

The message is the one that was received, so `0001 Subject.eml` is a **raw** export
and its parts come from the MIME parser as they do for mbox. Points for production:

- A deleted message stays in the base until the user compacts the folder. List it
  and mark it as deleted in Info. Do not hide it.
- The Bat! can keep attachments as files in a separate directory. The message then
  has no bytes for them: warn, and do not look for the files.
- Memos are only in the index (TBI) and are not shown.
- An empty record (size 0) is an entry of 0 bytes.
- TBB is not mbox: no `From ` lines and no escaping.

Run: `tbb fixtures/messages.tbb` gives the four SHA-256 values in `tbb.tsv`.
`TheBat::Read_TBB` (CPAN tarball `121227c1…89a9`, Perl 5.40.1) gives the same sizes,
flags and body MD5 values. Use a copy of the file, because this module opens it for
writing. On the KDE base both readers find 14 messages, and `tbi` agrees on
offset, number, flags, priority and size for all 14. A changed record magic or size
ends the list with a warning and keeps the messages before it. A test cancels
the listing after every read. A generated 5.02 GB base with 500,000 messages was
listed in 34 s with 500,001 reads (24 MB) and hashed in 7 s more, in 12 to 18 MB
of memory. The time is in the small reads, so production should read ahead in
fixed chunks while it looks for MIME parts, as mbox does.

Observer (`lazyhamster/Observer` at `ddbe6b6d`, LGPL-3.0) has a TBB module. It is a
Windows DLL for FAR Manager, it was not run, and it would leave macOS and Linux
without support. The native reader makes it unnecessary.

## Follow-up work

All slices are native Rust in `crates/core`, read-only, for all six targets (macOS,
Windows, Linux on x86_64 and arm64), with no helper program and no new dependency
(`encoding_rs` and `flate2` are in the lock file). The source file is opened for
reading only. The GUI shows the folder tree and the CLI uses the same entries in
`list`, `extract` and `test`.

1. **Browse and extract PST files.** The user opens a PST and saves messages' text,
   HTML, RTF and attachments. Header, trees, heaps, tables, ANSI and Unicode, three
   encodings, attached messages, OLE objects, links as warnings, password notice.
   Tests: `ansi-permute.pst`, `unicode-cyclic.pst`, the damage cases above,
   cancellation, a generated store above 4 GB in the stress job. Separate support
   rows for ANSI (generated evidence only) and Unicode.
2. **Browse and extract OST files.** Same view for version 23 and 36, with the
   mailbox's top folder. Depends on 1. Tests: `unicode-none.ost`, `4k-none.ost`, a
   wrong inflated size. Version 37, encoding 16 and ANSI OST give a clear message.
3. **Export an Outlook message as a rebuilt EML.** An export action in the GUI and
   the CLI, labeled as rebuilt, with the list of what was lost and the recipients
   from the recipient table. Streams. Depends on 1. Tests: round trip with Python's
   `email`.
4. **Decompress the RTF body in PST and OST.** Done with the streaming LZFu
   decoder that [Mail](../mail.md) uses for winmail.dat. HTML and plain text are
   taken out of RTF that was made from them.
5. **Browse and extract The Bat! message bases.** Done, see [Mail](../mail.md).
   `0001 Subject.eml` raw plus its
   parts, deleted flag and received time in Info. Uses the mbox listing. Tests:
   `messages.tbb`, the two damage cases, a generated base above 4 GB.
6. **Collect missing mailbox samples.** ANSI PST from a real Outlook, a cyclic PST,
   ANSI OST, an encrypted TBB base and a TBB from a current version of The Bat!,
   each made with invented mail. Needs a person with the programs. Until then these
   rows stay pending.
