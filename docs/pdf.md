# PDF contents

A PDF opens as a document. ArcForge can also list the files in it:
attachments, scripts, metadata, images, sounds and 3D models. In the window,
open the PDF and choose **Open as PDF Contents** in the alert. In the command
line, name the format.

```sh
afc list report.pdf --open-as pdf
afc extract report.pdf --open-as pdf -o files
```

ArcForge only reads the PDF. Scripts are data and never run, and ArcForge
opens no address and no other file that the document names. Info shows those
addresses and files.

## What is listed

| Entry | What it is |
| --- | --- |
| Files at the top level | Attachments: those in the document's list, those in a note on a page and associated files such as the XML of an invoice. |
| `Scripts` | JavaScript of the document, its pages, forms, links and 3D models. A script in a text is saved as UTF-8. The same script in many places is one file, and Info counts the actions. |
| `Metadata` | XMP. `document.xmp` belongs to the document, `object N.xmp` to another object. |
| `Images` | Image data as it is stored, in the order of the pages. A mask comes after its image. |
| `Media` | Sounds as samples, and 3D models as `.u3d` or `.prc` files. |

An attachment keeps its name without folders. A second one with the same name
gets a number, as in `notes (1).txt`. Info shows the recorded name, the other
names, the description, the media type and the dates.

A JPEG is a file at once, and so is JPEG 2000 data with a file header. Other
images are data without a header: `.samples` for the pixels, `.ccitt` for fax
data and `.jb2e` with `.jb2g` for JBIG2. Info gives the width, height, bits and
color space, and the fax settings.

All updates of a document count. When an update replaced a file, the new one is
listed. A program that removes an attachment can leave its record in the PDF.
ArcForge lists such a file, and Info says that another object names it.

## Passwords

ArcForge reads the standard encryption with a password: RC4 with 40 to 128
bits, AES-128 and AES-256. The password to open the document and the one to
change it both work. A document that only limits printing or copying opens
without a password. Some documents encrypt only their attachments: the list
opens, and a file asks for the password. Encryption for certificates is not
read.

ArcForge Unpacker Free does not list the contents of a PDF.

## Checks and damage

ArcForge compares each attachment with the size and MD5 that the document gives
for it, and Flate data with its checksum. A difference counts as damage of that
file, and so does data that ends too early. An extraction leaves the
file out, names it and writes the others, as for
[other formats](zip-browser.md#damaged-files). A PDF gives no checksum for
images, scripts and metadata, so Test calls them unverified.

A wrong length of a file is corrected from the mark at the end of its data, and
Info says so. If the document gives a file more data than there is before that
mark, and no size or MD5 confirms the file, it counts as damaged. An attachment
that the document names, and whose data it does not have, is listed as damaged.

Damage can also be outside the listed files, and then a file can be missing from
the list. Test reports such a document as damaged, and Extract writes the listed
files and ends with exit code 11. Both name the place. This counts as damage of
the document:

- An object or an object stream that cannot be read, or that is not where the
  table of objects says and not anywhere else.
- A record of an attachment that has no name and no data.
- A document whose end is missing, also after an update: objects follow the last
  table, or the last object is not complete. ArcForge then lists the newest
  objects that are complete.
- A document that is shorter than its first object says (one made for the web).

These are no damage:

- A wrong table of objects, if ArcForge finds the objects in the file. The list,
  Test and Extract show a warning.
- Bytes after the end of the document. Zeros and line ends are ignored, and other
  data gives a warning.
- A name with a space in it, or one bracket too many, if no value is lost.
- Bytes before the header of the document.

If the encryption record cannot be used, the document does not open, and
ArcForge never writes encrypted data as a file. That is so for a cut document
with RC4 or AES-128, because a part of its key is at the end.

A file of any size is decoded as it is written, and Cancel works inside it.
The list itself counts what it keeps in memory. A document made to need very
much of it stops with an error that gives the amount.

## What is not read

The pages are never extracted. So ArcForge does not move a PDF away or to the
Trash after an extraction, and does not convert a PDF to an archive: the pages
would be lost.

Images inside the drawing commands of a page, forms in XFA, the folders of a
portfolio, and Brotli data are not read. Fonts and page contents are not
listed.

## Evidence

[The fixtures](../tests/fixtures/pdf) come from
[a script](../scripts/generate_pdf_fixtures.py) that writes one document with
every kind of entry. qpdf 12.2.0 writes the others from it: with object streams
and with each encryption. `files.txt` has the SHA-256 of every entry. Poppler
25.03.0 lists the same attachments and images.

The reader also ran over the test documents of pdf.js (commit `901028623eab`) and
PDFium (commit `8d9f8aba18d4`), 1,488 files: none crashed it, and every attachment
that `pdfdetach` wrote has the same SHA-256. Those files are not in this
repository. The first study of the format is in
[PDF, PDB, SWF and FLV](research/documents-debug-media.md#pdf).
