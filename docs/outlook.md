# Outlook files

Open an Outlook data file (`.pst`) like an archive: folders are folders, and
each message is a folder with its text and attachments
([#1040](https://github.com/stokaro/arcforge/issues/1040)). The desktop and
the CLI use the same read-only `outlook-rs` provider. It needs no Outlook, no
account and no network, runs nothing from a message, and never changes the
file.

| Format | ID | Files |
| --- | --- | --- |
| Outlook PST | `pst` | Personal folders of Outlook 2003 and later |
| Outlook PST (ANSI) | `pst-ansi` | Personal folders of Outlook 97 to 2002, up to 2 GB |

The signature and the version in the file decide what it is, never its
extension. ArcForge does not register `.pst` with the system, because the type
belongs to Outlook. Open the file from ArcForge's own Files list, with **File >
Open**, by dropping it on the window, or in the CLI.

## What is listed

- **Folders** start at the one that Outlook shows as the top. A folder that
  Outlook does not show, such as an old Deleted Items, is under
  `Other folders` if it holds messages.
- **A message** is a folder `0001 Subject`. The number is its place in the
  folder and has at least four digits. The subject is cut at 80 bytes.
- **In a message:**
  - `Headers.txt`: the transport headers, if the file has them. A message that
    was sent from this mailbox usually has none.
  - `Message.txt` and `Message.html`: the text and the HTML.
  - `Properties.txt`: the sender, the recipients and the other properties, for
    an item without transport headers. Contacts, meetings, tasks and drafts are
    such items. ArcForge writes this file; the others are in the store.
  - The attachments under their names.
- **An attached message** is a folder with the same parts, up to 32 levels.
- **An object** that was put into a message, such as a drawing, is listed as the
  compound file that the store holds.
- **A link** to a file elsewhere has no contents in the store. The entry says
  where the link points, and ArcForge does not open it.

Names lose the characters that Windows reserves, as in [Mail](mail.md). A slash
in a subject or in the name of a folder becomes `_`, and an attachment keeps the
part after its last slash. A name that is taken in its folder, ignoring case,
gets a number: `image (2).png`.
Info shows the class of an item, the sender, the recipients, the subject and the
times, and the type and `Content-ID` of an attachment. **Node** is the number of
the item in the store.

HTML and attachments are the stored bytes. Text is written as UTF-8. Text that
the store has in an old code page starts with a byte order mark.

## Passwords and encodings

An Outlook password does not encrypt the file. Outlook only asks for it. So
ArcForge opens such a file, does not ask, and says that the file has a password.
The two encodings that Outlook offers as "compressible" and "high encryption"
have no key either, and ArcForge reads both.

A file that Windows Information Protection encrypted is another matter. Only an
account of the organization that protects it has the key, so ArcForge names the
reason and does not open it.

S/MIME messages are listed as stored. Nothing is decrypted, and no signature is
checked.

## Names in ANSI files

A message in an ANSI file says which code page its text uses. The name of a
folder does not. ArcForge takes the code page that most messages name. When no
message names one, it reads the names as Windows-1252 and marks them as a guess.
**Archive > Filename encoding…** reads them in another one, and so does
`afc --filename-encoding`.

## Checks and damage

The header, every page and every block have a CRC-32, and a long value has its
size. ArcForge compares them whenever it reads. The format has no checksum of a
whole message, so a test cannot say that nothing is missing.

- A file whose header or index is damaged does not open, and the message says
  why.
- A folder, a message or an attachment that cannot be read stays in the list
  with the reason. The others can be read. `afc extract` then ends with exit
  code 11.
- A folder in itself, a message attached to itself and an index that leads back
  to itself are named and end there.

A value is read block by block, so the size of an attachment does not matter for
the memory, and Cancel works inside one.

## What was checked

`research/mailboxes/generate.py` writes the fixtures. They hold no real mail.
`pffexport` of libpff 20180714 read them, and its files are the expected ones in
`tests/fixtures/outlook/manifest.txt`. `items.pst` is not among them: it has a
contact, a meeting and attachments without contents, and the generator is the
only record of it.

| Layout | Files that another program wrote | Fixtures |
| --- | --- | --- |
| Unicode | Eight public samples of Outlook and other writers. Every part that both `pffexport` and ArcForge wrote had the same bytes. | Both encodings |
| ANSI | None. No file that Outlook 97 to 2002 wrote was found. | One, with "compressible" encoding |

The samples are not in this repository. [The mailbox research](research/mailboxes.md)
names them and has their hashes, and describes the formats. `libpff.py` beside
it repeats the comparison.

## Limits

- Text that a message has only as RTF is not read yet.
- A message cannot be saved as one `.eml` file yet.
- OST files are recognized and not read yet.
- Address books (`.pab`) are named and not read.
