# Saved mail and mailboxes

Open a saved message, a web page saved as MHTML, a mailbox, a message base of
The Bat! or a `winmail.dat` like an archive: each part is an entry that can be previewed,
extracted, tested and hashed ([#109](https://github.com/stokaro/arcforge/issues/109)).
The desktop and the CLI use the same read-only `mail-rs` provider. It never
fetches a URL, renders HTML, runs a script, decrypts a part or checks a
signature, and needs no mail application or account. Outlook PST and OST files
have a [page of their own](outlook.md).

| Format | ID | Recognized by |
| --- | --- | --- |
| Email message (RFC 5322 with MIME) | `eml` | a header block with a field only mail has (`Received`, `MIME-Version`, `Message-ID` and others) or two of `From`, `To`, `Date`, `Subject`, `Cc`; or a `.eml` name and a first line that is a header field |
| MHTML web archive | `mht` | the same, with a `Snapshot-Content-Location` field or a `.mht` or `.mhtml` name |
| Mailbox (mboxo, mboxrd) | `mbox` | a first line that starts with `From ` and a header after it; or a `.mbox` or `.mbx` name |
| TNEF (`winmail.dat`) | `tnef` | the signature `78 9F 3E 22` |
| Message base of The Bat! (`MESSAGES.TBB`) | `tbb` | the signature `20 06 79 19`; or a `.tbb` name, to say why an encrypted base does not open |

## What is listed

Every part of a message that is not a multipart is an entry. Multiparts
are not entries; their parts are listed in order in the same folder.

- A part's name is its `Content-Disposition` `filename`, else its
  `Content-Type` `name`. Both are decoded from RFC 2231 parameters (with
  continuations and a charset) and RFC 2047 encoded words; 8-bit names that
  are not UTF-8 are read as Windows-1252.
- In an MHTML file a part without a name is named by the last segment of its
  `Content-Location`, percent-decoded. A location that ends in `/` names no
  file.
- A text or HTML part that is not an attachment and has no name is
  `Message.txt` or `Message.html` (`Page.html` in MHTML). Other parts
  without a name are `Part N.ext`, with `N` the part number and the
  extension from the content type.
- A name keeps only its last path segment, has the characters Windows
  reserves and control characters as `_`, loses trailing dots and spaces,
  gets `_` before a device name and is shortened past 200 bytes with a hash
  and its extension kept. The name as stored stays in the entry's details.
- A name that is already taken in its folder, ignoring case, is numbered
  as the Finder and mail applications number copies: `image.png`,
  `image (2).png`, `IMAGE (3).PNG`. Nothing is overwritten on extraction,
  and every entry keeps its own ID.
- An attached message (`message/rfc822`, or a part of a `multipart/digest`
  without a type) is listed as `<name>.eml`, its bytes as stored, beside a
  folder `<name>` with its parts. The name is the part's file name or the
  attached message's subject.
- A mailbox lists each message the same way: `0001 Subject.eml` and the
  folder `0001 Subject`. The number has at least four digits, and the
  subject is cut at 80 bytes. A subject is no path: a slash in it becomes `_`
  ([#1046](https://github.com/stokaro/arcforge/issues/1046)), and Info shows it
  as it is.

Info shows for each part its MIME part number as IMAP numbers it (RFC 3501
6.4.5), content type, charset, transfer encoding, disposition, stored name,
`Content-ID`, `Content-Location`, description and the byte positions of its
header and body. A message's sender, recipients, date, subject and
`Message-ID` are shown for the file and for each attached or mailbox
message. Every entry of a message has the message's `Date` as its time, in
UTC; extraction does not write it to the files. `Content-ID` and
`Content-Location` links are kept as details and never followed.

## Transfer encodings

A part is read from the file and decoded as it is read, so a large
attachment never sits in memory. Opening the file reads every part once to
find its size; reading checks that the part still decodes to that size.

| Encoding | How it decodes |
| --- | --- |
| `7bit`, `8bit`, `binary`, none | as stored |
| `base64` | characters outside the alphabet, padding included, are skipped, as RFC 2045 says; bits left over at the end are dropped |
| `quoted-printable` | `=XX` codes, soft line breaks and spaces before a line break as RFC 2045 says; an `=` that starts neither stays; line breaks stay as stored |
| `x-uuencode`, `uuencode`, `x-uue`, `uue` | the lines between `begin MODE NAME` and `end`, as Python's email package reads them |

A part in another encoding, or uuencoded without a `begin` line, is listed
as stored with a warning. Charsets are not converted: a part's bytes are
its decoded bytes.

## Boundaries and damage

The line break before a boundary belongs to the boundary (RFC 2046). A
multipart that the file ends before it closes keeps the parts that are
there, and its last line break is taken as the missing boundary's, as
Python's parser takes it; the file gets a warning, Test reports it as damaged,
and an extraction says that [files may be missing](zip-browser.md#damaged-files).
A multipart without a
boundary parameter is one part with a warning. Multiparts and attached
messages nest up to 32 levels; a deeper one is one part with a warning.
A header line that is not a field ends the header, as mail readers take it.

Header bytes count against the metadata limit and every part against the
entry limit, before anything is kept, so a header flood or a flood of
empty parts is refused rather than held in memory. Opening reads the
whole file once.

## Mailboxes

A message starts at a `From ` line that follows a blank line or starts the
file, or at a `From ` line with a sender, a weekday and a time of day
(`From someone Mon Dec  9 10:00:00 2024`) anywhere. A body line such as
`From here on` after text does not split the message. The blank line before
the next `From ` line, and one at the end of the file, separate messages
and are not part of them. Lines that the writer escaped as `>From ` stay as
stored in the `.eml` and in the parts; mboxo and mboxrd cannot be told
apart from the file. Python's `mailbox` module splits at every `From ` line;
the fixtures escape such lines, so the two readers agree on them.

## Message bases of The Bat! (#1044)

The Bat! keeps a mail folder in a directory with `MESSAGES.TBB` and an index.
ArcForge needs only the base. It lists the messages like those of a mailbox:
`0001 Subject.eml` has the bytes that were received, and the folder
`0001 Subject` has its parts. Nothing is escaped in a base, and a `From ` line
in a message is text.

- **Info** shows when a message was received and its status: read, answered,
  forwarded, parked, flagged or deleted. It shows its priority and its color
  group if they are set.
- **A deleted message** stays in the base until The Bat! compresses the folder.
  ArcForge lists it like the others. Info of the file has the number of deleted
  messages.
- **Attachments kept elsewhere:** The Bat! can keep attachments as files in
  another folder. A message that is marked as having an attachment and has none
  in it gets a warning. ArcForge does not look for the files.
- **Memos** are in the index only and are not shown.
- **Damage:** the base has no checksums. ArcForge checks that each message ends
  where the next one starts. The header of the file says where the first message
  starts. If there is one before that place, ArcForge starts with it and shows a
  warning. If the length of a message is wrong, the message is
  shown up to the next one, and an entry `(missing end)` has the reason. Bytes
  that belong to no message are listed as `Unreadable data at` their offset. The
  messages before and after can be read, a test reports the damage, and
  `afc extract` ends with exit code 11.
- **An encrypted base** does not open. The Bat! Professional can encrypt its
  bases. No description or sample of an encrypted one is public, so ArcForge
  cannot recognize it for certain: it refuses every `.tbb` file without the
  known layout and gives this as the likely reason.

ArcForge does not register `.tbb` with the system, because the type belongs to
The Bat!. Its own Files list shows such files.

The layout and its sources are in [the mailbox
research](research/mailboxes.md#the-bat-tbb). `research/mailboxes/generate.py`
wrote the fixture. `TheBat::Read_TBB` 0.02, a Perl module, gave the place, size
and flags of each message. At its places are the same bytes as in the `.eml`
files of ArcForge, in the fixture (6 messages) and in two bases that The Bat!
wrote: the sample of the module (1 message) and the one of KDE's mail importer
(14 messages). A generated base of 6.2 GB opened in 32 seconds with 14 MiB of
memory, and the message after the first 4 GB was read.

## TNEF

Outlook and Exchange put a message's attachments and properties in a
`winmail.dat` (MS-OXTNEF). ArcForge reads its attributes in order and
checks each one's length and checksum on open. A wrong checksum is a
warning on the attachment, or on the file for a message attribute. A file
that ends inside an attribute lists the attachments before it with a
warning, and Test reports it as damaged; one that ends inside its first attribute does not open.

Each attachment's name is its `PR_ATTACH_LONG_FILENAME`, else
`attAttachTitle`, `PR_ATTACH_FILENAME` or `PR_DISPLAY_NAME`, decoded from
the stream's OEM code page or UTF-16. Info shows the short name, MIME type
and `Content-ID` from the attachment's MAPI properties, and the
attachment's modification time is the entry's time. The plain text body
(`attBody`) is `Message.txt`. An attached Outlook message is
`<name>.tnef`, the TNEF stream of its `PR_ATTACH_DATA_OBJ`, which can be
opened in turn.

The message's `PR_RTF_COMPRESSED` property in `attMAPIProps` becomes
`Message.rtf`. An attachment with the same name becomes `Message (2).rtf`.
The two entries contain the original body bytes and the attachment bytes
respectively. ArcForge does not render Rich Text or run embedded objects.

ArcForge checks the header and both lengths before exposing the body.
For [LZFu](https://learn.microsoft.com/en-us/openspecs/exchange_server_protocols/ms-oxrtfcp/592e0b55-8b86-45ae-b9d1-b4830e2969ea)
it checks the end reference and the compressed payload's CRC. For
[uncompressed MELA](https://learn.microsoft.com/en-us/openspecs/exchange_server_protocols/ms-oxrtfcp/20dbae84-b3ef-407a-9e8b-11f748c7d845)
the checksum field is ignored. The decoder uses a 4 KiB sliding window
and reads the property again on demand. A damaged body produces a warning.
Other readable parts stay available. Cancellation and resource limits
still apply to the entire operation.

## Why ArcForge parses mail itself

The issue asked for a pinned native parser to be evaluated. The Rust
parser considered, `mail-parser`, takes the whole message as one byte
slice, refuses input of 4 GiB or more, and decodes transfer-encoded parts
while it parses. A mailbox of several gigabytes, or a large attachment,
would have to be read into memory and decoded before the first entry could
be listed.
ArcForge needs the opposite: the byte range of each part in the file, its
decoded size, and a decoder that runs while the part is read. The parser in
`crates/core/src/archive/views/mail` reads the file once, a line at a time,
keeps only headers, and leaves bodies in the file. Header decoding uses
`encoding_rs`, which ArcForge already pins, and dates use `jiff`'s RFC 2822
parser. No new dependency was added.

## Evidence

`scripts/generate_mail_fixtures.py` writes the fixtures in
`tests/fixtures/mail` inside the pinned Debian image
`debian@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0`
with `python3` (3.13.5) and `tnef` (1.4.18) installed:

```sh
docker run --rm -i debian@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0 bash -c \
  'apt-get update -qq && apt-get install -y -qq python3 tnef >/dev/null && cat > /gen.py &&
   python3 -I /gen.py /out >&2 && tar -C /out -cf - .' \
  < scripts/generate_mail_fixtures.py | tar -C tests/fixtures/mail -xf -
```

Python's `email` package writes the messages, its `mailbox` module writes
the mailbox, and the TNEF stream is assembled from MS-OXTNEF. Python's
parser decodes every part, and Debian's `tnef` extracts the TNEF
attachments, for `manifest.txt`. The generator seeds its MIME boundaries
and fixes the mailbox dates, so a second run writes the same files. The
core tests in `crates/core/src/archive/source/tests/mail.rs` read every
part and compare its size and SHA-256 with that manifest; they cover
Unicode and repeated names, an attached message, a digest, an MHTML page,
mailbox separators, a damaged message, a truncated and a corrupted TNEF
stream, 40 nested multiparts, a header flood and a flood of parts. The
conformance manifest holds the same four formats to the same readers.

Where ArcForge and Python decode differently, the fixtures avoid it and the
difference is ArcForge's choice: quoted-printable keeps CRLF line breaks
(Python writes LF), drops an `=` and spaces at the very end of a part (a
soft break before the boundary; Python keeps them), and reads `==` as an
`=` that starts no code followed by a code (Python reads it as one `=`).
