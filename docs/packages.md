# Packages and Unix archives

ArcForge reads AR, CPIO, Apple Archive and XAR files, and the Debian (DEB), RPM and
macOS installer (PKG) packages made of them (#85). They open in the desktop,
the CLI, Quick Look and the Explorer preview, also from inside another
archive, and list, search, preview, hash, test and extract as a TAR does.
They are read only. Nothing installs: no package manager runs, no script
runs, and a signature is reported and never trusted.

The readers are ArcForge's own, in `crates/core/src/archive/package`, written
from the public descriptions listed under [Sources](#sources). They decode
with the codecs of `stream-rs`, read XML with `quick-xml`, and compute
digests with the RustCrypto `md-5`, `sha1`, `sha2`, and `sha3` crates. No C library
and no external program is used.

For files embedded in Windows setup programs, see [Installer files](installer-files.md).

## What a package shows

A DEB, an RPM or a PKG opens as the files it would install, at the root of
the archive, where they would go on the system. The package's own data is in
one folder, **Package Data**:

| Package | Files at the root | Package Data |
| --- | --- | --- |
| DEB | the members of `data.tar.*` | the members of `control.tar.*` (`control`, `md5sums`, `conffiles`, maintainer scripts, …), and any other member such as a signature (`_gpgorigin`) or `debian-binary` when it holds more than the version |
| RPM | the files of the payload, under the names the header gives them | `Signature Header` and `Header`, the bytes of the two header structures, and `Scripts/<name>` for each script in the header (`pre`, `post`, `preun`, `postun`, `pretrans`, `posttrans`, triggers numbered) |
| PKG | the payload of each component, under its install location | `PackageInfo`, `Distribution`, `Bom`, resources and any other XAR member, and each component's `Scripts` archive as the files in it |

Choice: one view, with the installed files first. The files a package
installs are what a user opening it looks for, and that is what the
platform's own tools show (`dpkg -c`, `rpm -qlp`, `pkgutil --payload-files`).
Putting the package's own data in one folder with a clear name keeps it
reachable without a second view or a mode, and it cannot be mistaken for an
installed file, since no package installs into a folder of that name at the
root. Two other presentations were weighed: only the outer members, with
the nested open ArcForge already has (`data.tar.xz` opens as a TAR), which
hides the files behind two steps and gives an RPM nothing to open; and two
views to switch between, which doubles the states of the workspace for
little gain. The outer members stay reachable: **Open As** offers the AR
archive of a DEB and the XAR archive of a PKG, and lists them as they are
stored. An RPM has no outer archive, so its headers are entries.

Every entry keeps the identity of its raw member: Info's **Stored in** names
the member or part that holds it (`data.tar.xz`, `the payload`,
`component.pkg/Payload`), and the test, the hash and the extraction read that
member. Two entries with the same path stay two entries, listed and counted
apart, and the second is marked in Info. Extraction writes the later one of a
CPIO, a DEB, an RPM or a PKG, as their tools do when they write one after the
other, and reports the earlier as superseded, unless it is a folder that comes
again. In an AR or XAR archive, where
two members of one name are different files, such as the objects of a
library, extraction writes all of them and gives the later ones
[new names](zip-browser.md#names-the-destination-cannot-use), such as
`short (1).txt`.

### Images that start Linux

An `initrd` or `initramfs` has several CPIO archives, one after the other: often
one or more that are not compressed, with new code for the processor, and then
the system in a compressed one. Zeros can be between them. ArcForge lists all of
them, in one list and in the order of the file, as Linux unpacks them
([#1117](https://github.com/stokaro/arcforge/issues/1117)). A folder that comes
again is the same folder. Of files with one path, extraction writes the last one,
as Linux does. Hard links belong to the archive that they are in: when a later
archive replaces one file of a set of hard links, the others keep the old data
here, and probably not in Linux. Info has the number of archives, and the
compression of each kind of them.

A later archive can have a file below a link of an earlier one, such as
`lib/new` with `lib` a link to `usr/lib`, and Linux writes it to `usr/lib/new`.
The list shows it there, and Info shows how it is stored. The links are followed
inside the archive only, 40 for one path at most, before anything is written. A
path that leads out of the archive that way stays as it is.

What follows an archive can be one of three things:

- An archive, as it is or in a stream. When it is damaged further on, files are
  missing, and the extraction says so.
- What looks like an archive and cannot be read: a stream of gzip, bzip2, XZ,
  Zstandard, LZ4 or LZMA that is damaged, one of LZO, which ArcForge does not read,
  or data with parts of a CPIO in its first 16 MiB. The list and the extraction
  name the format and say that files can be missing, and the exit code is 11.
- Anything else, such as the boot settings of Linux or a text in a stream that
  decodes well. The list and the extraction give a warning. When the end of such a
  stream is known, ArcForge goes on behind it, and an archive behind other data that
  has no end of its own counts as missed. In such data ArcForge looks at the first
  100 streams, and says so when there are more. A stream that is empty or has only
  zeros is passed over without a word. LZMA and the old form of LZ4 have no check, so
  such a stream is also searched for parts of a CPIO.

### Links to absolute paths

The top folder of a DEB, of an RPM and of a CPIO with an `init` is the top of a
file system, so a link in it to `/usr/lib/a.so` leads to the `usr/lib/a.so` of
the package. Extraction writes such a link as a relative one to the same place in
the destination, under the [rules for all links](zip-browser.md#links). In any
other CPIO, a link to an absolute path is left out.

Info shows the package's facts as data: name, version, architecture,
summary and description, maintainer or packager, license, homepage, build
time, installed size, dependencies as text, install location, the
components of a product package, and the names of the scripts. RPM files
that the package only names (`%ghost`) have no data and are counted, not
listed. Scripts are entries of text: preview shows them as text, and
extraction writes them as files. Nothing runs them.

## Signatures and checks

A signature is reported as **Present, not checked** with its kind (`OpenPGP`,
`PGP`, `_gpgorigin`, the `RSA` or `CMS` signature of a XAR), or **None in
the file**.
ArcForge never checks a signature, so neither an open, a test nor an
extraction says who made a package. Checksums the format has are checked,
and the test report says which, in the CLI (`test` prints them after the
summary, and `--json` has them as `checks`), in the desktop's test alert and
in the activity log:

| Format | Checked | When |
| --- | --- | --- |
| AR | nothing: the format has no check | members test as unverified |
| CPIO | `crc` format: the sum of each file; a compressed CPIO: the stream's check | each file as it is read; the stream by Test |
| XAR | the table of contents' checksum (SHA-1, SHA-256, SHA-512 or MD5); each member's extracted and archived checksum | the table when the archive opens; each member as it is read |
| DEB | the check of each compressed member; the `md5sums` list of the installed files | members by Test; `md5sums` by Test only, as dpkg does not check it on install |
| RPM | Header (SHA-1, SHA-256, SHA3-256), stored and uncompressed payload (SHA-256, SHA-512, SHA3-256), and the combined header and payload MD5 when present. File digests come from the main header. | Header and payload at open. Files as they are read. |
| Apple Archive | POSIX cksum, SHA-1, SHA-256, SHA-384 and SHA-512 | every recorded member digest on read |
| PKG | as XAR, plus any Apple Archive member checks | at the package and member layers |

A header or a table of contents that does not match its digest refuses the
file, since its offsets and names cannot be trusted. A payload that does
not match is damage that the open and the test report; the files listed
before it stay readable. RPM 6 can record several digests for the same
content. Every supported digest must match. The reader checks the payload
as compressed input enters the decoder and as decoded CPIO bytes leave it.
Both checks include data skipped while listing files. The uncompressed
digest includes CPIO padding. A matching SHA-256 cannot excuse a bad
SHA3-256. In RPM 4 the MD5 that includes the header is checked separately
even when the payload also has its own digest. An unsupported algorithm in
tag 5093 appears with its number in the warnings and check summary. All
bytes read to finish a digest count toward the input budget, including any
tail after the compressed stream. These comparisons do not authenticate the
publisher.

## Extraction

Files, folders, symbolic links and hard links follow the shared placement,
link and collision rules of a TAR ([TAR policies](tar.md)): a path that
leaves the destination is refused before anything is written, a symbolic
link is created only where its target stays inside, and a hard link is
linked to its file or copied when the file system has no hard links. Device
files and FIFOs are skipped and reported; ArcForge creates neither. Owners,
groups, file capabilities, extended attributes, and the set-user-ID,
set-group-ID and sticky bits are shown in Info and never applied. Modification
times and permissions are restored with the
[rules of all formats](zip-browser.md#times-and-permissions-of-what-is-extracted). A PKG's
payload is extracted relative to the destination, never to its install
location on the system.

## Variants

| Family | Read | Not read |
| --- | --- | --- |
| AR | AIX big (`<bigaf>`, linked members), common (System V), GNU long names (`//` table), GNU thin (`!<thin>`, chosen sibling files), BSD long names (`#1/n`), duplicate names; the GNU symbol table is named in Info and not listed, and BSD's `__.SYMDEF` is a member, as Apple's `ar x` extracts it | thin references to directories or to members of other libraries, AIX archives with free lists, and the older AIX small layout (`<aiaff>`) |
| CPIO | new ASCII (`070701`), new ASCII with sums (`070702`), portable ASCII (`070707`), old binary in both byte orders; raw or in gzip (CPGZ), zlib, bzip2, XZ, LZMA, lzip, Zstandard, LZ4, Brotli or compress; several archives one after the other ([below](#images-that-start-linux)) | data after the last archive that is no CPIO, such as the boot settings of Linux: a warning says that it follows |
| XAR | version 1, encodings none, gzip (zlib data), bzip2, lzma, xz; files, folders, links, hard links, devices; checksums SHA-1, SHA-256, SHA-512, MD5 | another encoding: the member is listed and refused by name |
| DEB | format 2.0 with control and data members stored or in gzip, XZ, Zstandard, bzip2 or LZMA; the format before 2.0 (`0.939000`) | a member in another compression: the package opens with that member as it is and a warning |
| RPM | formats 3, 4 and 6; binary and source packages; payloads in CPIO with names, or without them (`07070X`, RPM 6 and `rpmbuild` with large files); stored, gzip, bzip2, XZ, LZMA, Zstandard | delta RPMs (`drpm`) and an unknown compression list the files of the header and refuse their data by name. Delta reconstruction is not planned because it needs the exact installed base and the reader works independently of the host's package database. |
| PKG | flat component and product packages with CPIO payloads and scripts (stored, gzip or pbzx) or Apple Archive payloads | Older directory packages are unsupported |
| Apple Archive | `AA01` and compatible `YAA1` entries, plain or compressed | No encrypted containers, patch reconstruction or data-free file manifests |

### Apple Archive

Open a standalone `.aar` or `.yaa` from the file panel or CLI. Opening a
flat package with an Apple Archive payload shows its files under the
component's install location. A malformed or unsupported component stays in
**Package Data** with a reason. Open the package as **XAR** to export the
original payload. No installation or external decoder is needed.

The reader accepts `AA01` and the matching fields of `YAA1`. Each member's
header declares the sizes of its fields and following blobs. ArcForge uses
the UTF-8 path and link target, type, mode, owner and group IDs, data length
and modification time. Auxiliary data such as ACLs and extended attributes
is skipped by length. A hard-link record with no file data stays listed.
ArcForge never fetches missing data from the host. A malformed standalone
archive fails to open.

| Frame | Decoders | Limits |
| --- | --- | --- |
| Plain | Stored headers and blobs | All offsets refer to the current archive |
| `pbze` | LZFSE v2, LZVN and literal blocks | LZFSE v1 is unsupported |
| `pbz4` | LZ4 with linked subblocks | The dictionary stays in the current chunk |
| `pbzx` | XZ with LZMA2, or LZFSE and LZVN as identified in each chunk | The XZ reader enforces its window budget |
| `pbzz` | zlib | The stream must end at the declared length |

Each chunk declares its stored and decoded sizes. Equal sizes mean stored
bytes. LZFSE and LZ4 use bounded buffers with a 64 MiB ceiling on the
decoded size of one chunk. The caller's memory budget also applies. Earlier
chunks in the same part decode on the way to a selected file. ArcForge
keeps the largest workspace requirement for later preview and extraction.
A preview reports the result of the member's own checks. Test reads
through the archive and checks each recorded `CKS`, `SH1`, `SH2`, `SH3`
and `SH5` value. These are POSIX cksum, SHA-1, SHA-256, SHA-384 and
SHA-512. An XAR payload digest covers the bytes at the XAR layer, before
any internal Apple frame is decoded. These checks do not authenticate the
publisher.

#### Reproduce the Apple fixtures

On macOS, point the [generator](../research/apple-fixtures/generate.py) at
a new directory and an ArcForge CLI build. It creates its own sample files.

```sh
cargo build --locked -p arcforge-cli
python3 -I research/apple-fixtures/generate.py /tmp/arcforge-aa-example \
    --check-cli "${CARGO_TARGET_DIR:-target}/debug/afc"
diff -rq tests/fixtures/apple-archive /tmp/arcforge-aa-example
```

On macOS 27.2.1 the seven `aa` archives and the synthetic XAR wrapper
regenerated byte for byte. The CLI matched all regular files and the
relative link extracted by `aa`. The two LZFSE inputs exercise LZVN and
LZFSE v2. The large LZ4 input uses linked subblocks. A unit test changes
the header magic to exercise the common legacy fields. Another puts the
LZFSE chunks behind a `pbzx` tag. These two variants are synthetic.

For `example.pkg`, both `xar` and `pkgutil --expand` returned the original
`aa` archive. The CLI's result matched `aa extract` on that payload.
`pkgutil --expand-full` on this system tried CPIO and rejected the synthetic
wrapper. For an independent comparison, the generator builds two ordinary
packages from the same directory with `pkgbuild`, using its default
compression and `--compression latest`. Both fully expanded with
`pkgutil --expand-full` and matched all the files and the link. A direct
comparison against an Apple-supplied update package remains unverified.

### GNU thin libraries

A thin archive is an index. ArcForge reads the names and declared sizes
without following them to disk. In the desktop app, request a preview and
choose the matching file. With the CLI, approve each input separately.

```sh
afc extract --output unpacked --sidecar short.txt=short.txt \
    --sidecar odd.txt=odd.txt -- thin.a
```

The file must be a regular file beside the index, with the recorded name
and size. Links, directory components and references into another library
are unsupported. The archive has no payload checksums, so a size match
cannot establish that these are the original bytes. ArcForge checks for
changes during the copy, protects the approved inputs against replacement
and leaves them in place even when automatic source cleanup is enabled.

### AIX libraries

For a big archive, ArcForge follows the member links in order. A file can
come before its predecessor on disk. A repeated offset, an overlapping
extent, a broken back link or a member index that disagrees with the
chain prevents opening. ArcForge reads the index one field at a time
and checks the ranges of the 32-bit and 64-bit symbol tables without
reading their contents. An archive with unused blocks linked into a free
list needs compaction first.

Support for the older small format is not planned. Its link fields have
a different layout, and we have no independently produced small archive
to check it against. LLVM produces the big format. See the [fixture
instructions](../tests/fixtures/package-variants/README.md#aix-big-archives)
for round trips of text files and 32-bit and 64-bit objects.

## Malformed input

Every length, offset, count and alignment read from a file is checked
before it is used, against the file's size and against what the structure
around it allows: an AR member against the file, a CPIO name against 64 KiB
and its data against the stream, an RPM header's index and store against
RPM's own limits and the file, each RPM tag's type, count and offset against
the store, a XAR heap offset against the file and its nesting against 1024
levels. A failure names what is wrong and where, as `the ar member at byte
8 declares 4 bytes, more than the file has`. Damage after the first member
lists what comes before it, with a warning, and the test reports the damage.

Work the user starts has no entry, size or time limit: an open shows how
much of the file it has read and stops when canceled, and the test, hash and
extraction show progress and stop on Stop. Work in the background, such as
an automatic preview or Quick Look, keeps to `ArchiveLimits::default()`. A
compressed part is decoded as a stream, never held in memory. A XAR table
of contents is read as a stream of elements, at most 1,024 deep and with at
most 4 MiB of text in one element, and what it lists is charged to the
metadata budget. The only things read into memory whole are an RPM header
(with at most 65,535 tags and 256 MiB of data, RPM's own limits), a DEB's
`control` file (at most 1 MiB) and `md5sums` list, and a PKG's
`PackageInfo` and `Distribution` (at most 16 MiB each); each is charged to
the metadata budget, which work in the background keeps to.

The parsers are covered by cut and changed copies of every fixture and by
random changes to a XAR table of contents, in
`crates/core/src/archive/package/tests/malformed.rs`, and by the negative
cases of the [conformance harness](conformance.md).

## Detection

Detection goes by content, never by the name. `!<arch>` and `<bigaf>` identify AR. An AR with
`debian-binary` as its first member is a DEB; `xar!` is XAR, and a XAR whose
table of contents names `PackageInfo` or `Distribution` at its top, or
`PackageInfo` in a folder at its top, is a PKG;
the RPM lead's signature is RPM; a CPIO header must be valid as a whole, not
only its magic. A compressed CPIO opens as the CPIO, with its stream under
Open As. An archive that only looks like a package, such as an AR whose
first member is `debian-binary` without control or data members, opens as
the archive it is, with a warning that says why.

The [formats page](formats.md) shows the supported extensions. Open Apple
Archives from inside ArcForge. The original package formats appear in the Files
sidebar, in the macOS bundle's document types and in the Windows
registration, at the same rank as the other formats: ArcForge is offered in
Open With wherever macOS allows it and leaves existing defaults in place.
On macOS versions that reserve `.pkg` for Installer, use ArcForge's open
panel to read a flat installer package. The panel lists every file and
ArcForge opens by content. macOS declares `.cpio`, `.cpgz`, `.xar` and
`.pkg`; ArcForge imports `com.redhat.rpm-archive` and
`org.debian.deb-archive` as other archive apps do, and gives `.a` no type.
The Linux desktop file lists ZIP, 7z, TAR, and supported compressed TAR types.
To browse an installer package in ArcForge on Linux, open it from the app.

## Reference fixtures

`tests/fixtures/package-corpus.txt` holds 42 files: each was written by the
format's own tool and read back by it, and the corpus records every member's
kind, mode, size and SHA-256. All 42 open. For `thin.a`, GNU `ar p` reads
the two original files through the index. The test supplies both by name
and compares them with the same files in `common.a`.
`scripts/generate_package_fixtures.py`
records the commands; it runs on three systems and joins the parts:

| Part | System | Tools |
| --- | --- | --- |
| `debian` | `debian:trixie` container on the `vcluster-mac` Docker context, as root | GNU ar 2.44, GNU cpio 2.15, dpkg-deb 1.22.22, rpmbuild 4.20.1, bsdtar 3.7.4, XZ Utils 5.8.1, zstd 1.5.7 |
| `fedora` | `registry.fedoraproject.org/fedora:43` container on the same context, as root | rpmbuild and rpmsign 6.0.2, xar 1.8dev, and `rootfiles-5.2-5.noarch.rpm` of Red Hat Linux 6.2, an RPM 3 package written by RPM 2.92 |
| `macos` | macOS 27.2.1 | ar, ditto, xar, pkgbuild, productbuild; `pkgutil --expand-full` reads the packages back |

```sh
docker --context vcluster-mac run -d --name b6pkg-debian debian:trixie sleep infinity
docker --context vcluster-mac exec b6pkg-debian apt-get install -y binutils cpio dpkg-dev rpm libarchive-tools xz-utils zstd bzip2 python3
docker --context vcluster-mac exec b6pkg-debian python3 -I /gen/generate_package_fixtures.py debian > debian.part
docker --context vcluster-mac run -d --name b6pkg-fedora registry.fedoraproject.org/fedora:43 sleep infinity
docker --context vcluster-mac exec b6pkg-fedora dnf install -y rpm-build rpm-sign xar gnupg2 cpio python3
docker --context vcluster-mac exec b6pkg-fedora python3 -I /gen/generate_package_fixtures.py fedora /gen/rootfiles-5.2-5.noarch.rpm > fedora.part
python3 -I scripts/generate_package_fixtures.py macos fedora.part > macos.part
python3 -I scripts/generate_package_fixtures.py join debian.part fedora.part macos.part > tests/fixtures/package-corpus.txt
```

The script is copied into each container before it runs there, and the
containers are removed afterwards. The RPM 3 package comes from
`https://legacy.redhat.com/pub/redhat/linux/6.2/en/os/i386/RedHat/RPMS/` and
is checked against the SHA-256 in the script; it holds public-domain files.
Fedora's xar cannot read the Base64 names it writes for non-ASCII file
names, so the macOS part extracts the XAR files of the Fedora part with
Apple's xar.

In the tests, `package::tests::corpus` lists and reads every fixture and
compares each entry's path, kind, mode, size, SHA-256 and link target with
the corpus, and the [conformance harness](conformance.md) extracts eleven of
them and compares the files on disk.

## Comparison with the tools

`scripts/verify_package_interop.py` extracts every fixture with the CLI and
with the format's own tool, each into a new folder, and compares the trees:
every regular file byte for byte and by its permission bits, every symbolic
link by its target. A file only one side writes fails the run, unless it is
one of the differences this page describes, which the report names: a
device or FIFO, which ArcForge does not create; the RPM headers, which
ArcForge shows as files; an RPM script, which must equal what
`rpm -qp --qf '%{POSTIN}'` and its siblings print; a DEB member beside
control and data, which must equal what `bsdtar -xOf` or GNU `ar p`
prints; BSD's symbol table,
which Apple's `ar` extracts and GNU `ar` does not. A file whose archive
records no mode is compared by its bytes, as each side gives it its own
default mode.

Build the CLI for the system that runs the tools, then run the script there
as root, in a throwaway container for Linux:

```sh
cargo build -p arcforge-cli
docker --context vcluster-mac cp target/debug/afc b6pkg-debian:/interop/bin/
docker --context vcluster-mac cp scripts/verify_package_interop.py b6pkg-debian:/interop/scripts/
docker --context vcluster-mac cp tests/fixtures/package-corpus.txt b6pkg-debian:/interop/corpus.txt
docker --context vcluster-mac exec b6pkg-debian python3 -I /interop/scripts/verify_package_interop.py \
    --cli /interop/bin/afc --corpus /interop/corpus.txt --directory /interop/out
```

The Linux CLI was built for arm64 in a `debian:trixie` container and run in
the two containers that made the corpus; the macOS CLI was built on the Mac.
On 2026-12-11 every fixture that a tool there reads matched, so each of the
41 that opened then but one matched on at least one system:

| System | Tools | Matched | Not compared there |
| --- | --- | --- | --- |
| Debian 13 container | GNU ar 2.44, GNU cpio 2.15, dpkg-deb 1.22.22, rpm2cpio 4.20.1, bsdtar 3.7.4 | 35: 4 AR, 11 CPIO, 7 DEB, 9 RPM, 4 XAR | the SHA-256 and SHA-512 XARs, which libarchive does not read; the PKGs |
| Fedora 43 container | GNU ar 2.45.1, GNU cpio 2.15, rpm2cpio 6.0.2, bsdtar 3.8.4, xar 1.8dev | 28: 4 AR, 11 CPIO, 9 RPM, 4 XAR | the DEBs (no dpkg-deb); the SHA-256 and SHA-512 XARs, which xar 1.8 does not read as it writes them; the PKGs |
| macOS 27.2.1 | Apple ar and xar, bsdcpio and bsdtar 3.5.3, pkgutil, and dpkg-deb 1.23.12 and rpm2cpio 6.1.0 from Homebrew | 39: 3 AR, 11 CPIO, 7 DEB, 9 RPM, 6 XAR, 3 PKG | `gnu-long.a`: Apple's ar reads no GNU names, and bsdtar 3.5 fails on its name table |

On December 16, 2026 both GNU ar 2.40 (Debian) and 2.47 (Ubuntu)
returned the same two files through `ar p thin.a` as the CLI did with
the approvals above. On macOS, 39 trees matched and Apple's ar skipped
GNU long names and thin libraries. On Ubuntu, 38 trees matched and the
three Apple packages were skipped. The unprivileged Ubuntu comparison
listed the character device `etc/fixture-null` separately with `cpio -itv`
and excluded only that device from GNU cpio's extraction. Both runs
also checked the duplicate-name refusal.

The collision case is `gnu-symbols-duplicate.a`, which holds two members named
`short.txt`. `ar x` writes the second over the first, and ArcForge gives the
second a new name, as documented above. The run extracts with `--names stop`
and checks that this refuses the archive. A GNU-format AR is read by GNU `ar`, or by bsdtar where
the system's `ar` is Apple's. PKG payloads are compared with `pkgutil`
only: `pkgbuild` gives several members
one inode, each with its own data, and GNU cpio and libarchive take them for
hard links and write other bytes (an AppleDouble file's bytes in
`README-hard.txt`). libarchive 3.7 also lists a product package's component
members under joined names such as `component.pkg/Bomcomponent.pkg/Bom`.

## Sources

The readers follow these public descriptions; no source code of the tools
was adapted.

- AR: the System V, GNU and BSD layouts as `ar(5)` of FreeBSD and the GNU
  Binutils manual describe them. For the AIX big archive layout, see the
  [LLVM archive headers](https://github.com/llvm/llvm-project/blob/main/llvm/include/llvm/Object/Archive.h)
  and the [llvm-ar format choices](https://llvm.org/docs/CommandGuide/llvm-ar.html).
- CPIO: `cpio(5)` of libarchive for the four layouts, and the GNU cpio
  manual for the `crc` sum.
- DEB: `deb(5)`, `deb-old(5)`, `deb-control(5)` and `deb-md5sums(5)` of dpkg.
- RPM: the RPM file format and tag descriptions of rpm.org
  (`docs/manual/format.md`, `tags.md` and `format_v6.md`), and the LSB's
  RPM package format chapter for format 3.
- XAR: the XAR file format description of the xar project (`xar.txt`) and
  its table of contents schema.
- [Apple Archive](https://developer.apple.com/documentation/applearchive/),
  the AppleArchive SDK's `AADefs.h`, `aa help`, the [Apple Archive layout](https://theapplewiki.com/wiki/Apple_Archive),
  [LZFSE block definitions](https://github.com/lzfse/lzfse/blob/master/src/lzfse_internal.h)
  and [Apple LZ4](https://developer.apple.com/documentation/compression/compression_lz4).
  The reader uses the pinned [ferrosys-lzfse](https://crates.io/crates/ferrosys-lzfse)
  and [lz4_flex](https://crates.io/crates/lz4_flex) crates. See the
  [dependency notices](../licenses/dependency-source-notices.md).
- PKG: Apple's `pkgbuild(1)`, `productbuild(1)` and `pkgutil(1)`, and the
  distribution XML reference; pbzx from the description of its chunk layout
  in the same project's notes.
