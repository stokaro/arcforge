# Outlook files

Open an Outlook data file (`.pst`) or the offline copy of a mailbox (`.ost`)
like an archive: folders are folders, and each message is a folder with its text
and attachments ([#1040](https://github.com/stokaro/arcforge/issues/1040),
[#1041](https://github.com/stokaro/arcforge/issues/1041)). The desktop and the
CLI use the same read-only `outlook-rs` provider. It needs no Outlook, no
account and no network, runs nothing from a message, and never changes the
file.

| Format | ID | Files |
| --- | --- | --- |
| Outlook PST | `pst` | Personal folders of Outlook 2003 and later |
| Outlook PST (ANSI) | `pst-ansi` | Personal folders of Outlook 97 to 2002, up to 2 GB |
| Outlook OST | `ost` | Offline copies of a mailbox, Outlook 2003 to 2010 |
| Outlook OST (2013) | `ost-2013` | The same since Outlook 2013, with pages of 4 KiB and packed blocks |

The signature and the version in the file decide what it is, never its
extension. ArcForge does not register `.pst` and `.ost` with the system, because
the types belong to Outlook. Open the file from ArcForge's own Files list, with **File >
Open**, by dropping it on the window, or in the CLI.

## What is listed

- **Folders** start at the one that Outlook shows as the top. In an OST it is
  `IPM_SUBTREE` of the mailbox. A folder that
  Outlook does not show, such as an old Deleted Items, is under
  `Other folders` if it holds messages.
- **Messages that were removed for good** are not listed, although the file can
  still have their data. What is in the Deleted Items folder is listed like
  every other message.
- **A message** is a folder `0001 Subject`. The number is its place in the
  folder and has at least four digits. The subject is cut at 80 bytes.
- **In a message:**
  - `Headers.txt`: the transport headers, if the file has them. A message that
    was sent from this mailbox usually has none.
  - `Message.txt` and `Message.html`: the text and the HTML.
  - `Message.rtf`: the RTF, unpacked.
  - `Properties.txt`: the sender, the recipients and the other properties, for
    an item without transport headers. Contacts, meetings, tasks and drafts are
    such items. ArcForge writes this file; the others are in the store.
  - The attachments under their names.
- **An attached message** is a folder with the same parts, up to 32 levels.
- **An object** that was put into a message, such as a drawing, is listed as the
  compound file that the store holds.
- **A link** to a file elsewhere has no contents in the store. The entry says
  where the link points, and ArcForge does not open it.

An OST holds what Outlook had copied from the server when the file was last
used. A part that Outlook had not downloaded is not in it. When a message says
that it has attachments and the file has none, the message has a warning.

Names lose the characters that Windows reserves, as in [Mail](mail.md). A slash
in a subject or in the name of a folder becomes `_`, and an attachment keeps the
part after its last slash. A name that is taken in its folder, ignoring case,
gets a number: `image (2).png`.
Info shows the class of an item, the sender, the recipients, the subject and the
times, and the type and `Content-ID` of an attachment. **Node** is the number of
the item in the store.

HTML and attachments are the stored bytes. Text is written as UTF-8. HTML that
the store has as Unicode text, or only inside the RTF, is written as UTF-8 too. It
starts with a byte order mark, because the page can name another encoding.

## Text and HTML from RTF

Outlook often keeps a message as RTF and nothing else
([#1042](https://github.com/stokaro/arcforge/issues/1042)). Most messages in
three of the four sample OST files are like that. When Outlook made the RTF from
HTML or from plain text, it marks the RTF and leaves the original recoverable.
If the store has no HTML or no text of its own for the message, or an empty one,
ArcForge takes it out of the RTF:

- `Message.html` comes from RTF that was made from HTML.
- `Message.txt` comes from RTF that was made from plain text.

**Info > Contents** says so for such a file. It is written as UTF-8. The words
and tags are those of the original, but not every byte has to be: the RTF does
not say, for example, which encoding the page had. RTF that was written as RTF
has only `Message.rtf`, and ArcForge does not convert it.

## Save messages as EML

**Archive > Export as EML…** writes the selected messages as `.eml` files, which
mail programs open ([#1043](https://github.com/stokaro/arcforge/issues/1043)).
The command is also in the menu of a row. `afc export message` does the same:

```sh
afc export message mail.pst --entry 7 -o plan.eml
afc export message mail.pst --include 'Inbox/**' --directory inbox
```

One message goes to the file that you name. For several, or for a folder of the
store, you choose a folder. The folders of the store become folders in it, and
the names follow the rules of an extraction. Nothing in that folder is replaced:
a file whose name is taken gets another one.

You can also save to a USB drive with FAT or exFAT and to a network folder.

A message goes to a hidden file first and gets its name when it is complete. If
you cancel an export into a folder, the finished messages stay and the hidden
file is removed. If ArcForge is stopped from outside, a file that starts with
`.arcforge-extract-` can stay in the folder, and you can delete it.

On macOS, if a finished message lacks a damaged attachment and the
export then stops, the warning says whether you canceled or the export
failed. It counts the saved messages and identifies the omitted part
under the actual filename, including any number added to avoid a conflict.

In the save panel you can choose a file to replace, but not the Outlook file
itself. ArcForge refuses that also through a link or another name of the file,
and for every part of an archive that the Outlook file is in.

The store does not have the message as it was received, only its parts. The new
file is built from them, and it says so in a header field:

```
X-ArcForge-Note: Rebuilt from an Outlook file.
 This is not the message as it was received.
```

- **Header.** The transport headers of the store up to their first blank line,
  but for those about the structure of the original message. What comes after the
  blank line can be of another message. Those lines, and lines that are no header
  field, are left out and counted in the report.
  If the store has no such headers, ArcForge makes From, To, Cc, Subject, Date
  and Message-ID from the properties. Bcc is added when only the list of
  recipients has it. Someone without an Internet address, such as a colleague on
  the same Exchange server, is there by name.
- **Text.** The text and the HTML, as alternatives, with the same bytes as
  `Message.txt` and `Message.html`. RTF is there only if the message has no other
  text.
- **Attachments**, with their names, types and bytes. Pictures that the page
  shows are next to it. An attached message is a message in the file.
- **S/MIME.** The signed or encrypted content is the body of the file, as the
  store has it. OpenSSL verified and decrypted exported messages. If the store
  has a text next to that content, the file does not, and the report says so.
- **Contacts, meetings and tasks** are no mail. Their text and attachments are
  exported. Their own fields, such as times, are not.

Not in the file: how the original message was divided into parts, and the
categories, flags and other properties of Outlook. A `DKIM-Signature` does not
match any more. What else a message lacks is named in the report of `afc` and in
**Activity**. An attachment that is damaged, or that the store has only as a
link, is also named in the file itself, in the attachment
`Not in this file.txt`. If something could not be read because the store is
damaged, such as an attachment, the subject or a sender, the app shows an alert,
and `afc` ends with exit code 11. A message of which nothing can be read gets no
file. The alert and the report name it, and the other messages are exported.

The messages of a mailbox or of a base of The Bat! need no export. Each one is
listed as the file that was received: extract it.

## Passwords and encodings

An Outlook password does not encrypt the file. Outlook only asks for it. So
ArcForge opens such a file, does not ask, and says that the file has a password.
The two encodings that Outlook offers as "compressible" and "high encryption"
have no key either, and ArcForge reads both.

A file that Windows Information Protection encrypted, usually an OST, is another
matter. Only an
account of the organization that protects it has the key, so ArcForge names the
reason and does not open it.

S/MIME messages are listed as stored. Nothing is decrypted, and no signature is
checked. A mail program can do both with an [exported message](#save-messages-as-eml).

## Text without a known encoding

An ANSI file has 8-bit text, and a message says which code page its text uses
(`PidTagMessageCodepage`). ArcForge guesses the encoding of:

- **A message that does not name its code page**, or one that ArcForge does not
  have. If the message names the encoding of its Internet form
  (`PidTagInternetCodepage`), ArcForge reads the text in the Windows code page
  with the same letters. Otherwise it takes the code page that most messages
  name, or Windows-1252 when none does.
- **The name of a folder**, which has no code page of its own. ArcForge takes the
  one that most messages name. Only when no message names one is that a guess.
- **8-bit text in RTF** whose code page is missing or cannot be the page of 8-bit
  text, such as 1200, which is UTF-16. A file of any layout can have this.

A guess matters only for letters that are not ASCII. A name, message or file
with such letters has a warning that names the encoding, and the names are marked
as provisional. The report of an export lists the same guesses.
**Archive > Filename encoding…** reads all of this text in the encoding that you
choose: names, subjects, senders, `Message.txt`, `Properties.txt` and exported
files. `afc --filename-encoding` does the same. Text that is not possible in the
chosen encoding is still read as the guess, with its warning, and text whose code
page is known does not change.

## Checks and damage

The header, every page and every block have a CRC-32, and a long value has its
size. ArcForge compares them whenever it reads. A packed block of an OST has to
unpack to the size that the file records for it. Packed RTF has its size and a
CRC-32 of its own, and both are compared. RTF that is only stored has a size and
no checksum. The format has no checksum of a
whole message, so a test cannot say that nothing is missing.

- A file whose header or index is damaged does not open, and the message says
  why.
- A folder, a message or an attachment that cannot be read stays in the list
  with the reason. The others can be read. `afc extract` then ends with exit
  code 11.
- A damaged detail of a message, such as its subject, its sender or its time, is
  named in a warning on the message. The rest of the message can be read. Test
  reports the store as damaged, and `afc extract` ends with exit code 11.
- A folder in itself, a message attached to itself and an index that leads back
  to itself are named and end there. A list that has one block twice, or more
  records than its bytes have room for, is refused.
- Named properties of one store share its list of names. A name of more than 254
  characters, or names that together are longer than that list, are shown as
  numbers.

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
| PST, Unicode | Eight public samples of Outlook and other writers. Every part that both `pffexport` and ArcForge wrote had the same bytes. | Both encodings |
| PST, ANSI | None. No file that Outlook 97 to 2002 wrote was found. | One, with "compressible" encoding |
| OST, Unicode | One public sample, with the same result. | One, with "compressible" encoding |
| OST, 4 KiB pages | Three public samples, with the same result. | One, without encoding |

Microsoft does not document the pages of 4 KiB. ArcForge follows what libpff and
the samples show. An item whose properties do not fit in one block of 64 KiB was
checked only with the fixture, because no sample has one.

Three more fixtures have the generator as their only record: `gaps.pst` has
messages without a part that they should have, `pages.pst` has text without a code
page, and `hostile.pst` has lists and names that no program writes. No sample has
an ANSI text without a code page, so how often Outlook leaves it out is not known.

Exported messages were read with the `email` package of Python 3.13: 720 in the
samples and 13 in `export.pst`, with the attached ones. In 730 of them, the bodies
and attachments had the same bytes as the extracted files. The other three are
signed, and their content is in the new file as a whole, as the store has it. The
tests hold the files to the hashes in `tests/fixtures/outlook/eml.txt`.

The samples are not in this repository. [The mailbox research](research/mailboxes.md)
names them and has their hashes, and describes the formats. `libpff.py` beside
it repeats the comparison.

## Limits

- An OST with the layout of Outlook 97 to 2002 is refused by name. No file to
  check it with is known.
- Address books (`.pab`) are named and not read.
