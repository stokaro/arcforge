# Format support

<!-- Generated from crates/core/src/archive/support/records.rs. Do not edit; run `ARCFORGE_UPDATE_FORMAT_DOCS=1 cargo test -p arcforge-core format_support_page` to regenerate. -->

Schema `arcforge.format-support` version 1. The records cover every row of the format matrix in epic #6 ("Complete family coverage", decomposition of 2026-11-28). `afc formats --json` prints the same records with this machine's provider availability, and `doctor --json` summarizes them.

## Statuses

| Status | Meaning |
| --- | --- |
| verified | Shipped. Independent fixtures and named tests pass on every listed target at the recorded source revision. |
| partial | Shipped for the subset the note names. Inputs outside it are refused with a typed error, never guessed. |
| experimental | Shipped behind a provider that lacks complete conformance evidence. Results are checked, but coverage is incomplete. |
| planned | Not shipped. A linked issue owns the work. |
| unsupported | Not offered, by decision or because the format has no such operation. The note says which, and a linked issue owns any future work. |
| unavailable | Supported by a provider that does not work here: this build does not include it, or its codec failed its self-check. Only computed at run time. |

Operations: detect, list, metadata, read_stream, raw_extract, transformed_export, test, create, rewrite, repair. Features: content_encryption, header_encryption, solid_streams, volumes, comments, metadata_preservation.

## Levels of the app for the Mac

The [levels](levels.md) of ArcForge for the Mac open these formats, each also those of the levels before it. `afc`, the libraries, and ArcForge for Windows and Linux open all of them. A TAR is free as it is, in gzip and in XZ, and in another compressed stream it needs ArcForge Pro. So do partition tables and file systems inside a DMG or an ISO, which need ArcForge Ultimate anywhere else.

| Level | Formats |
| --- | --- |
| ArcForge | ZIP, ZIP64, ZIP (recovered entries), TAR (USTAR), TAR (PAX), TAR (GNU) |
| ArcForge Pro | 7z, gzip stream, zlib stream, bzip2 stream, XZ stream, LZMA (.lzma) stream, Zstandard stream, Brotli stream, LZIP stream, LZ4 stream, lzop file, Unix compress (.Z) stream, SZDD file, Raw Deflate stream, Raw LZMA2 stream, RAR, AR, CPIO, Apple Archive, XAR, DEB, RPM, PKG, Microsoft Cabinet, Windows image, LHA archive, ARJ, Compiled HTML Help, ISO 9660 image, UDF image, El Torito boot images, Earlier disc sessions, DMG (UDIF), BinHex, MacBinary, AppleSingle, AppleDouble, StuffIt archive, ACE, ARC |
| ArcForge Ultimate | Windows program resources, ELF, Mach-O, COFF and TE sections, Windows Installer database or merge module, NSIS installer, Inno Setup installer, InstallShield Cabinet, InstallShield 3, InstallShield installer, Wise installer, CreateInstall installer, install4j installer, CUE sheet, Nero image, Alcohol 120% image, ISZ image, Raw CD sectors, MBR partition table, GUID partition table, Apple partition map, Raw disk image, VirtualBox disk image, Virtual hard disk, Hyper-V disk image, VMware disk image, QCOW disk image, QCOW2 disk image, FAT volume, NTFS volume, ext2 volume, ext3 volume, ext4 volume, XFS volume, Btrfs volume, Btrfs subvolumes, HFS volume, HFS+ volume, HFSX volume, APFS container, APFS snapshots, LVM physical volume, CramFS volume, SquashFS volume, exFAT volume, Intel HEX records, UEFI firmware files, OLE compound storage, Email message, MHTML web archive, Mailbox, Outlook PST, Outlook PST (ANSI), Outlook OST, Outlook OST (2013), The Bat! message base, TNEF winmail.dat, PDF contents, Egosoft X catalog, Egosoft packed file, FreeSpace VP, Homeworld BIG, Relic SGA, Valve VPK, PAK and WAD of Quake and Doom, Quake and Source maps, MPQ archive, Ren'Py archive, RPG Maker archive, Godot PCK, Unity bundle, Zanzarah PAK, ASAR |

## Providers

| Provider | Version | Route | Distribution | Dependencies | Targets | Entry point |
| --- | --- | --- | --- | --- | --- | --- |
| `zip-rs` | 9.10.1 | native Rust | bundled | `arcforge-zip 9.10.1+arcforge` (aes-crypto, deflate-flate2-zlib-rs, deflate-miniz-oxide), `flate2 1.1.11` (zlib-rs, runtime_detection), `zlib-rs 0.6.9`, `miniz_oxide 0.9.1` (with-alloc), `crc32fast 1.5.6`, `deflate64 0.1.10`, `bzip2 0.6.1` (default), `libbz2-rs-sys 0.2.7`, `arcforge-lzma-rust2 0.27.1+arcforge` (std, xz), `ruzstd 0.9.1` (std, hash), `ppmd-rust 1.5.0`, `aes 0.9.4`, `hmac 0.13.0`, `sha1 0.11.0`, `pbkdf2 0.13.0`, `getrandom 0.4.3` (std) | all six release targets | registered: opening a file whose first bytes are a ZIP signature |
| `zip-scan` | 0.4.0-dev | native Rust | bundled | `flate2 1.1.11` (zlib-rs, runtime_detection), `zlib-rs 0.6.9` | all six release targets | explicit: Scan for Entries on a ZIP whose directory is missing or damaged |
| `stream-rs` | 0.4.0-dev | native Rust | bundled | `flate2 1.1.11` (zlib-rs, runtime_detection), `zlib-rs 0.6.9`, `miniz_oxide 0.9.1` (with-alloc), `crc32fast 1.5.6`, `bzip2 0.6.1` (default), `libbz2-rs-sys 0.2.7`, `arcforge-lzma-rust2 0.27.1+arcforge` (std, encoder, lzip, xz), `ruzstd 0.9.1` (std, hash), `zstd-codec 0.10.2` (std), `lz4_flex 0.14.2` (std, safe-encode, safe-decode, checked-decode), `twox-hash 2.1.5` (xxhash32), `brotli 9.1.3` (std), `brotli-decompressor 6.4.1` | all six release targets | registered: a stream signature, a .br, .zz or .lzma name when no signature matches, or explicit selection of raw Deflate or raw LZMA2 |
| `tar-rs` | 0.4.0-dev | native Rust | bundled | `flate2 1.1.11` (zlib-rs, runtime_detection), `zlib-rs 0.6.9`, `miniz_oxide 0.9.1` (with-alloc), `crc32fast 1.5.6`, `bzip2 0.6.1` (default), `libbz2-rs-sys 0.2.7`, `arcforge-lzma-rust2 0.27.1+arcforge` (std, encoder, lzip, xz), `ruzstd 0.9.1` (std, hash), `zstd-codec 0.10.2` (std), `lz4_flex 0.14.2` (std, safe-encode, safe-decode, checked-decode), `twox-hash 2.1.5` (xxhash32), `brotli 9.1.3` (std), `brotli-decompressor 6.4.1` | all six release targets | registered: opening a file whose first 512 bytes are a TAR header with a valid checksum, or a compressed stream whose first 512 decoded bytes are |
| `container-rs` | 0.4.0-dev | native Rust | bundled | `ferrosys-lzfse 0.9.0`, `lz4_flex 0.14.2` (std, safe-encode, safe-decode, checked-decode), `quick-xml 0.41.0`, `md-5 0.11.0`, `sha1 0.11.0`, `sha2 0.10.9`, `sha3 0.10.8` | all six release targets | registered: opening a file that starts with an ar, Apple Archive or XAR signature or a valid CPIO header, or a compressed stream whose decoded start is a CPIO header |
| `package-rs` | 0.4.0-dev | native Rust | bundled | `ferrosys-lzfse 0.9.0`, `lz4_flex 0.14.2` (std, safe-encode, safe-decode, checked-decode), `quick-xml 0.41.0`, `md-5 0.11.0`, `sha1 0.11.0`, `sha2 0.10.9`, `sha3 0.10.8` | all six release targets | registered: opening a file that starts with the RPM signature or an old DEB's version line, an ar archive whose first member is debian-binary, or a XAR whose table of contents names PackageInfo or Distribution |
| `cab-rs` | 0.4.0-dev | native Rust | bundled | `flate2 1.1.11` (zlib-rs, runtime_detection), `zlib-rs 0.6.9`, `lzxd 0.2.7` | all six release targets | registered: opening a file that starts with MSCF and four zero bytes |
| `wim-rs` | 0.4.0-dev | native Rust | bundled | `sha1 0.11.0`, `quick-xml 0.41.0` | all six release targets | registered: opening a file whose first bytes are the MSWIM signature |
| `disk-images-rs` | 0.4.0-dev | native Rust | bundled | `aes 0.9.4`, `cbc 0.2.1`, `des 0.9.0`, `sha1 0.11.0`, `crc32fast 1.5.6`, `flate2 1.1.11` (zlib-rs, runtime_detection), `bzip2 0.6.1` (default), `arcforge-lzma-rust2 0.27.1+arcforge` (std, xz), `lz4_flex 0.14.2` (std, safe-decode, checked-decode), `zstd-codec 0.10.2` (std), `ferrosys-lzfse 0.9.0`, `encoding_rs 0.8.44` | all six release targets | registered: checked disk signatures and an explicit raw disk view |
| `object-views-rs` | 0.4.0-dev | native Rust | bundled | `arcforge-lzma-rust2 0.27.1+arcforge` (std, xz), `flate2 1.1.11` (zlib-rs, runtime_detection), `aes 0.9.4`, `cbc 0.2.1`, `md-5 0.11.0`, `sha2 0.10.9` | all six release targets | registered: object headers, game resource directories, Intel HEX lines and UEFI file or volume headers, or explicit PDF contents |
| `mail-rs` | 0.4.0-dev | native Rust | bundled | `crc32fast 1.5.6`, `encoding_rs 0.8.44`, `jiff 1.0.3` | all six release targets | registered: a mail header block, a mailbox From line, the signature of a TNEF stream or a message base of The Bat!, or a .eml, .mht, .mbox or .tbb name |
| `mac-files-rs` | 0.4.0-dev | native Rust | bundled | `jiff 1.0.3` | all six release targets | registered: the BinHex line, the AppleSingle or AppleDouble signature, a MacBinary header, or a .hqx name |
| `stuffit-rs` | 0.4.0-dev | native Rust | bundled | `flate2 1.1.11` (zlib-rs, runtime_detection), `crc32fast 1.5.6`, `jiff 1.0.3` | all six release targets | registered: the signatures of StuffIt 1.5 to 4.5 and of StuffIt 5 to 7 at the start of the supplied file or archive entry |
| `compound-rs` | 0.4.0-dev | native Rust | bundled | none | all six release targets | registered: the eight-byte compound file signature and a checked sector layout |
| `rars` | 0.13.7+arcforge | native Rust | bundled | `arcforge-rars 0.13.7+arcforge` (default), `crc32fast 1.5.6`, `blake2s_simd 1.0.5`, `aes 0.9.4`, `hmac 0.13.0`, `sha1 0.11.0`, `sha2 0.11.3`, `chardetng 1.0.0`, `encoding_rs 0.8.44`, `rayon 1.12.0` | all six release targets | registered: opening a file whose first bytes are a RAR signature, or a program with a RAR archive in its first 8 MiB that no other provider claims |
| `sevenz-rust2` | 0.30.0 | native Rust | bundled | `sevenz-rust2 0.30.0` (compress, aes256), `lzma-rust2 0.27.0` (std, optimization), `arcforge-lzma-rust2 0.27.1+arcforge` (std, encoder, lzip, xz), `flate2 1.1.11` (zlib-rs, runtime_detection), `bzip2 0.6.1` (default), `deflate64 0.1.10`, `ppmd-rust 1.5.0`, `ruzstd 0.9.1` (std, hash), `brotli 9.1.3` (std), `crc32fast 1.5.6` | all six release targets | registered: opening a file whose first bytes are the 7z signature |
| `lha-rs` | 0.4.0-dev | native Rust | bundled | `delharc 0.8.0` (std, no-unsafe-assertions, lh1, lhx, lz, pm, extend) | all six release targets | registered: LHA, LArc and PMarc member headers at the start of the supplied file or archive entry |
| `arj-rs` | 0.4.0-dev | native Rust | bundled | `crc32fast 1.5.6` | all six release targets | registered: an ARJ main header with the right size and CRC-32 at the start of the supplied file or archive entry |
| `chm-rs` | 0.4.0-dev | native Rust | bundled | `lzxd 0.2.7` | all six release targets | registered: the ITSF signature and a version number at the start of the supplied file or archive entry |
| `installshield-rs` | 0.4.0-dev | native Rust | bundled | `flate2 1.1.11` (zlib-rs, runtime_detection), `md-5 0.11.0` | all six release targets | registered: the signature of an InstallShield cabinet or of an InstallShield 3 archive at the start of the supplied file or archive entry |
| `installers-rs` | 0.4.0-dev | native Rust | bundled | `flate2 1.1.11` (zlib-rs, runtime_detection), `arcforge-lzma-rust2 0.27.1+arcforge` (std, xz), `crc32fast 1.5.6` | all six release targets | registered: the header of an install4j, Wise or CreateInstall installer after a Windows program, or the lengths that an install4j shell script states |
| `game-archives-rs` | 0.4.0-dev | native Rust | bundled | `flate2 1.1.11` (zlib-rs, runtime_detection), `zlib-rs 0.6.9`, `lzma-rust2 0.27.0` (std, optimization), `md-5 0.11.0`, `crc32fast 1.5.6` | all six release targets | registered: the signature of a Valve VPK, a Source map, a FreeSpace VP, a Homeworld BIG, a Relic SGA or a packed file of an X game at the start of the supplied file or archive entry, or the whole index of a Quake map, a Zanzarah PAK or a catalog of an X game |
| `engines-rs` | 0.4.0-dev | native Rust | bundled | `crc32fast 1.5.6`, `md-5 0.11.0`, `flate2 1.1.11` (zlib-rs, runtime_detection), `bzip2 0.6.1` (default), `lz4_flex 0.14.2` (std, safe-encode, safe-decode, checked-decode), `arcforge-lzma-rust2 0.27.1+arcforge` (std, xz), `ruzstd 0.9.1` (std, hash) | all six release targets | registered: the signature of a game archive at the start of the supplied file or archive entry, or of a Godot PCK at the end of a program |
| `asar-rs` | 0.4.0-dev | native Rust | bundled | `serde_json 1.0.157` (default), `sha2 0.10.9` | all six release targets | registered: the four lengths and the start of the JSON list at the start of the supplied file or archive entry |
| `outlook-rs` | 0.4.0-dev | native Rust | bundled | `crc32fast 1.5.6`, `encoding_rs 0.8.44`, `flate2 1.1.11` (zlib-rs, runtime_detection), `jiff 1.0.3` | all six release targets | registered: the signature of an Outlook file at the start of the supplied file or archive entry |
| `arc-rs` | 0.4.0-dev | native Rust | bundled | `delharc 0.8.0` (std, no-unsafe-assertions, lh1, lhx, lz, pm, extend) | all six release targets | registered: an ARC header at the start of the supplied file or archive entry, and the start of another one where its file ends; or the first header alone in a file named .arc, .ark or .pak |
| `ace-rs` | 0.4.0-dev | native Rust | bundled | `crc32fast 1.5.6` | all six release targets | registered: an ACE main header at the start of the supplied file or archive entry, or after the program of a self-extracting archive |

## Shipped formats

### ZIP (`zip`)

Epic #6 row: ZIP/ZIP64 Stored/Deflate/basic edits; Extended ZIP codecs/AES-256 read-create-rewrite/legacy encrypted input/comments; ZIP aliases JAR/WAR/EAR/EPUB/APK/OOXML/CBZ, CBR/CB7/CBT. Provider: `zip-rs`. Also: z01, jar, war, ear, epub, apk, aab, xapk, apks, apkm, ipa, docx, xlsx, pptx, cbz. A JAR, WAR, EAR, EPUB, APK, Office Open XML or CBZ file is read and saved as the ZIP it is. ArcForge does not check that the package is valid or its signature genuine; it refuses a change that would break a signature and keeps the `mimetype` entry of an EPUB or OpenDocument file first and stored. A script, a Chrome extension header or a JMOD header in front of a ZIP, and zeros or other bytes behind it, are counted in Info, and such a file is read only.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | verified | 2 fixture(s), 7 test(s), 3 case(s), 6 target(s) at `44bee5a6a688` |  |
| list | verified | 2 fixture(s), 7 test(s), 3 case(s), 6 target(s) at `44bee5a6a688` |  |
| metadata | verified | 2 fixture(s), 7 test(s), 3 case(s), 6 target(s) at `44bee5a6a688` |  |
| read_stream | verified | 2 fixture(s), 7 test(s), 3 case(s), 6 target(s) at `44bee5a6a688` |  |
| raw_extract | verified | 2 fixture(s), 7 test(s), 3 case(s), 6 target(s) at `44bee5a6a688` |  |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | verified | 2 fixture(s), 7 test(s), 3 case(s), 6 target(s) at `44bee5a6a688` |  |
| create | verified | 2 fixture(s), 7 test(s), 3 case(s), 6 target(s) at `44bee5a6a688` |  |
| rewrite | partial |  | Save keeps every entry's data as it is, in any method this build reads, and needs the password of encrypted ones; a symbolic link keeps its target, renamed, moved or copied too. It refuses an archive that keeps an entry it cannot read, a special entry, a folder with data, or general-purpose flags other than encryption, UTF-8 names and Deflate options. A change that would break a digital signature is refused while the signature's files stay in the package (JAR, APK, Office Open XML, OpenDocument, EPUB, NuGet, MSIX); an APK with a signing block is read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | partial |  | Files encrypted with WinZip AES (AE-1 and AE-2 with 128, 192 and 256 bits) or the old, weak ZipCrypto are previewed, tested, hashed and extracted with the password given once for the session; a file counts as verified only after its authentication code or CRC-32 matched. A missing password, a wrong one, encryption ArcForge does not read and damage are four outcomes. New archives, files added to an encrypted archive and a changed password use AES-256 (AE-2) with a random salt for each file; ZipCrypto is never written. A save copies unchanged encrypted files byte for byte after it checked the password with each, and an archive whose files have different passwords is saved only without the files the given one does not open. PKWARE's strong encryption is listed and refused. |
| header_encryption | unsupported |  | Only PKWARE's strong encryption hides names, and an archive that uses it is refused. The names, sizes and times in any other encrypted ZIP are readable without the password. |
| solid_streams | unsupported |  | ZIP compresses every entry on its own. |
| volumes | verified |  | A split ZIP, name.z01, name.z02, … name.zip, as Info-ZIP's `zip -s` and zip4j write it, opens from any of its files (#491), ZIP64 sets and a central directory that runs from one file into the next included. The other files are found by name in the opened file's folder, in other capitals too, or chosen with Choose File… in the alert or `--sidecar NAME=PATH`; a missing file exits 17 and a refused one 18. The files are read where they are, as one archive, and never copied. Before an entry is listed, the end records must say how many files the set has, the directory must end where they say, and every local header must be where the directory places it; a file that is missing, out of order, a copy of another or cut short is named, and one replaced or changed during the open or an operation fails it as a changed file, at the latest at the operation's end or through the entry's CRC. Entries preview, test and extract; Info lists the files and their total size. A split ZIP is read only: editing and Save As are turned off. New Archive and `create --volume-size` write one, or with `--volume-kind numbered` a ZIP cut into name.zip.001 and on (#1125). Two files of one length that hold only the middle of one entry's data are not told apart when swapped: the entry's CRC-32 finds them when it is tested or extracted. A split ZIP's file inside another archive, or named otherwise than its set names it, is refused as a split ZIP (exit code 7), and its files joined end to end ask for the set's files by the joined file's name. A ZIP64 archive whose locator counts 0 or 1 disks is one file, and two ZIPs end to end, damaged disk fields and entry counts that disagree are refused as damaged with Scan for Entries offered, never taken for a split ZIP. A byte split of a ZIP (name.zip.001, …) is not a ZIP layout: the shared split reader opens it from any part as the joined ZIP (#84). |
| comments | verified |  | Archive comments are read, edited and written; entry comments are kept on rewrite. |
| metadata_preservation | partial |  | The metadata policies in docs/zip-browser.md list what create, rewrite and extraction keep, convert or drop. AppleDouble files beside their items or under __MACOSX follow the macOS metadata choice of docs/apple-double.md. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | verified | verified |  |  |
| deflate | verified | verified |  |  |
| deflate64 | partial | unsupported |  | Method 9, which Windows Explorer writes for files past 2 GiB. Read only. |
| bzip2 | partial | partial |  | Method 12, levels 1 to 9. `create --compression bzip2` and the Rust library write it, and the app does not offer it: few programs besides 7-Zip, Info-ZIP and Python read it (#1121). |
| lzma | partial | partial |  | Method 14, levels 1 to 9, read with the memory its dictionary needs. `create --compression lzma` and the Rust library write it, and the app does not offer it: few programs besides 7-Zip and Python read it (#1121). |
| zstd | partial | unsupported |  | Method 93. Read only, with the memory its window needs. |
| xz | partial | unsupported |  | Method 95. Read only, with the memory its dictionary needs. |
| ppmd | partial | unsupported |  | Method 98, PPMd version I, revision 1. Read only, with the memory the entry's model asks for, up to 256 MiB. |

Evidence `zip`: fixtures `tests/fixtures/python-zipfile.hex`, `tests/fixtures/python-zip64.hex`; tests `apps/arcforge-cli/tests/archive.rs::independent_python_zip_lists_inspects_and_previews_without_changing_source`, `apps/arcforge-cli/tests/archive.rs::test_reads_every_entry_and_goes_on_past_a_damaged_one`, `apps/arcforge-cli/tests/archive.rs::hash_streams_entry_bytes_and_checks_the_expected_sha256`, `apps/arcforge-cli/tests/archive.rs::info_and_commands_use_zip64_capabilities_from_the_opened_bytes`, `apps/arcforge-cli/tests/archive.rs::delete_writes_a_new_archive_without_changing_the_original`, `crates/core/src/archive/extraction_tests.rs::independent_deflate_fixture_extracts_both_complete_files`, `crates/core/src/archive/provider_tests/creation.rs::creates_a_verified_archive_with_an_empty_folder_and_preserved_input`; conformance cases `zip/cpython-zipfile/`, `zip64/cpython-zip64/`, `zip/manifest-inputs/create`; targets aarch64-apple-darwin, aarch64-pc-windows-msvc, aarch64-unknown-linux-gnu, x86_64-apple-darwin (under Rosetta 2), x86_64-pc-windows-msvc, x86_64-unknown-linux-gnu; source `44bee5a6a688c519edcc4e6f2077e2060160fd6c`.

Evidence `zip-encryption`: fixtures `tests/fixtures/zip-method-corpus.hex`; tests `crates/core/src/archive/provider_tests/methods.rs::every_aes_key_length_reads`, `crates/core/src/archive/provider_tests/methods.rs::both_versions_of_winzip_aes_read`, `crates/core/src/archive/provider_tests/methods.rs::a_password_is_its_utf8_bytes`, `crates/core/src/archive/provider_tests/methods.rs::info_zip_encryption_reads_with_descriptors`, `crates/core/src/archive/provider_tests/methods.rs::an_encrypted_entry_without_a_password_asks_for_it`, `crates/core/src/archive/provider_tests/methods.rs::a_wrong_aes_password_is_refused_by_the_verifier`, `crates/core/src/archive/provider_tests/methods.rs::a_wrong_zipcrypto_password_never_gives_data`, `crates/core/src/archive/provider_tests/methods.rs::a_changed_aes_entry_is_damage_and_is_never_verified`, `crates/core/src/archive/provider_tests/methods.rs::unknown_encryption_is_its_own_outcome`, `crates/core/src/archive/provider_tests/encrypted_creation.rs::a_new_zip_encrypts_every_file_with_aes_256`, `crates/core/src/archive/provider_tests/encrypted_edits.rs::edits_keep_encrypted_files_as_they_are_and_encrypt_new_ones`, `crates/core/src/archive/provider_tests/encrypted_edits.rs::a_new_password_encrypts_every_file`, `crates/core/src/archive/provider_tests/encrypted_edits.rs::removing_the_password_writes_plain_files`, `crates/core/src/archive/provider_tests/encrypted_edits.rs::a_password_change_that_fails_leaves_the_original`, `apps/arcforge-cli/tests/archive/zip_passwords.rs::the_four_ways_an_encrypted_zip_fails_stay_apart`, `apps/arcforge-cli/tests/archive/zip_passwords.rs::a_zip_is_created_changed_and_unlocked_with_passwords_from_standard_input`; conformance cases `zip/7zip-26.06-aes256/`, `zip/7zip-26.06-zipcrypto/`, `zip/manifest-inputs-aes256/create`; targets aarch64-apple-darwin, aarch64-pc-windows-msvc, aarch64-unknown-linux-gnu, x86_64-apple-darwin (under Rosetta 2), x86_64-pc-windows-msvc, x86_64-unknown-linux-gnu; source `44bee5a6a688c519edcc4e6f2077e2060160fd6c`.

Evidence `split-zip`: fixtures `tests/fixtures/split-zip-sets.hex`; tests `crates/core/src/archive/provider_tests/split_zip.rs::info_zip_and_zip4j_sets_open_from_any_file_and_list_what_7_zip_lists`, `crates/core/src/archive/provider_tests/split_zip.rs::preview_test_and_extract_read_entries_across_the_files_of_a_set`, `crates/core/src/archive/provider_tests/split_zip.rs::the_open_charges_every_file_of_the_set_to_its_budget`, `crates/core/src/archive/provider_tests/split_zip.rs::a_missing_file_is_named_and_a_chosen_one_takes_its_place`, `crates/core/src/archive/provider_tests/split_zip.rs::a_wrong_file_chosen_for_a_part_is_refused_as_the_choice`, `crates/core/src/archive/provider_tests/split_zip.rs::swapped_repeated_and_cut_files_are_named`, `crates/core/src/archive/provider_tests/split_zip.rs::a_file_replaced_during_the_open_or_a_read_fails_with_source_changed`, `crates/core/src/archive/source/split_zip.rs::disks_near_two_to_the_64_bytes_map_or_are_refused`, `apps/arcforge-cli/tests/archive/layouts.rs::a_split_zip_lists_tests_and_extracts_from_any_of_its_files`, `apps/arcforge-cli/tests/archive/layouts.rs::a_split_zip_names_a_missing_given_or_swapped_file`; conformance cases none; targets aarch64-apple-darwin, aarch64-pc-windows-msvc, aarch64-unknown-linux-gnu, x86_64-apple-darwin (under Rosetta 2), x86_64-pc-windows-msvc, x86_64-unknown-linux-gnu; source `44bee5a6a688c519edcc4e6f2077e2060160fd6c`.

Evidence `zip-comments`: fixtures `tests/fixtures/python-zipfile.hex`; tests `crates/core/src/archive/provider_tests/archive_comment.rs::an_edited_comment_is_written_as_utf8_and_every_record_keeps_its_bytes`, `crates/core/src/archive/provider_tests/archive_comment.rs::an_empty_comment_removes_it`; conformance cases none; targets aarch64-apple-darwin, aarch64-pc-windows-msvc, aarch64-unknown-linux-gnu, x86_64-apple-darwin (under Rosetta 2), x86_64-pc-windows-msvc, x86_64-unknown-linux-gnu; source `44bee5a6a688c519edcc4e6f2077e2060160fd6c`.

Evidence `zip-methods`: fixtures `tests/fixtures/zip-method-corpus.hex`; tests `crates/core/src/archive/provider_tests/methods.rs::every_method_of_7_zip_reads_plain_and_under_both_ciphers`, `crates/core/src/archive/provider_tests/methods.rs::zstandard_and_the_methods_of_cpython_and_libarchive_read`, `crates/core/src/archive/provider_tests/methods.rs::damaged_data_of_every_plain_method_is_refused`, `crates/core/src/archive/provider_tests/methods.rs::a_decoder_that_needs_more_memory_than_allowed_says_how_much`, `crates/core/src/archive/provider_tests/methods.rs::an_unknown_method_names_the_methods_that_read`, `apps/arcforge-cli/tests/archive/zip_passwords.rs::archives_of_other_programs_are_tested_hashed_and_extracted`; conformance cases `zip/7zip-26.06-methods/`; targets aarch64-apple-darwin, aarch64-pc-windows-msvc, aarch64-unknown-linux-gnu, x86_64-apple-darwin (under Rosetta 2), x86_64-pc-windows-msvc, x86_64-unknown-linux-gnu; source `44bee5a6a688c519edcc4e6f2077e2060160fd6c`.

### ZIP64 (`zip64`)

Epic #6 row: ZIP/ZIP64 Stored/Deflate/basic edits. Provider: `zip-rs`. The variant an opened ZIP gets when any record or the footer uses ZIP64 fields.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | verified | 2 fixture(s), 7 test(s), 3 case(s), 6 target(s) at `44bee5a6a688` |  |
| list | verified | 2 fixture(s), 7 test(s), 3 case(s), 6 target(s) at `44bee5a6a688` |  |
| metadata | verified | 2 fixture(s), 7 test(s), 3 case(s), 6 target(s) at `44bee5a6a688` |  |
| read_stream | verified | 2 fixture(s), 7 test(s), 3 case(s), 6 target(s) at `44bee5a6a688` |  |
| raw_extract | verified | 2 fixture(s), 7 test(s), 3 case(s), 6 target(s) at `44bee5a6a688` |  |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | verified | 2 fixture(s), 7 test(s), 3 case(s), 6 target(s) at `44bee5a6a688` |  |
| create | partial |  | ZIP64 records are written when sizes, offsets or counts need them. Writes past 4 GiB are verified on some targets only; see docs/zip64-verification.md. Symbolic links are stored as links, as Info-ZIP's zip -y stores them, and never followed (docs/zip-browser.md#links-in-created-archives). |
| rewrite | partial |  | Turned off for an archive with a ZIP64 extensible data sector, with the same entry limits as ZIP. Writes past 4 GiB are verified on some targets only; see docs/zip64-verification.md. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | partial |  | Files encrypted with WinZip AES (AE-1 and AE-2 with 128, 192 and 256 bits) or the old, weak ZipCrypto are previewed, tested, hashed and extracted with the password given once for the session; a file counts as verified only after its authentication code or CRC-32 matched. A missing password, a wrong one, encryption ArcForge does not read and damage are four outcomes. New archives, files added to an encrypted archive and a changed password use AES-256 (AE-2) with a random salt for each file; ZipCrypto is never written. A save copies unchanged encrypted files byte for byte after it checked the password with each, and an archive whose files have different passwords is saved only without the files the given one does not open. PKWARE's strong encryption is listed and refused. |
| header_encryption | unsupported |  | Only PKWARE's strong encryption hides names, and an archive that uses it is refused. The names, sizes and times in any other encrypted ZIP are readable without the password. |
| solid_streams | unsupported |  | ZIP compresses every entry on its own. |
| volumes | verified |  | A split ZIP, name.z01, name.z02, … name.zip, as Info-ZIP's `zip -s` and zip4j write it, opens from any of its files (#491), ZIP64 sets and a central directory that runs from one file into the next included. The other files are found by name in the opened file's folder, in other capitals too, or chosen with Choose File… in the alert or `--sidecar NAME=PATH`; a missing file exits 17 and a refused one 18. The files are read where they are, as one archive, and never copied. Before an entry is listed, the end records must say how many files the set has, the directory must end where they say, and every local header must be where the directory places it; a file that is missing, out of order, a copy of another or cut short is named, and one replaced or changed during the open or an operation fails it as a changed file, at the latest at the operation's end or through the entry's CRC. Entries preview, test and extract; Info lists the files and their total size. A split ZIP is read only: editing and Save As are turned off. New Archive and `create --volume-size` write one, or with `--volume-kind numbered` a ZIP cut into name.zip.001 and on (#1125). Two files of one length that hold only the middle of one entry's data are not told apart when swapped: the entry's CRC-32 finds them when it is tested or extracted. A split ZIP's file inside another archive, or named otherwise than its set names it, is refused as a split ZIP (exit code 7), and its files joined end to end ask for the set's files by the joined file's name. A ZIP64 archive whose locator counts 0 or 1 disks is one file, and two ZIPs end to end, damaged disk fields and entry counts that disagree are refused as damaged with Scan for Entries offered, never taken for a split ZIP. A byte split of a ZIP (name.zip.001, …) is not a ZIP layout: the shared split reader opens it from any part as the joined ZIP (#84). |
| comments | verified |  | Archive comments are read, edited and written; entry comments are kept on rewrite. |
| metadata_preservation | partial |  | The metadata policies in docs/zip-browser.md list what create, rewrite and extraction keep, convert or drop. AppleDouble files beside their items or under __MACOSX follow the macOS metadata choice of docs/apple-double.md. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | verified | verified |  |  |
| deflate | verified | verified |  |  |
| deflate64 | partial | unsupported |  | Method 9, which Windows Explorer writes for files past 2 GiB. Read only. |
| bzip2 | partial | partial |  | Method 12, levels 1 to 9. `create --compression bzip2` and the Rust library write it, and the app does not offer it: few programs besides 7-Zip, Info-ZIP and Python read it (#1121). |
| lzma | partial | partial |  | Method 14, levels 1 to 9, read with the memory its dictionary needs. `create --compression lzma` and the Rust library write it, and the app does not offer it: few programs besides 7-Zip and Python read it (#1121). |
| zstd | partial | unsupported |  | Method 93. Read only, with the memory its window needs. |
| xz | partial | unsupported |  | Method 95. Read only, with the memory its dictionary needs. |
| ppmd | partial | unsupported |  | Method 98, PPMd version I, revision 1. Read only, with the memory the entry's model asks for, up to 256 MiB. |

Evidence `zip`: fixtures `tests/fixtures/python-zipfile.hex`, `tests/fixtures/python-zip64.hex`; tests `apps/arcforge-cli/tests/archive.rs::independent_python_zip_lists_inspects_and_previews_without_changing_source`, `apps/arcforge-cli/tests/archive.rs::test_reads_every_entry_and_goes_on_past_a_damaged_one`, `apps/arcforge-cli/tests/archive.rs::hash_streams_entry_bytes_and_checks_the_expected_sha256`, `apps/arcforge-cli/tests/archive.rs::info_and_commands_use_zip64_capabilities_from_the_opened_bytes`, `apps/arcforge-cli/tests/archive.rs::delete_writes_a_new_archive_without_changing_the_original`, `crates/core/src/archive/extraction_tests.rs::independent_deflate_fixture_extracts_both_complete_files`, `crates/core/src/archive/provider_tests/creation.rs::creates_a_verified_archive_with_an_empty_folder_and_preserved_input`; conformance cases `zip/cpython-zipfile/`, `zip64/cpython-zip64/`, `zip/manifest-inputs/create`; targets aarch64-apple-darwin, aarch64-pc-windows-msvc, aarch64-unknown-linux-gnu, x86_64-apple-darwin (under Rosetta 2), x86_64-pc-windows-msvc, x86_64-unknown-linux-gnu; source `44bee5a6a688c519edcc4e6f2077e2060160fd6c`.

Evidence `zip-encryption`: fixtures `tests/fixtures/zip-method-corpus.hex`; tests `crates/core/src/archive/provider_tests/methods.rs::every_aes_key_length_reads`, `crates/core/src/archive/provider_tests/methods.rs::both_versions_of_winzip_aes_read`, `crates/core/src/archive/provider_tests/methods.rs::a_password_is_its_utf8_bytes`, `crates/core/src/archive/provider_tests/methods.rs::info_zip_encryption_reads_with_descriptors`, `crates/core/src/archive/provider_tests/methods.rs::an_encrypted_entry_without_a_password_asks_for_it`, `crates/core/src/archive/provider_tests/methods.rs::a_wrong_aes_password_is_refused_by_the_verifier`, `crates/core/src/archive/provider_tests/methods.rs::a_wrong_zipcrypto_password_never_gives_data`, `crates/core/src/archive/provider_tests/methods.rs::a_changed_aes_entry_is_damage_and_is_never_verified`, `crates/core/src/archive/provider_tests/methods.rs::unknown_encryption_is_its_own_outcome`, `crates/core/src/archive/provider_tests/encrypted_creation.rs::a_new_zip_encrypts_every_file_with_aes_256`, `crates/core/src/archive/provider_tests/encrypted_edits.rs::edits_keep_encrypted_files_as_they_are_and_encrypt_new_ones`, `crates/core/src/archive/provider_tests/encrypted_edits.rs::a_new_password_encrypts_every_file`, `crates/core/src/archive/provider_tests/encrypted_edits.rs::removing_the_password_writes_plain_files`, `crates/core/src/archive/provider_tests/encrypted_edits.rs::a_password_change_that_fails_leaves_the_original`, `apps/arcforge-cli/tests/archive/zip_passwords.rs::the_four_ways_an_encrypted_zip_fails_stay_apart`, `apps/arcforge-cli/tests/archive/zip_passwords.rs::a_zip_is_created_changed_and_unlocked_with_passwords_from_standard_input`; conformance cases `zip/7zip-26.06-aes256/`, `zip/7zip-26.06-zipcrypto/`, `zip/manifest-inputs-aes256/create`; targets aarch64-apple-darwin, aarch64-pc-windows-msvc, aarch64-unknown-linux-gnu, x86_64-apple-darwin (under Rosetta 2), x86_64-pc-windows-msvc, x86_64-unknown-linux-gnu; source `44bee5a6a688c519edcc4e6f2077e2060160fd6c`.

Evidence `split-zip`: fixtures `tests/fixtures/split-zip-sets.hex`; tests `crates/core/src/archive/provider_tests/split_zip.rs::info_zip_and_zip4j_sets_open_from_any_file_and_list_what_7_zip_lists`, `crates/core/src/archive/provider_tests/split_zip.rs::preview_test_and_extract_read_entries_across_the_files_of_a_set`, `crates/core/src/archive/provider_tests/split_zip.rs::the_open_charges_every_file_of_the_set_to_its_budget`, `crates/core/src/archive/provider_tests/split_zip.rs::a_missing_file_is_named_and_a_chosen_one_takes_its_place`, `crates/core/src/archive/provider_tests/split_zip.rs::a_wrong_file_chosen_for_a_part_is_refused_as_the_choice`, `crates/core/src/archive/provider_tests/split_zip.rs::swapped_repeated_and_cut_files_are_named`, `crates/core/src/archive/provider_tests/split_zip.rs::a_file_replaced_during_the_open_or_a_read_fails_with_source_changed`, `crates/core/src/archive/source/split_zip.rs::disks_near_two_to_the_64_bytes_map_or_are_refused`, `apps/arcforge-cli/tests/archive/layouts.rs::a_split_zip_lists_tests_and_extracts_from_any_of_its_files`, `apps/arcforge-cli/tests/archive/layouts.rs::a_split_zip_names_a_missing_given_or_swapped_file`; conformance cases none; targets aarch64-apple-darwin, aarch64-pc-windows-msvc, aarch64-unknown-linux-gnu, x86_64-apple-darwin (under Rosetta 2), x86_64-pc-windows-msvc, x86_64-unknown-linux-gnu; source `44bee5a6a688c519edcc4e6f2077e2060160fd6c`.

Evidence `zip-comments`: fixtures `tests/fixtures/python-zipfile.hex`; tests `crates/core/src/archive/provider_tests/archive_comment.rs::an_edited_comment_is_written_as_utf8_and_every_record_keeps_its_bytes`, `crates/core/src/archive/provider_tests/archive_comment.rs::an_empty_comment_removes_it`; conformance cases none; targets aarch64-apple-darwin, aarch64-pc-windows-msvc, aarch64-unknown-linux-gnu, x86_64-apple-darwin (under Rosetta 2), x86_64-pc-windows-msvc, x86_64-unknown-linux-gnu; source `44bee5a6a688c519edcc4e6f2077e2060160fd6c`.

Evidence `zip-methods`: fixtures `tests/fixtures/zip-method-corpus.hex`; tests `crates/core/src/archive/provider_tests/methods.rs::every_method_of_7_zip_reads_plain_and_under_both_ciphers`, `crates/core/src/archive/provider_tests/methods.rs::zstandard_and_the_methods_of_cpython_and_libarchive_read`, `crates/core/src/archive/provider_tests/methods.rs::damaged_data_of_every_plain_method_is_refused`, `crates/core/src/archive/provider_tests/methods.rs::a_decoder_that_needs_more_memory_than_allowed_says_how_much`, `crates/core/src/archive/provider_tests/methods.rs::an_unknown_method_names_the_methods_that_read`, `apps/arcforge-cli/tests/archive/zip_passwords.rs::archives_of_other_programs_are_tested_hashed_and_extracted`; conformance cases `zip/7zip-26.06-methods/`; targets aarch64-apple-darwin, aarch64-pc-windows-msvc, aarch64-unknown-linux-gnu, x86_64-apple-darwin (under Rosetta 2), x86_64-pc-windows-msvc, x86_64-unknown-linux-gnu; source `44bee5a6a688c519edcc4e6f2077e2060160fd6c`.

### ZIP (recovered entries) (`zip-recovered`)

Epic #6 row: ZIP/ZIP64 Stored/Deflate/basic edits. Provider: `zip-scan`. A read-only listing of a damaged ZIP; it never replaces the source.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | unsupported |  | Not detected: the user starts Scan for Entries after opening fails. |
| list | partial |  | Entries come from local headers up to the first damaged byte; the listing says where the scan stopped. |
| metadata | partial |  | Local-header metadata only; links, permissions and comments live in the missing directory. |
| read_stream | partial |  | Stored and Deflate entries, checked against the local header's size and CRC. |
| raw_extract | partial |  | Stored and Deflate entries, checked against the local header's size and CRC. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Every recovered entry is read and checked; damaged entries are reported one by one. |
| create | unsupported |  | A recovered listing describes an existing file. |
| rewrite | unsupported |  | Saving a recovered listing would publish unconfirmed metadata. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Encrypted entries are listed and refused. |
| header_encryption | unsupported |  | The directory, where header encryption lives, is missing. |
| solid_streams | unsupported |  | ZIP compresses every entry on its own. |
| volumes | unsupported |  | A scan reads one file. |
| comments | unsupported |  | Comments live in the missing directory. |
| metadata_preservation | partial |  | Extraction follows the recovered-entry metadata policy in docs/zip-browser.md. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Read only; checked against the local header's size and CRC. |
| deflate | partial | unsupported |  | Read only; checked against the local header's size and CRC. |

### 7z (`7z`)

Epic #6 row: 7z, solid/non-solid, codecs/filters, encrypted headers/content; 7z volumes and Windows SFX creation. Provider: `sevenz-rust2`. Also: cb7, 7z sfx. Built into the shared Rust engine. See [7z support](sevenz.md) for the method and filter matrix, reproduction and limits.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Recognizes the signature of a standalone archive, also in an entry of another archive, which opens through a private copy; `--open-as 7z` names it. A 7z after a Windows, Linux or macOS program, as in a self-extracting archive, is found within 64 KiB of the end of the program when its start header and next header match their CRCs; the program stays the file's default view and the archive is a choice of Open As (`--open-as 7z@OFFSET`). The 7z signature alone never counts. |
| list | partial |  | Plain, compressed and AES-256 encrypted headers. An encrypted header needs the password, and one that does not decrypt it is reported as wrong. An archive you open can have any number of entries; only the decoder is limited, to the memory available. Opening shows its progress and stops on Cancel. A preview in the background reads headers up to 2 MiB. |
| metadata | partial |  | Names, types, sizes, modification times, member CRCs, methods, filters and encryption. Solid blocks share packed bytes. Info shows where the archive of a self-extracting 7z starts. |
| read_stream | partial | `7z`, stale since `44bee5a6a688` | Copy, LZMA, LZMA2, BZip2, Deflate, Deflate64, PPMd, Zstandard and Brotli, one or more of them in a row, with BCJ2, BCJ (x86, ARM, ARM Thumb, ARM64, PowerPC, SPARC, IA-64, RISC-V), Delta, Swap2 and Swap4 filters, AES-256 encrypted or not. LZ4, LZ5, Lizard and other methods are listed and named when a read needs them. Preview checks the member CRC and bounds the output, solid prefix, and filter lookahead; an automatic preview whose prefix, lookahead, packed bytes or header are over its budget waits for Load Preview. |
| raw_extract | partial |  | Extract files, folders and symbolic links through the shared placement, link and collision policy. Devices, pipes and reparse points of Windows are left out and reported. Solid reads decode through the selected entries without writing the prefix. A file the password does not decrypt fails its CRC and is reported as Wrong password. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Checks entry sizes, recorded CRCs, and completed compression blocks. |
| create | partial | `7z`, stale since `44bee5a6a688` | Creates 7z archives with Store or LZMA2, one block for each file or solid blocks of up to 256 MiB, encrypted with AES-256 and with encrypted names when asked, and verifies each output before publication, with progress and Stop and no entry, size or time limit unless the caller sets one; the stage keeps the free-space reserve of its volume. On Windows it also creates self-extracting archives: ArcForge's own console program, then the 7z, in a .exe, without a password, checked as the program will read it before it is published (#120). |
| rewrite | partial | `7z`, stale since `44bee5a6a688` | Delete, rename, new folders, and files added or replaced from disk, saved as a new file or in place; a 7z after a program opens read-only, as a save would leave the program out. An ordinary save copies unchanged blocks with file CRCs, including encrypted blocks and methods ArcForge does not decode. A block that loses or replaces a file is decoded, checked and coded again, Copy as Copy and every other method as LZMA2, keeping its filter and encryption. New files are encrypted with the archive's password when anything in it is, and the header stays encrypted when it was. Splitting a block ArcForge does not decode, and an archive with header records it does not keep, are refused before anything is written. Set Password rewrites content with a new AES-256 key or removes encryption. A password change refuses blocks that need recoding if ArcForge cannot decode them or cannot check the retained data against file or block CRCs. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | partial |  | AES-256 with the archive's one password: read, written on create and kept by a save. 7z has no password check value, so a wrong password shows as a CRC mismatch, reported as Wrong password. Set Password rewrites content with a new AES-256 key or removes encryption. A password change refuses blocks that need recoding if ArcForge cannot decode them or cannot check the retained data against file or block CRCs. |
| header_encryption | partial |  | An encrypted header is read with the password, written on create when the names are to be encrypted, and changed explicitly with Set Password. |
| solid_streams | partial |  | Reads solid blocks, keeping decoder and filter state across members; creates solid blocks of up to 256 MiB; a save codes a block again when it loses or replaces a file, or when changing its encryption. |
| volumes | unsupported |  | The format has no volume layout of its own: 7-Zip writes volumes as numbered byte splits of one archive (name.7z.001, name.7z.002, …), which the shared split reader opens from any part as the joined 7z, naming a missing or short part, and which `afc split` writes from a 7z (#84). Swapped or repeated parts are refused by the 7z they make, its signature or checksums. New Archive and `create --volume-size` write them (#1125). |
| comments | unsupported |  | 7z has no archive comment. A header with entry comments, which some writers add as a file property, lists, and is not edited, as a save would lose them. |
| metadata_preservation | partial |  | The explicit metadata option restores recorded UTC modification times on verified outputs. A save keeps every entry's names, times, attributes and anti-item flag. AppleDouble files (._name) follow the macOS metadata choice of docs/apple-double.md. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | partial |  | Read with any filters and AES-256. Create writes it, solid or not, encrypted or not, and a save writes it for a block it codes again, keeping one BCJ or Delta filter; 7-Zip reads the output back. Dictionaries are bounded by the memory available. |
| lzma | partial | unsupported |  | Read only, with any filters and AES-256. A save copies a block in it as it is coded, and codes one it must split again as LZMA2. |
| lzma2 | partial | partial |  | Read with any filters and AES-256. Create writes it, solid or not, encrypted or not, and a save writes it for a block it codes again, keeping one BCJ or Delta filter; 7-Zip reads the output back. Dictionaries are bounded by the memory available. |
| bzip2 | partial | unsupported |  | Read only, with any filters and AES-256. A save copies a block in it as it is coded, and codes one it must split again as LZMA2. |
| deflate | partial | unsupported |  | Read only, with any filters and AES-256. A save copies a block in it as it is coded, and codes one it must split again as LZMA2. |
| deflate64 | partial | unsupported |  | Read only, with any filters and AES-256. A save copies a block in it as it is coded, and codes one it must split again as LZMA2. |
| ppmd | partial | unsupported |  | Read only, with any filters and AES-256. A save copies a block in it as it is coded, and codes one it must split again as LZMA2. |
| zstd | partial | unsupported |  | Read only, with any filters and AES-256. A save copies a block in it as it is coded, and codes one it must split again as LZMA2. |
| brotli | partial | unsupported |  | Read only, with any filters and AES-256. A save copies a block in it as it is coded, and codes one it must split again as LZMA2. |

Evidence `7z`: fixtures `tests/fixtures/7zip-26.06-solid.hex`, `tests/fixtures/7zip-26.06-independent.hex`, `tests/fixtures/7zip-26.06-stored.hex`, `tests/fixtures/7zip-26.06-bcj-x86.hex`, `tests/fixtures/7zip-26.06-bcj-arm64.hex`, `tests/fixtures/7zip-26.06-delta4.hex`, `tests/fixtures/7zip-26.06-bcj2.hex`, `tests/fixtures/7zip-26.04-bcj-arm.hex`, `tests/fixtures/7zip-26.04-bcj-armt.hex`, `tests/fixtures/7zip-26.04-bcj-ppc.hex`, `tests/fixtures/7zip-26.04-bcj-sparc.hex`, `tests/fixtures/7zip-26.04-bcj-ia64.hex`, `tests/fixtures/7zip-26.04-bcj-riscv.hex`, `tests/fixtures/7zip-26.04-bzip2.hex`, `tests/fixtures/7zip-26.04-deflate.hex`, `tests/fixtures/7zip-26.04-deflate64.hex`, `tests/fixtures/7zip-26.04-ppmd.hex`, `tests/fixtures/7zip-26.04-lzma-solid.hex`, `tests/fixtures/7zip-26.04-aes-content.hex`, `tests/fixtures/7zip-26.04-aes-headers.hex`, `tests/fixtures/7zip-26.04-aes-bcj.hex`, `tests/fixtures/sevenz-corpus.txt`; tests `crates/core/src/archive/provider_tests/sevenz_codecs.rs::every_filter_and_method_7zip_writes_and_arcforge_reads_extracts_to_its_source`, `crates/core/src/archive/provider_tests/sevenz_coders.rs::every_coder_of_a_7z_block_is_read`, `crates/core/src/archive/provider_tests/sevenz_coders.rs::a_damaged_7z_gives_an_error_and_no_other_data`, `crates/core/src/archive/provider_tests/sevenz_coders.rs::a_method_that_is_not_read_is_named_and_the_listing_stays`, `crates/core/src/archive/provider_tests/sevenz_coders.rs::the_memory_of_a_block_is_that_of_all_its_coders`, `crates/core/src/archive/provider_tests/sevenz_codecs.rs::encrypted_content_lists_without_a_password_and_reads_with_the_right_one`, `crates/core/src/archive/provider_tests/sevenz_codecs.rs::an_encrypted_header_needs_the_password_to_list_and_a_wrong_one_is_named`, `crates/core/src/archive/provider_tests/sevenz_codecs.rs::an_encrypted_bcj_block_decrypts_then_filters`, `crates/core/src/archive/provider_tests/sevenz_codecs.rs::created_7z_archives_round_trip_in_every_mode`, `crates/core/src/archive/provider_tests/sevenz_edits.rs::a_solid_block_that_loses_a_file_is_coded_again_with_the_rest`, `crates/core/src/archive/provider_tests/sevenz_edits.rs::what_stays_of_a_block_with_other_coders_is_coded_again`, `crates/core/src/archive/provider_tests/sevenz_edits.rs::a_block_that_keeps_its_files_is_copied_as_it_is_coded`, `crates/core/src/archive/provider_tests/sevenz_edits.rs::files_from_disk_are_added_and_replace_files_of_a_solid_block`, `crates/core/src/archive/provider_tests/sevenz_edits.rs::an_encrypted_7z_keeps_its_encryption_and_new_files_take_its_password`, `crates/core/src/archive/provider_tests/sevenz_edits.rs::an_encrypted_header_stays_encrypted_after_a_save`, `crates/core/src/archive/provider_tests/sevenz_edits.rs::a_header_record_arcforge_does_not_keep_turns_editing_off`, `crates/core/src/archive/provider_tests/sevenz_edits.rs::a_canceled_or_failed_save_leaves_the_source_and_no_stage`; conformance cases `7z/`; targets aarch64-apple-darwin, aarch64-pc-windows-msvc, aarch64-unknown-linux-gnu, x86_64-apple-darwin (under Rosetta 2), x86_64-pc-windows-msvc, x86_64-unknown-linux-gnu; source `44bee5a6a688c519edcc4e6f2077e2060160fd6c`, stale: its inputs changed since.

### TAR (USTAR) (`tar-ustar`)

Epic #6 row: USTAR/PAX/GNU TAR and compressed TAR. Provider: `tar-rs`. Also: ustar, v7 tar, cbt. A TAR with a compressed stream around it. GNU multivolume sets, star's other extensions and devices are listed, never created.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | A USTAR or Seventh Edition header with a valid checksum, raw or as the first 512 decoded bytes of a compressed stream. |
| list | partial |  | Every member in one pass, with no entry, metadata, read or time limit: opening shows how much of the file it has read and stops when canceled, and a large member index and large sparse maps move to a private folder of the session. PAX headers of any size are read as they stream in. A raw TAR is listed by its headers alone, apart from `._` members that start like AppleDouble, which are read to check that they hold only macOS metadata; a compressed TAR is decoded once, start to end, with no decoded copy on disk. A TAR damaged after its first member lists the members before the damage, with a warning and editing off. Leading ./ is not part of a name; the archive's own ./ folder is not an entry. |
| metadata | partial |  | Names from PAX, GNU long-name and USTAR fields; mode, owner and group names and IDs, modification time with its fraction, PAX access and change times, device numbers, sparse maps, extended attributes, ACLs and other PAX records, shown in Info. |
| read_stream | partial |  | Preview and Hash read the member; in a compressed TAR, the stream is decoded from its start to the member, within the preview's read and time limits, and a member whose earlier data is over the automatic preview's budget waits for Load Preview. Hash gives the SHA-256 of a member the archive records no check for, marked unconfirmed. |
| raw_extract | partial |  | Files, folders, symbolic links and hard links in any order, through the shared placement, link and collision policy; a hard link to a symbolic link is that link, and a path appended again is extracted from its latest member. Sparse files keep their holes on APFS and the common Linux file systems, where these need no free space, and are written with zeros elsewhere. A compressed TAR is decoded once after the listing, up to the last selected member; afc extract of the whole archive into a new folder writes each member as the archive is read, with no listing first. Devices, FIFOs, members with no file to create and hard links to nothing are skipped and reported. AppleDouble members (._name) from macOS tar follow the macOS metadata choice of docs/apple-double.md, as in every format: macOS applies them by default as the extended attributes, Finder info and resource fork of the item they describe and writes no ._ file, other systems leave them out by default, and any system can keep them as ordinary ._ files; the review and report name each one. |
| transformed_export | unsupported |  | TAR stores each member's bytes as they are; there is no decoded representation to export. |
| test | partial |  | Reads every member and checks headers, sizes and sparse maps. Members are verified only by a compressed stream's own check, which the test reads to its end; raw TAR records no data check, so its members are reported unverified. Damage after the last complete member fails the test of the whole archive. |
| create | partial |  | Files, folders and symbolic links, never followed, raw or in gzip, zlib, bzip2, XZ, Zstandard, Brotli or lzip, with permissions. USTAR holds names up to 255 bytes split at a folder (100 without one), link targets up to 100 bytes, files under 8 GiB and modification times in whole seconds from 1970 to 2242; anything else is refused before a file is chosen. Owners are written as 0. The stage is read back, member by member and through the stream's own check, before it is published. |
| rewrite | partial |  | Delete and rename, saved as a new file or in place. Every kept member's header records and data are copied as they are read and checked against the listing, global headers included; a new name must fit the member's header: 255 bytes split at a folder (231 in a star header, 100 in a Seventh Edition one), and a hard link's target 100 bytes. Hard links follow a renamed file, and deleting a member a kept hard link names is refused. A compressed TAR must pass its stream's check and is compressed again in the same format, keeping what its header records where the writer can; the review lists every other change to the stream and the desktop asks before saving. The stage is read back before it is published. Adding files, and saving a damaged TAR, a TAR in a stream ArcForge does not write or one with trailing data, are not offered. |
| repair | unsupported |  | Damage is reported; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | TAR has no encryption. |
| header_encryption | unsupported |  | TAR has no encryption. |
| solid_streams | partial |  | A compressed TAR is one stream: members asked for in archive order are read in one pass, and a member before the current one decodes the stream again from its start. A folder or link an extraction announced is checked as the stream passes its header, so asking for it later decodes nothing again. |
| volumes | partial |  | The volumes of tar --multi-volume open from any of them, raw, in the GNU and PAX layouts. The others are found by the number in the file name, and a missing one is named. They are joined in a private copy, and not written. |
| comments | unsupported |  | TAR has no comments; a PAX comment record is shown with the other PAX records. |
| metadata_preservation | partial |  | The TAR policies in docs/tar.md list what extraction applies and what stays in the archive. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | partial |  | No compression around the TAR. |
| deflate | partial | partial |  | gzip or zlib around the TAR, at their stream levels. |
| bzip2 | partial | partial |  | bzip2 around the TAR, at its stream levels. |
| lzma2 | partial | partial |  | XZ around the TAR, at its stream presets. |
| lzma | partial | partial |  | lzip around the TAR; .tar.lzma is read only. |
| zstd | partial | partial |  | Zstandard around the TAR, at its stream levels. A save writes level 1, and its review names a window that changes. |
| brotli | partial | partial |  | Brotli around the TAR, at its stream levels. |
| lz4 | partial | unsupported |  | LZ4 around the TAR is read only. |
| lzo | partial | unsupported |  | lzop around the TAR is read only. |
| lzss | partial | unsupported |  | SZDD around the TAR is read only. |
| lzw | partial | unsupported |  | Unix compress around the TAR is read only. |

### TAR (PAX) (`tar-pax`)

Epic #6 row: USTAR/PAX/GNU TAR and compressed TAR. Provider: `tar-rs`. Also: pax, posix tar. A TAR with a compressed stream around it. GNU multivolume sets, star's other extensions and devices are listed, never created.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | A USTAR header with a valid checksum and PAX extended records, raw or inside a compressed stream. |
| list | partial |  | Every member in one pass, with no entry, metadata, read or time limit: opening shows how much of the file it has read and stops when canceled, and a large member index and large sparse maps move to a private folder of the session. PAX headers of any size are read as they stream in. A raw TAR is listed by its headers alone, apart from `._` members that start like AppleDouble, which are read to check that they hold only macOS metadata; a compressed TAR is decoded once, start to end, with no decoded copy on disk. A TAR damaged after its first member lists the members before the damage, with a warning and editing off. Leading ./ is not part of a name; the archive's own ./ folder is not an entry. |
| metadata | partial |  | Names from PAX, GNU long-name and USTAR fields; mode, owner and group names and IDs, modification time with its fraction, PAX access and change times, device numbers, sparse maps, extended attributes, ACLs and other PAX records, shown in Info. |
| read_stream | partial |  | Preview and Hash read the member; in a compressed TAR, the stream is decoded from its start to the member, within the preview's read and time limits, and a member whose earlier data is over the automatic preview's budget waits for Load Preview. Hash gives the SHA-256 of a member the archive records no check for, marked unconfirmed. |
| raw_extract | partial |  | Files, folders, symbolic links and hard links in any order, through the shared placement, link and collision policy; a hard link to a symbolic link is that link, and a path appended again is extracted from its latest member. Sparse files keep their holes on APFS and the common Linux file systems, where these need no free space, and are written with zeros elsewhere. A compressed TAR is decoded once after the listing, up to the last selected member; afc extract of the whole archive into a new folder writes each member as the archive is read, with no listing first. Devices, FIFOs, members with no file to create and hard links to nothing are skipped and reported. AppleDouble members (._name) from macOS tar follow the macOS metadata choice of docs/apple-double.md, as in every format: macOS applies them by default as the extended attributes, Finder info and resource fork of the item they describe and writes no ._ file, other systems leave them out by default, and any system can keep them as ordinary ._ files; the review and report name each one. |
| transformed_export | unsupported |  | TAR stores each member's bytes as they are; there is no decoded representation to export. |
| test | partial |  | Reads every member and checks headers, sizes and sparse maps. Members are verified only by a compressed stream's own check, which the test reads to its end; raw TAR records no data check, so its members are reported unverified. Damage after the last complete member fails the test of the whole archive. |
| create | partial |  | Files, folders and symbolic links, never followed, raw or in gzip, zlib, bzip2, XZ, Zstandard, Brotli or lzip, with permissions. PAX holds any name, link target and size; a member gets an extended header only for what USTAR cannot hold, and keeps its modification time to the nanosecond there and in whole seconds otherwise. Owners are written as 0. The stage is read back, member by member and through the stream's own check, before it is published. |
| rewrite | partial |  | Delete and rename, saved as a new file or in place. Every kept member's header records and data are copied as they are read and checked against the listing, global headers included; a renamed member takes any name, in its header fields or a PAX path record in its last extended header. Hard links follow a renamed file, and deleting a member a kept hard link names is refused. A compressed TAR must pass its stream's check and is compressed again in the same format, keeping what its header records where the writer can; the review lists every other change to the stream and the desktop asks before saving. The stage is read back before it is published. Adding files, and saving a damaged TAR, a TAR in a stream ArcForge does not write or one with trailing data, are not offered. |
| repair | unsupported |  | Damage is reported; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | TAR has no encryption. |
| header_encryption | unsupported |  | TAR has no encryption. |
| solid_streams | partial |  | A compressed TAR is one stream: members asked for in archive order are read in one pass, and a member before the current one decodes the stream again from its start. A folder or link an extraction announced is checked as the stream passes its header, so asking for it later decodes nothing again. |
| volumes | partial |  | The volumes of tar --multi-volume open from any of them, raw, in the GNU and PAX layouts. The others are found by the number in the file name, and a missing one is named. They are joined in a private copy, and not written. |
| comments | unsupported |  | TAR has no comments; a PAX comment record is shown with the other PAX records. |
| metadata_preservation | partial |  | The TAR policies in docs/tar.md list what extraction applies and what stays in the archive. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | partial |  | No compression around the TAR. |
| deflate | partial | partial |  | gzip or zlib around the TAR, at their stream levels. |
| bzip2 | partial | partial |  | bzip2 around the TAR, at its stream levels. |
| lzma2 | partial | partial |  | XZ around the TAR, at its stream presets. |
| lzma | partial | partial |  | lzip around the TAR; .tar.lzma is read only. |
| zstd | partial | partial |  | Zstandard around the TAR, at its stream levels. A save writes level 1, and its review names a window that changes. |
| brotli | partial | partial |  | Brotli around the TAR, at its stream levels. |
| lz4 | partial | unsupported |  | LZ4 around the TAR is read only. |
| lzo | partial | unsupported |  | lzop around the TAR is read only. |
| lzss | partial | unsupported |  | SZDD around the TAR is read only. |
| lzw | partial | unsupported |  | Unix compress around the TAR is read only. |

### TAR (GNU) (`tar-gnu`)

Epic #6 row: USTAR/PAX/GNU TAR and compressed TAR. Provider: `tar-rs`. Also: gnu tar, gtar. A TAR with a compressed stream around it. GNU multivolume sets, star's other extensions and devices are listed, never created.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | A GNU header, or GNU long-name records, base-256 numbers or sparse maps, raw or inside a compressed stream. |
| list | partial |  | Every member in one pass, with no entry, metadata, read or time limit: opening shows how much of the file it has read and stops when canceled, and a large member index and large sparse maps move to a private folder of the session. PAX headers of any size are read as they stream in. A raw TAR is listed by its headers alone, apart from `._` members that start like AppleDouble, which are read to check that they hold only macOS metadata; a compressed TAR is decoded once, start to end, with no decoded copy on disk. A TAR damaged after its first member lists the members before the damage, with a warning and editing off. Leading ./ is not part of a name; the archive's own ./ folder is not an entry. |
| metadata | partial |  | Names from PAX, GNU long-name and USTAR fields; mode, owner and group names and IDs, modification time with its fraction, PAX access and change times, device numbers, sparse maps, extended attributes, ACLs and other PAX records, shown in Info. |
| read_stream | partial |  | Preview and Hash read the member; in a compressed TAR, the stream is decoded from its start to the member, within the preview's read and time limits, and a member whose earlier data is over the automatic preview's budget waits for Load Preview. Hash gives the SHA-256 of a member the archive records no check for, marked unconfirmed. |
| raw_extract | partial |  | Files, folders, symbolic links and hard links in any order, through the shared placement, link and collision policy; a hard link to a symbolic link is that link, and a path appended again is extracted from its latest member. Sparse files keep their holes on APFS and the common Linux file systems, where these need no free space, and are written with zeros elsewhere. A compressed TAR is decoded once after the listing, up to the last selected member; afc extract of the whole archive into a new folder writes each member as the archive is read, with no listing first. Devices, FIFOs, members with no file to create and hard links to nothing are skipped and reported. AppleDouble members (._name) from macOS tar follow the macOS metadata choice of docs/apple-double.md, as in every format: macOS applies them by default as the extended attributes, Finder info and resource fork of the item they describe and writes no ._ file, other systems leave them out by default, and any system can keep them as ordinary ._ files; the review and report name each one. |
| transformed_export | unsupported |  | TAR stores each member's bytes as they are; there is no decoded representation to export. |
| test | partial |  | Reads every member and checks headers, sizes and sparse maps. Members are verified only by a compressed stream's own check, which the test reads to its end; raw TAR records no data check, so its members are reported unverified. Damage after the last complete member fails the test of the whole archive. |
| create | partial |  | Files, folders and symbolic links, never followed, raw or in gzip, zlib, bzip2, XZ, Zstandard, Brotli or lzip, with permissions. GNU holds any name, link target and size, through long-name and long-link records and base-256 numbers, and modification times in whole seconds. Owners are written as 0. The stage is read back, member by member and through the stream's own check, before it is published. |
| rewrite | partial |  | Delete and rename, saved as a new file or in place. Every kept member's header records and data are copied as they are read and checked against the listing, global headers included; a renamed member takes any name, in its header or a GNU long-name record. Hard links follow a renamed file, and deleting a member a kept hard link names is refused. A compressed TAR must pass its stream's check and is compressed again in the same format, keeping what its header records where the writer can; the review lists every other change to the stream and the desktop asks before saving. The stage is read back before it is published. Adding files, and saving a damaged TAR, a TAR in a stream ArcForge does not write or one with trailing data, are not offered. |
| repair | unsupported |  | Damage is reported; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | TAR has no encryption. |
| header_encryption | unsupported |  | TAR has no encryption. |
| solid_streams | partial |  | A compressed TAR is one stream: members asked for in archive order are read in one pass, and a member before the current one decodes the stream again from its start. A folder or link an extraction announced is checked as the stream passes its header, so asking for it later decodes nothing again. |
| volumes | partial |  | The volumes of tar --multi-volume open from any of them, raw, in the GNU and PAX layouts. The others are found by the number in the file name, and a missing one is named. They are joined in a private copy, and not written. |
| comments | unsupported |  | TAR has no comments; a PAX comment record is shown with the other PAX records. |
| metadata_preservation | partial |  | The TAR policies in docs/tar.md list what extraction applies and what stays in the archive. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | partial |  | No compression around the TAR. |
| deflate | partial | partial |  | gzip or zlib around the TAR, at their stream levels. |
| bzip2 | partial | partial |  | bzip2 around the TAR, at its stream levels. |
| lzma2 | partial | partial |  | XZ around the TAR, at its stream presets. |
| lzma | partial | partial |  | lzip around the TAR; .tar.lzma is read only. |
| zstd | partial | partial |  | Zstandard around the TAR, at its stream levels. A save writes level 1, and its review names a window that changes. |
| brotli | partial | partial |  | Brotli around the TAR, at its stream levels. |
| lz4 | partial | unsupported |  | LZ4 around the TAR is read only. |
| lzo | partial | unsupported |  | lzop around the TAR is read only. |
| lzss | partial | unsupported |  | SZDD around the TAR is read only. |
| lzw | partial | unsupported |  | Unix compress around the TAR is read only. |

### gzip stream (`gzip`)

Epic #6 row: gzip/zlib/Deflate/bzip2/XZ/LZMA/LZMA2/Zstandard/Brotli/LZIP/.Z. Provider: `stream-rs`. One compressed file; a stream whose decoded start is a TAR header opens as that TAR (tar-rs). Separate Outputs writes one stream per selected file (#379).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Signature 1F 8B with method 8. |
| list | partial |  | One entry, named after the compressed file without its suffix; name.tgz holds name.tar. A name stored in the stream is shown, never used. |
| metadata | partial |  | Header name, time and comment, shown in Info. The size is unknown until the stream is read: ISIZE holds the last member's size modulo 4 GiB. |
| read_stream | partial |  | Preview and Hash decode the whole stream from its start, within the preview, read and time limits. |
| raw_extract | partial |  | Writes the decompressed file under the entry name, within the extraction output, read and time limits, with the decoder memory the data needs. |
| transformed_export | unsupported |  | The decompressed file is the stream's only payload, and Extract writes it. |
| test | partial |  | Decodes every member and checks its CRC-32 and ISIZE. |
| create | partial |  | One file at levels 1 to 9, default 6. No name, time or operating system is stored, as with gzip -n, so the same file and level give the same bytes. |
| rewrite | unsupported |  | A stream holds one file; a changed file is a new stream, made with New Archive. |
| repair | unsupported |  | Damage is reported by kind; recovering the readable part is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | unsupported |  | A stream compresses one file. |
| volumes | unsupported |  | A stream is one file. A byte split of one, such as name.gz.001 or name.gz.aa, opens from any part as the joined file (#84, #1119), and `create --volume-size` writes one where the format is written (#1125). |
| comments | unsupported |  | A header comment is shown in Info and never written. |
| metadata_preservation | partial |  | The stream policies in docs/streams.md: no name, time or permissions are stored or applied. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| deflate | partial | partial |  | Within the decoder's output, input and time budgets, with the memory its window needs. |

### zlib stream (`zlib`)

Epic #6 row: gzip/zlib/Deflate/bzip2/XZ/LZMA/LZMA2/Zstandard/Brotli/LZIP/.Z. Provider: `stream-rs`. One compressed file; a stream whose decoded start is a TAR header opens as that TAR (tar-rs). Separate Outputs writes one stream per selected file (#379).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Not from content, which has no signature: a .zz name and a valid zlib header, after every signature check fails. |
| list | partial |  | One entry, named after the compressed file without its suffix; name.tgz holds name.tar. A name stored in the stream is shown, never used. |
| metadata | partial |  | The check. Whether a preset dictionary is needed is reported when the stream is read. The size is unknown until then. |
| read_stream | partial |  | Preview and Hash decode the whole stream from its start, within the preview, read and time limits. |
| raw_extract | partial |  | Writes the decompressed file under the entry name, within the extraction output, read and time limits, with the decoder memory the data needs. |
| transformed_export | unsupported |  | The decompressed file is the stream's only payload, and Extract writes it. |
| test | partial |  | Decodes the stream and checks its Adler-32. A stream that needs a preset dictionary is refused with the dictionary's Adler-32. |
| create | partial |  | One file at levels 1 to 9, default 6, without a preset dictionary. |
| rewrite | unsupported |  | A stream holds one file; a changed file is a new stream, made with New Archive. |
| repair | unsupported |  | Damage is reported by kind; recovering the readable part is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | unsupported |  | A stream compresses one file. |
| volumes | unsupported |  | A stream is one file. A byte split of one, such as name.gz.001 or name.gz.aa, opens from any part as the joined file (#84, #1119), and `create --volume-size` writes one where the format is written (#1125). |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | The stream policies in docs/streams.md: no name, time or permissions are stored or applied. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| deflate | partial | partial |  | Within the decoder's output, input and time budgets, with the memory its window needs. |

### bzip2 stream (`bzip2`)

Epic #6 row: gzip/zlib/Deflate/bzip2/XZ/LZMA/LZMA2/Zstandard/Brotli/LZIP/.Z. Provider: `stream-rs`. One compressed file; a stream whose decoded start is a TAR header opens as that TAR (tar-rs). Separate Outputs writes one stream per selected file (#379).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Signature BZh and a block size digit. |
| list | partial |  | One entry, named after the compressed file without its suffix; name.tgz holds name.tar. A name stored in the stream is shown, never used. |
| metadata | partial |  | Block size. The size is unknown until the stream is read. |
| read_stream | partial |  | Preview and Hash decode the whole stream from its start, within the preview, read and time limits. |
| raw_extract | partial |  | Writes the decompressed file under the entry name, within the extraction output, read and time limits, with the decoder memory the data needs. |
| transformed_export | unsupported |  | The decompressed file is the stream's only payload, and Extract writes it. |
| test | partial |  | Decodes every concatenated stream and checks its block and stream CRCs. libbzip2 reports a CRC mismatch and invalid data alike, so both are reported as damage. |
| create | partial |  | One file at block sizes 1 to 9, default 9. |
| rewrite | unsupported |  | A stream holds one file; a changed file is a new stream, made with New Archive. |
| repair | unsupported |  | Damage is reported by kind; recovering the readable part is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | unsupported |  | A stream compresses one file. |
| volumes | unsupported |  | A stream is one file. A byte split of one, such as name.gz.001 or name.gz.aa, opens from any part as the joined file (#84, #1119), and `create --volume-size` writes one where the format is written (#1125). |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | The stream policies in docs/streams.md: no name, time or permissions are stored or applied. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| bzip2 | partial | partial |  | Within the decoder's output, input and time budgets, with the memory its window needs. |

### XZ stream (`xz`)

Epic #6 row: gzip/zlib/Deflate/bzip2/XZ/LZMA/LZMA2/Zstandard/Brotli/LZIP/.Z. Provider: `stream-rs`. One compressed file; a stream whose decoded start is a TAR header opens as that TAR (tar-rs). Separate Outputs writes one stream per selected file (#379).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The XZ stream header magic. |
| list | partial |  | One entry, named after the compressed file without its suffix; name.tgz holds name.tar. A name stored in the stream is shown, never used. |
| metadata | partial |  | Check type, and the decompressed size from the index of every concatenated stream. |
| read_stream | partial |  | Preview and Hash decode the whole stream from its start, within the preview, read and time limits. |
| raw_extract | partial |  | Writes the decompressed file under the entry name, within the extraction output, read and time limits, with the decoder memory the data needs. |
| transformed_export | unsupported |  | The decompressed file is the stream's only payload, and Extract writes it. |
| test | partial |  | Decodes every stream and checks its block checks, each index record against its block, and the footer. Stream padding in groups of four zero bytes is accepted. A file with any stream of check type None is reported unverified. |
| create | partial |  | One file at presets 0 to 6, default 6, with a CRC64 check. Presets 7 to 9 need 186 to 674 MiB to encode and are not offered. |
| rewrite | unsupported |  | A stream holds one file; a changed file is a new stream, made with New Archive. |
| repair | unsupported |  | Damage is reported by kind; recovering the readable part is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | unsupported |  | A stream compresses one file. |
| volumes | unsupported |  | A stream is one file. A byte split of one, such as name.gz.001 or name.gz.aa, opens from any part as the joined file (#84, #1119), and `create --volume-size` writes one where the format is written (#1125). |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | The stream policies in docs/streams.md: no name, time or permissions are stored or applied. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| lzma2 | partial | partial |  | Within the decoder's output, input and time budgets, with the memory its window needs. |

### LZMA (.lzma) stream (`lzma-alone`)

Epic #6 row: gzip/zlib/Deflate/bzip2/XZ/LZMA/LZMA2/Zstandard/Brotli/LZIP/.Z. Provider: `stream-rs`. One compressed file; a stream whose decoded start is a TAR header opens as that TAR (tar-rs). Separate Outputs writes one stream per selected file (#379).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Not from content, which has no signature: a .lzma name and a valid header, after every signature check fails. |
| list | partial |  | One entry, named after the compressed file without its suffix; name.tgz holds name.tar. A name stored in the stream is shown, never used. |
| metadata | partial |  | Properties, dictionary size, and the size when the header declares it. |
| read_stream | partial |  | Preview and Hash decode the whole stream from its start, within the preview, read and time limits. |
| raw_extract | partial |  | Writes the decompressed file under the entry name, within the extraction output, read and time limits, with the decoder memory the data needs. |
| transformed_export | unsupported |  | The decompressed file is the stream's only payload, and Extract writes it. |
| test | partial |  | Decodes to the end marker or the declared size, and accepts an end marker after a declared size. The format has no check, so a successful test is reported unverified. |
| create | unsupported |  | Read only: .lzma has no check value, and XZ, which ArcForge writes, replaces it. |
| rewrite | unsupported |  | A stream holds one file; a changed file is a new stream, made with New Archive. |
| repair | unsupported |  | Damage is reported by kind; recovering the readable part is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | unsupported |  | A stream compresses one file. |
| volumes | unsupported |  | A stream is one file. A byte split of one, such as name.gz.001 or name.gz.aa, opens from any part as the joined file (#84, #1119), and `create --volume-size` writes one where the format is written (#1125). |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | The stream policies in docs/streams.md: no name, time or permissions are stored or applied. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| lzma | partial | unsupported |  | Within the decoder's output, input and time budgets, with the memory its window needs. |

### Zstandard stream (`zstd`)

Epic #6 row: gzip/zlib/Deflate/bzip2/XZ/LZMA/LZMA2/Zstandard/Brotli/LZIP/.Z. Provider: `stream-rs`. One compressed file; a stream whose decoded start is a TAR header opens as that TAR (tar-rs). Separate Outputs writes one stream per selected file (#379).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | A Zstandard frame magic, or a skippable frame first. |
| list | partial |  | One entry, named after the compressed file without its suffix; name.tgz holds name.tar. A name stored in the stream is shown, never used. |
| metadata | partial |  | Window size and content checksum of the first frame. The size is unknown until the stream is read. |
| read_stream | partial |  | Preview and Hash decode the whole stream from its start, within the preview, read and time limits. |
| raw_extract | partial |  | Writes the decompressed file under the entry name, within the extraction output, read and time limits, with the decoder memory the data needs. |
| transformed_export | unsupported |  | The decompressed file is the stream's only payload, and Extract writes it. |
| test | partial |  | Decodes every frame, skips skippable frames, and checks each content checksum and each recorded content size. Frames without a checksum are reported unverified. A file whose first frame names a dictionary asks for the dictionary file, which must have that ID (#380); a frame elsewhere that needs one is refused with its ID. |
| create | partial |  | One file at level 1, 2 or 3 (#380), with a content checksum: ruzstd's fastest level, then zstd-codec's Better and Best. |
| rewrite | unsupported |  | A stream holds one file; a changed file is a new stream, made with New Archive. |
| repair | unsupported |  | Damage is reported by kind; recovering the readable part is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | unsupported |  | A stream compresses one file. |
| volumes | unsupported |  | A stream is one file. A byte split of one, such as name.gz.001 or name.gz.aa, opens from any part as the joined file (#84, #1119), and `create --volume-size` writes one where the format is written (#1125). |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | The stream policies in docs/streams.md: no name, time or permissions are stored or applied. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| zstd | partial | partial |  | Within the decoder's output, input and time budgets, with the memory its window needs. |

### Brotli stream (`brotli`)

Epic #6 row: gzip/zlib/Deflate/bzip2/XZ/LZMA/LZMA2/Zstandard/Brotli/LZIP/.Z. Provider: `stream-rs`. One compressed file; a stream whose decoded start is a TAR header opens as that TAR (tar-rs). Separate Outputs writes one stream per selected file (#379).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Not from content, which has no signature: a .br name and a first byte that is not the large-window code, after every signature check fails. |
| list | partial |  | One entry, named after the compressed file without its suffix; name.tgz holds name.tar. A name stored in the stream is shown, never used. |
| metadata | partial |  | Window size. The size is unknown until the stream is read. |
| read_stream | partial |  | Preview and Hash decode the whole stream from its start, within the preview, read and time limits. |
| raw_extract | partial |  | Writes the decompressed file under the entry name, within the extraction output, read and time limits, with the decoder memory the data needs. |
| transformed_export | unsupported |  | The decompressed file is the stream's only payload, and Extract writes it. |
| test | partial |  | Decodes the stream. The format has no check, so a successful test is reported unverified. |
| create | partial |  | One file at qualities 0 to 11, default 9, with a 4 MiB window. |
| rewrite | unsupported |  | A stream holds one file; a changed file is a new stream, made with New Archive. |
| repair | unsupported |  | Damage is reported by kind; recovering the readable part is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | unsupported |  | A stream compresses one file. |
| volumes | unsupported |  | A stream is one file. A byte split of one, such as name.gz.001 or name.gz.aa, opens from any part as the joined file (#84, #1119), and `create --volume-size` writes one where the format is written (#1125). |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | The stream policies in docs/streams.md: no name, time or permissions are stored or applied. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| brotli | partial | partial |  | Within the decoder's output, input and time budgets, with the memory its window needs. |

### LZIP stream (`lzip`)

Epic #6 row: gzip/zlib/Deflate/bzip2/XZ/LZMA/LZMA2/Zstandard/Brotli/LZIP/.Z. Provider: `stream-rs`. One compressed file; a stream whose decoded start is a TAR header opens as that TAR (tar-rs). Separate Outputs writes one stream per selected file (#379).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Signature LZIP. Version 1 is decoded; another version is refused as unsupported. |
| list | partial |  | One entry, named after the compressed file without its suffix; name.tgz holds name.tar. A name stored in the stream is shown, never used. |
| metadata | partial |  | Dictionary size, and the decompressed size from the trailer of every member. |
| read_stream | partial |  | Preview and Hash decode the whole stream from its start, within the preview, read and time limits. |
| raw_extract | partial |  | Writes the decompressed file under the entry name, within the extraction output, read and time limits, with the decoder memory the data needs. |
| transformed_export | unsupported |  | The decompressed file is the stream's only payload, and Extract writes it. |
| test | partial |  | Decodes every member and checks its CRC-32, data size and member size. |
| create | partial |  | One file at presets 0 to 6, default 6, as one member. |
| rewrite | unsupported |  | A stream holds one file; a changed file is a new stream, made with New Archive. |
| repair | unsupported |  | Damage is reported by kind; recovering the readable part is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | unsupported |  | A stream compresses one file. |
| volumes | unsupported |  | A stream is one file. A byte split of one, such as name.gz.001 or name.gz.aa, opens from any part as the joined file (#84, #1119), and `create --volume-size` writes one where the format is written (#1125). |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | The stream policies in docs/streams.md: no name, time or permissions are stored or applied. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| lzma | partial | partial |  | Within the decoder's output, input and time budgets, with the memory its window needs. |

### LZ4 stream (`lz4`)

Epic #6 row: gzip/zlib/Deflate/bzip2/XZ/LZMA/LZMA2/Zstandard/Brotli/LZIP/.Z. Provider: `stream-rs`. One compressed file; a stream whose decoded start is a TAR header opens as that TAR (tar-rs). Separate Outputs writes one stream per selected file (#379).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Signature 04 22 4D 18, or 02 21 4C 18 of the legacy frame that lz4 -l and Linux kernels have. Skippable frames can stand before it. |
| list | partial |  | One entry, named after the compressed file without its suffix; name.tgz holds name.tar. A name stored in the stream is shown, never used. |
| metadata | partial |  | Block size and checks of the first frame. The size is unknown until the stream is read, because a file can hold several frames. |
| read_stream | partial |  | Preview and Hash decode the whole stream from its start, within the preview, read and time limits. |
| raw_extract | partial |  | Writes the decompressed file under the entry name, within the extraction output, read and time limits, with the decoder memory the data needs. |
| transformed_export | unsupported |  | The decompressed file is the stream's only payload, and Extract writes it. |
| test | partial |  | Decodes every frame and checks its header, block and content checksums and its content size. Without a content checksum in each frame the test is reported unverified. A legacy frame has no check and no end mark, so a file cut after a whole block of 8 MiB reads as a shorter one. |
| create | unsupported |  | Read only: writing LZ4 is not implemented. Zstandard, which ArcForge writes, makes smaller files. |
| rewrite | unsupported |  | A stream holds one file; a changed file is a new stream, made with New Archive. |
| repair | unsupported |  | Damage is reported by kind; recovering the readable part is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | unsupported |  | A stream compresses one file. |
| volumes | unsupported |  | A stream is one file. A byte split of one, such as name.gz.001 or name.gz.aa, opens from any part as the joined file (#84, #1119), and `create --volume-size` writes one where the format is written (#1125). |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | The stream policies in docs/streams.md: no name, time or permissions are stored or applied. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| lz4 | partial | unsupported |  | Within the decoder's output, input and time budgets, with the memory its window needs. |

### lzop file (`lzop`)

Epic #6 row: gzip/zlib/Deflate/bzip2/XZ/LZMA/LZMA2/Zstandard/Brotli/LZIP/.Z. Provider: `stream-rs`. One compressed file; a stream whose decoded start is a TAR header opens as that TAR (tar-rs). Separate Outputs writes one stream per selected file (#379).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Signature 89 4C 5A 4F 00 0D 0A 1A 0A. |
| list | partial |  | One entry, named after the compressed file without its suffix; name.tgz holds name.tar. A name stored in the stream is shown, never used. |
| metadata | partial |  | The name and the time in the first header, which are shown and never used, and the size and the check of its blocks. When lzop put several files into one, a warning gives their number. The size is unknown until the file is read. |
| read_stream | partial |  | Preview and Hash decode the whole stream from its start, within the preview, read and time limits. |
| raw_extract | partial |  | Writes the decompressed file under the entry name, within the extraction output, read and time limits, with the decoder memory the data needs. |
| transformed_export | unsupported |  | The decompressed file is the stream's only payload, and Extract writes it. |
| test | partial |  | Decodes every file in it, one behind the other, and compares the checksum of each header and the Adler-32 or CRC-32 of each block, of the packed form as well. Blocks without a checksum (lzop -F) are reported unverified. The filters of lzop --filter are read. |
| create | unsupported |  | Read only: writing lzop files is not implemented. Zstandard, which ArcForge writes, makes smaller files. |
| rewrite | unsupported |  | A stream holds one file; a changed file is a new stream, made with New Archive. |
| repair | unsupported |  | Damage is reported by kind; recovering the readable part is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | unsupported |  | A stream compresses one file. |
| volumes | unsupported |  | A stream is one file. A byte split of one, such as name.gz.001 or name.gz.aa, opens from any part as the joined file (#84, #1119), and `create --volume-size` writes one where the format is written (#1125). |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | The stream policies in docs/streams.md: no name, time or permissions are stored or applied. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| lzo | partial | unsupported |  | Within the decoder's output, input and time budgets, with the memory its window needs. |

### Unix compress (.Z) stream (`compress`)

Epic #6 row: gzip/zlib/Deflate/bzip2/XZ/LZMA/LZMA2/Zstandard/Brotli/LZIP/.Z. Provider: `stream-rs`. One compressed file; a stream whose decoded start is a TAR header opens as that TAR (tar-rs). Separate Outputs writes one stream per selected file (#379).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Signature 1F 9D. |
| list | partial |  | One entry, named after the compressed file without its suffix; name.tgz holds name.tar. A name stored in the stream is shown, never used. |
| metadata | partial |  | Largest code width. The size is unknown until the stream is read. |
| read_stream | partial |  | Preview and Hash decode the whole stream from its start, within the preview, read and time limits. |
| raw_extract | partial |  | Writes the decompressed file under the entry name, within the extraction output, read and time limits, with the decoder memory the data needs. |
| transformed_export | unsupported |  | The decompressed file is the stream's only payload, and Extract writes it. |
| test | partial |  | Decodes every code. The format has no size or check, so a successful test is reported unverified, and a cut-short file reads as a shorter one. |
| create | unsupported |  | Read only: .Z has no size or check value; gzip and XZ replace it. |
| rewrite | unsupported |  | A stream holds one file; a changed file is a new stream, made with New Archive. |
| repair | unsupported |  | Damage is reported by kind; recovering the readable part is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | unsupported |  | A stream compresses one file. |
| volumes | unsupported |  | A stream is one file. A byte split of one, such as name.gz.001 or name.gz.aa, opens from any part as the joined file (#84, #1119), and `create --volume-size` writes one where the format is written (#1125). |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | The stream policies in docs/streams.md: no name, time or permissions are stored or applied. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| lzw | partial | unsupported |  | Within the decoder's output, input and time budgets, with the memory its window needs. |

### SZDD file (`szdd`)

Epic #6 row: gzip/zlib/Deflate/bzip2/XZ/LZMA/LZMA2/Zstandard/Brotli/LZIP/.Z. Provider: `stream-rs`. One compressed file; a stream whose decoded start is a TAR header opens as that TAR (tar-rs). Separate Outputs writes one stream per selected file (#379).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Signature SZDD 88 F0 27 33, whatever the name is: SETUP.EX_, README.TX_. |
| list | partial |  | One entry, named after the compressed file without its suffix; name.tgz holds name.tar. A name stored in the stream is shown, never used. |
| metadata | partial |  | The size, and the last letter of the name, which the header keeps. |
| read_stream | partial |  | Preview and Hash decode the whole stream from its start, within the preview, read and time limits. |
| raw_extract | partial |  | Writes the decompressed file under the entry name, within the extraction output, read and time limits, with the decoder memory the data needs. |
| transformed_export | unsupported |  | The decompressed file is the stream's only payload, and Extract writes it. |
| test | partial |  | Decodes as many bytes as the header says. The format has no check, so a successful test is reported unverified. |
| create | unsupported |  | Read only: a format of old Windows setups, with no check value. |
| rewrite | unsupported |  | A stream holds one file; a changed file is a new stream, made with New Archive. |
| repair | unsupported |  | Damage is reported by kind; recovering the readable part is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | unsupported |  | A stream compresses one file. |
| volumes | unsupported |  | A stream is one file. A byte split of one, such as name.gz.001 or name.gz.aa, opens from any part as the joined file (#84, #1119), and `create --volume-size` writes one where the format is written (#1125). |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | The stream policies in docs/streams.md: no name, time or permissions are stored or applied. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| lzss | partial | unsupported |  | Within the decoder's output, input and time budgets, with the memory its window needs. |

### Raw Deflate stream (`deflate-raw`)

Epic #6 row: gzip/zlib/Deflate/bzip2/XZ/LZMA/LZMA2/Zstandard/Brotli/LZIP/.Z. Provider: `stream-rs`. Explicit format choice in the CLI and core only. Reads one unchecked payload. Never guesses a format or opens the payload as TAR automatically.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | unsupported |  | Choose --open-as deflate-raw. No signature or suffix selects this format. |
| list | partial |  | One entry. Drop the matching suffix from the input name or append .out when the suffix differs. |
| metadata | partial |  | A 32 KiB history window. The size is unknown until decoded. |
| read_stream | partial |  | Preview and Hash decode the whole stream from its start, within the preview, read and time limits. |
| raw_extract | partial |  | Writes the decompressed file under the entry name, within the extraction output, read and time limits, with the decoder memory the data needs. |
| transformed_export | unsupported |  | The decompressed file is the stream's only payload, and Extract writes it. |
| test | partial |  | Requires a complete Deflate stream with no trailing bytes. No checksum is stored, so a successful read is unverified. |
| create | unsupported |  | Read only. Use gzip or XZ to write a stream with a header and a check value. |
| rewrite | unsupported |  | A stream holds one file; a changed file is a new stream, made with New Archive. |
| repair | unsupported |  | Damage is reported by kind; recovering the readable part is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | unsupported |  | A stream compresses one file. |
| volumes | unsupported |  | A stream is one file. A byte split of one, such as name.gz.001 or name.gz.aa, opens from any part as the joined file (#84, #1119), and `create --volume-size` writes one where the format is written (#1125). |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | The stream policies in docs/streams.md: no name, time or permissions are stored or applied. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| deflate | partial | unsupported |  | Within the decoder's output, input and time budgets, with the memory its window needs. |

### Raw LZMA2 stream (`lzma2-raw`)

Epic #6 row: gzip/zlib/Deflate/bzip2/XZ/LZMA/LZMA2/Zstandard/Brotli/LZIP/.Z. Provider: `stream-rs`. Explicit format choice in the CLI and core only. Reads one unchecked payload. Never guesses a format or opens the payload as TAR automatically.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | unsupported |  | Choose --open-as lzma2-raw. No signature or suffix selects this format. |
| list | partial |  | One entry. Drop the matching suffix from the input name or append .out when the suffix differs. |
| metadata | partial |  | Uses an 8 MiB dictionary. The size is unknown until decoded. |
| read_stream | partial |  | Preview and Hash decode the whole stream from its start, within the preview, read and time limits. |
| raw_extract | partial |  | Writes the decompressed file under the entry name, within the extraction output, read and time limits, with the decoder memory the data needs. |
| transformed_export | unsupported |  | The decompressed file is the stream's only payload, and Extract writes it. |
| test | partial |  | Requires a complete LZMA2 stream with no trailing bytes. No checksum is stored, so a successful read is unverified. |
| create | unsupported |  | Read only. Use gzip or XZ to write a stream with a header and a check value. |
| rewrite | unsupported |  | A stream holds one file; a changed file is a new stream, made with New Archive. |
| repair | unsupported |  | Damage is reported by kind; recovering the readable part is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | unsupported |  | A stream compresses one file. |
| volumes | unsupported |  | A stream is one file. A byte split of one, such as name.gz.001 or name.gz.aa, opens from any part as the joined file (#84, #1119), and `create --volume-size` writes one where the format is written (#1125). |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | The stream policies in docs/streams.md: no name, time or permissions are stored or applied. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| lzma2 | partial | unsupported |  | Within the decoder's output, input and time budgets, with the memory its window needs. |

### RAR (`rar`)

Epic #6 row: RAR generations/RAR5/new versions/solid/passwords/volumes/recovery. Provider: `rars`. Also: rar5, cbr. Reading, testing and extracting RAR 1.3 to 7, creating RAR 4 and RAR 5 with recovery records and recovery volumes, deleting, renaming and commenting in RAR 1.5 to 5, repairing from a recovery record and rebuilding volumes from recovery volumes (#83). Reading and writing encrypted archives with a session password or one remembered in the system's credential store (#49), and reading and writing volume sets (#84), and editing encrypted archives with it (#402, #507).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The RAR 1.3, RAR 1.5 to 4 and RAR 5 signatures at the start of the file, and a self-extracting RAR: a Windows, Linux or macOS program with a RAR archive in its first 8 MiB, which opens like the archive alone. Up to 32 RAR 1.5 or RAR 5 signatures in the program are tried in order until one starts an archive whose headers check out; a RAR 1.3 one counts only after RAR 1.4's self-extractor marker. A program without such an archive keeps the program diagnosis. |
| list | partial |  | Every generation from RAR 1.3 to 7, solid or not. Legacy names without a Unicode field use the encoding detected across all names and wait for confirmation, as ZIP's do. A volume set opens from any of its volumes (#84). An archive whose headers are encrypted, RAR 5 or RAR 2.9 to 4, opens with the password given for the session; RAR 5 says when the password is wrong, while RAR 4 can only say that the decrypted headers fail their checksum, which damage would also cause. |
| metadata | partial |  | Info shows the version, where a self-extracting archive starts, solid and locked flags, recovery record, comment and each entry's method, dictionary, host, times, attributes, CRC32 or BLAKE2sp and link target. |
| read_stream | partial |  | Preview and Hash decode one file; in a solid archive the files before it are decoded too, as RAR itself does. |
| raw_extract | partial |  | Files and folders, each checked against its CRC32 or BLAKE2sp before it is kept; a solid archive is decoded once for the whole selection. Symbolic links and junctions are created when their target stays inside the destination and refused otherwise; a hard link links to its file and a file copy copies it, or either is decoded from the archive when its file is not extracted. Encrypted files are decrypted with the session's password; without one, extraction asks for it before anything is written. |
| transformed_export | unsupported |  | RAR stores each payload as a file; there is no decoded or converted representation to export. |
| test | partial |  | Decodes every file and checks its CRC32 or BLAKE2sp, going on past a damaged one. An older link, whose target is its data, is checked the same way; a RAR 5 link is verified by its header, whose CRC32 is checked on opening, and a hard link or file copy by the file it names. Encrypted files are tested with the session's password; without one they are reported as needing it, and with a wrong one as such, separately from damage. |
| create | partial |  | New Archive and `create --format rar` write RAR 5 or RAR 4, stored or at RAR's levels Fastest to Best, solid or not; RAR 5 also offers Smallest (`--level smallest`), rars's own level 5, a few percent smaller than Best at several times its time. Each file is read with the ZIP writer's checks, and the archive is decoded and compared with what was read before it is published. Choosing solid RAR 4 warns that libarchive cannot open it (#404). A password, typed twice, encrypts the files and optionally the headers, and the read-back decrypts with it. Several parts in New Archive, or `--volume-size`, writes a volume set instead (#84): RAR 5 names it name.part01.rar on, RAR 4 name.rar, name.r00 on; RAR 4 sets are not encrypted. The whole set is written into a private stage, opened from its first volume with the checks any set gets and decoded, and only then is each volume given its name with an exclusive hard link, or on FAT and exFAT an exclusive rename or a rename over an empty placeholder created under the name, never replacing a file; a volume that cannot be published removes the ones already published, and canceling leaves no volume. Recovery data in New Archive, or `--recovery-record PERCENT` and `--recovery-volumes COUNT|PERCENT%`, adds a recovery record of 1% to 100% (RAR's -rr; each volume of a set gets its own, a RAR 4 set none) and, beside a RAR 5 set, recovery volumes name.part01.rev on (RAR's -rv), written from the staged set and published with it (#83). Headers carry the flags RAR gives them, so RAR 7.23 repairs ArcForge's archives from their records byte for byte and rebuilds their volumes from ArcForge's recovery volumes. |
| rewrite | partial |  | Save and Save As delete and rename entries and folders and set or clear the comment, in RAR 1.5 to 4 and RAR 5. rars writes the whole archive again. The files a non-solid archive keeps keep their packed data, so a save reads and writes about the archive's size once and decodes nothing it keeps (#448); the files of a solid archive are decoded, checked and packed again at the highest level the source used. Times, attributes, host system, comments, links, solid mode, checksum type, the recovery record (RAR 5, RAR 2.9 to 4, or a RAR 2.0 protect header) and quick-open data are kept; the stage is read back and compared with the source before it is published, decoding the files packed again, comparing the headers, coding and packed bytes of the files copied, and checking that the quick-open data repeats each header as written. Before copying, a source with a recovery record is checked against it; when it finds damage, the kept files are decoded and a damaged one refuses the save until the archive is repaired. Without a recovery record the copied files are not checked, and the save says how many. A self-extracting archive keeps its program byte for byte in front of the archive. An encrypted archive is saved with the session's password and stays encrypted as it was: behind encrypted headers, RAR 5 or RAR 2.9 to 4, its headers, files, comment and quick-open data, and a new comment too (#402, #507); behind readable headers, each file that was encrypted, with its own cipher from RAR 1.5's to AES-256, and the comment if it was (#507). A save without the password asks for it; before writing anything it checks that the password opens every encrypted file it keeps, by RAR 5's check value or by decoding a RAR 1.5 to 4 file, refuses a wrong one, and names a file under another password. Turned off for a solid archive with encrypted files whose checksums are BLAKE2sp MACs alone, locked and RAR 1.3 archives, an unreadable archive comment, solid archives with files packed with RAR 7 compression, which a save packs again (a non-solid archive's are copied), files packed with a method ArcForge does not know, a recovery record rars cannot write again such as a RAR 1.5 one, and archives holding something else rars cannot write again. Adding files and new folders are not offered. |
| repair | partial |  | Archive > Repair Archive… and `repair` write a repaired copy of a RAR 2.0 to 7 archive or volume from its recovery record into a new file, as RAR's r does, and check it: repaired again, its record must find nothing left to repair. An archive whose headers are damaged so that it does not open is repaired from the RAR 5 record found in its bytes; Repair… in the open alert starts it. Damage the record does not cover, such as a RAR 2.0 to 4 main header, which RAR cannot repair either, is refused with the reason, as is an archive without a record. Archive > Rebuild Volumes… and `rebuild-volumes` rebuild the missing and damaged volumes of a RAR 3 to 7 set from its recovery volumes (.rev), byte for byte as RAR's rc does, and `check-volumes` says which volumes are missing or damaged (exit 10). Each rebuilt volume is checked against the recovery volumes before any appears. Neither operation changes a file it reads or replaces one, so a damaged volume is rebuilt into another folder; canceling or a failure leaves nothing. Repair and rebuilding read and write a stripe at a time, without a size or time limit; an archive that does not open and a RAR 5 archive that ends at its recovery record are read whole for the repair. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | partial |  | Files encrypted with AES-256 (RAR 5), AES-128 (RAR 2.9 to 4) or the older RAR ciphers are previewed, tested and extracted with the password given once for the session; it is reused for every file of the archive and never guessed. RAR 5's check value refuses a wrong password before any data is decrypted; older versions show it only as a checksum failure. Info shows content encryption apart from header encryption. New RAR 4 and RAR 5 archives are encrypted with a password typed twice or suggested. The desktop remembers a password in the system's credential store when the user chooses to, tries a remembered one once, and forgets one the archive refuses (#49). Save writes them again with that password, each file with its own cipher (#507). |
| header_encryption | partial |  | An archive whose headers are encrypted, RAR 5 or RAR 2.9 to 4, asks for its password when it is opened, or uses a remembered one, and opens with it; New Archive's Encrypt Files and Names writes one. Save keeps them encrypted, RAR 5 (#402) and RAR 2.9 to 4 (#507). |
| solid_streams | partial |  | Solid archives of every generation are decoded once in archive order for an extraction or test; a file read alone decodes the files before it. |
| volumes | partial |  | A volume set, name.part1.rar, name.part2.rar, … or name.rar, name.r00, name.r01, … with a self-extracting first volume or not, opens from any of its volumes. The other volumes are found by name in the opened file's folder; a missing one is named, and nothing else is searched. Each volume is checked before anything is decoded: its recorded number must follow the one before, its kind of set must match, a member it continues must be the one the volume before ended with, and it must not be cut short; the volume that fails is named. A volume that is elsewhere or named otherwise can be chosen: Choose File… in the alert opens the platform's open panel, and the CLI takes `--sidecar NAME=PATH`; a missing part exits 17 and a refused one, such as a link, exits 18. Files split across volumes, encrypted and solid sets preview, test and extract; Info lists the volumes and says which hold each file. A volume set is read only: editing and Save As are turned off. A volume inside another archive is refused with that reason: a set opens only from its own files in a folder. A recovery volume (.rev) is refused as one when opened, RAR 5 by its signature and RAR 3 by its trailer or old-style name with a volume of its set beside it (alone, a RAR 3 one is not an archive, as other .rev files are not), and a missing volume is named; with recovery volumes of its set beside it, Rebuild Volumes… in the alert, or `rebuild-volumes`, rebuilds it from them. Each of these refusals exits 7 in the CLI. New Archive and `create --volume-size` write volume sets. |
| comments | partial |  | Info shows the archive comment, and Save sets or clears it: UTF-8 in RAR 5, ASCII in RAR 1.5 to 4, whose comments record no encoding. |
| metadata_preservation | partial |  | The ZIP extraction policies in docs/zip-browser.md, applied to RAR's modification times and Unix permissions. AppleDouble files (._name) follow the macOS metadata choice of docs/apple-double.md. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | partial |  | Decoded by rars within the extraction output, read and time limits; checked against the entry's CRC32 or BLAKE2sp. |
| rar13 | partial | unsupported |  | RAR 1.3 and 1.4 compression; no current RAR writes it. |
| rar15 | partial | unsupported |  | RAR 1.5 compression; no current RAR writes it. |
| rar20 | partial | unsupported |  | RAR 2.0 compression, with audio and multimedia filters; no current RAR writes it. |
| rar29 | partial | partial |  | RAR 2.9 to 4 compression: LZ with RarVM filters, and PPMd. New RAR 4 archives use it. |
| rar5 | partial | partial | #403 | RAR 5 compression with its x86, ARM and delta filters. New RAR 5 archives use it, with levels tuned to RAR's sizes and times: on the benchmark set levels 3 to 5 take within 1.2 times RAR's time, but at level 3 source code and executables pack about 8% larger than RAR, executables in 1.3 to 1.6 times its time, and on source code levels 4 and 5 take 2.5 to 3 times its CPU time (#403). |
| rar7 | partial | unsupported |  | RAR 7 compression, which official RAR writes only for dictionaries over 4 GiB. Dictionaries up to RAR 7's 64 GiB are read; a file takes the memory its window can hold, at most its dictionary, and a window over 4 GiB is read only once the user allows it, as RAR and UnRAR read one only with -md (#583). A larger dictionary is refused for its entry. Not written: for a 4224 MiB dictionary rars needs 72 GiB of working memory, RAR 10 GiB (#405). |

### AR (`ar`)

Epic #6 row: AR/DEB/CPIO/CPGZ/RPM/XAR. Provider: `container-rs`. Common, GNU, BSD and AIX big archives with duplicate names. GNU thin members require individually chosen sibling files of the recorded size. Directory paths, links and references to other archives are unsupported. AIX big archives with free lists need compaction first. Support for the older AIX small format (<aiaff>) is not planned because its link layout differs and there is no independently verified small-format fixture. Object files are read as files, without interpreting symbols.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | By the signatures !<arch>, !<thin> and <bigaf>. An archive whose first member is debian-binary opens as a DEB, with AR under Open As. A thin archive lists its members before any files are chosen. |
| list | partial |  | Every member in one pass, with no entry, metadata, read or time limit: opening shows how much of the file it has read and stops when canceled. Lengths, offsets, alignment and counts are checked before they are used, and a file damaged after its first member lists what comes before the damage, with a warning. |
| metadata | partial |  | Names from the header, the GNU name table and BSD's names before the data, with which of them; modification time, owner and group IDs and permissions. The symbol table is named in Info and not listed. |
| read_stream | partial |  | Preview and Hash read the member. In a compressed part, the part is decoded from its start to the member, within the preview's read and time limits; a member whose earlier data is over the automatic preview's budget waits for Load Preview. Hash gives the SHA-256 of a member the archive records no check for, marked unconfirmed. |
| raw_extract | partial |  | Files, folders, symbolic links and hard links, through the shared placement, link and collision policy; a path outside the destination is left out and two entries with one path stay two entries. In a DEB, an RPM and a CPIO that starts Linux, a link to an absolute path is written as a relative link to the same place in the destination. Each compressed part is decoded once. Device files, FIFOs and entries without their data are skipped and reported. Package scripts are written as text files and nothing runs them. |
| transformed_export | unsupported |  | The members are files already; there is no decoded representation to export. |
| test | partial |  | Reads every member and checks the headers. AR records no check of the data, so every member is reported unverified. |
| create | unsupported |  | Read only: TAR, which ArcForge writes, holds the same files with more of their metadata. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Damage is reported; writing a repaired file is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | unsupported |  | Independent stored members, in link order for AIX big archives. |
| volumes | unsupported |  | The format is one file. A byte split of one opens from any part as the joined file (#84). |
| comments | unsupported |  | AR has no comments. |
| metadata_preservation | partial |  | Files get their modification times and permissions, as for TAR. Owners, capabilities, extended attributes and the set-ID and sticky bits are shown or named and never applied; docs/packages.md lists them. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Members are stored as they are. |

### CPIO (`cpio`)

Epic #6 row: AR/DEB/CPIO/CPGZ/RPM/XAR. Provider: `container-rs`. All archives of a file that has several, one after the other, as an image that starts Linux does, also when only some of them are compressed. The last file with a path is extracted, and data after the archives that is no CPIO gives a warning. See [Packages](packages.md#images-that-start-linux).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | By a valid header: new ASCII, with and without sums, portable ASCII, and old binary in both byte orders. A compressed stream whose decoded start is one opens as the CPIO, with the stream under Open As; .cpgz is CPIO in gzip. |
| list | partial |  | Every member in one pass, with no entry, metadata, read or time limit: opening shows how much of the file it has read and stops when canceled. Lengths, offsets, alignment and counts are checked before they are used, and a file damaged after its first member lists what comes before the damage, with a warning. |
| metadata | partial |  | Names, modification times, owner and group IDs, permissions, device numbers and hard links, and which header each member has. |
| read_stream | partial |  | Preview and Hash read the member. In a compressed part, the part is decoded from its start to the member, within the preview's read and time limits; a member whose earlier data is over the automatic preview's budget waits for Load Preview. Hash gives the SHA-256 of a member the archive records no check for, marked unconfirmed. |
| raw_extract | partial |  | Files, folders, symbolic links and hard links, through the shared placement, link and collision policy; a path outside the destination is left out and two entries with one path stay two entries. In a DEB, an RPM and a CPIO that starts Linux, a link to an absolute path is written as a relative link to the same place in the destination. Each compressed part is decoded once. Device files, FIFOs and entries without their data are skipped and reported. Package scripts are written as text files and nothing runs them. |
| transformed_export | unsupported |  | The members are files already; there is no decoded representation to export. |
| test | partial |  | Reads every member and checks headers and sizes. The crc format records the sum of each file's bytes, which is compared, and a compressed CPIO is verified by its stream's own check. Other members are reported unverified. |
| create | unsupported |  | Read only: TAR, which ArcForge writes, holds the same files with more of their metadata. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Damage is reported; writing a repaired file is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | partial |  | A compressed CPIO is one stream: members asked for in archive order are read in one pass, and a member before the current one decodes the stream again from its start. |
| volumes | unsupported |  | The format is one file. A byte split of one opens from any part as the joined file (#84). |
| comments | unsupported |  | CPIO has no comments. |
| metadata_preservation | partial |  | Files get their modification times and permissions, as for TAR. Owners, capabilities, extended attributes and the set-ID and sticky bits are shown or named and never applied; docs/packages.md lists them. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | No compression around the CPIO. |
| deflate | partial | unsupported |  | gzip or zlib around the CPIO. |
| bzip2 | partial | unsupported |  | bzip2 around the CPIO. |
| lzma2 | partial | unsupported |  | XZ around the CPIO. |
| lzma | partial | unsupported |  | lzip or .lzma around the CPIO. |
| zstd | partial | unsupported |  | Zstandard around the CPIO. |
| brotli | partial | unsupported |  | Brotli around the CPIO, with a .br name. |
| lz4 | partial | unsupported |  | LZ4 around the CPIO, as in the images that start Linux. |
| lzo | partial | unsupported |  | lzop around the CPIO, as in the images that start Linux. |
| lzw | partial | unsupported |  | Unix compress around the CPIO. |
| lzss | partial | unsupported |  | SZDD around the CPIO. |

### Apple Archive (`aar`)

Epic #6 row: AR/DEB/CPIO/CPGZ/RPM/XAR. Provider: `container-rs`. Read-only. LZFSE and LZ4 compressed chunks can expand to 64 MiB each. Encrypted archives, patches, data-free manifests and LZFSE v1 blocks are unsupported. Devices are never created. Links follow the extraction policy.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | AA01 and YAA1 headers, or an Apple compression frame followed by Apple Archive headers. A filename alone is insufficient. |
| list | partial |  | One pass checks the headers and ranges under the operation limits. A malformed or cut archive fails to open. |
| metadata | partial |  | UTF-8 paths, type, link target, mode, owner and group IDs, data length and modification time. Auxiliary blobs are skipped by length. |
| read_stream | partial |  | Preview and Hash read the member. In a compressed part, the part is decoded from its start to the member, within the preview's read and time limits; a member whose earlier data is over the automatic preview's budget waits for Load Preview. Hash gives the SHA-256 of a member the archive records no check for, marked unconfirmed. |
| raw_extract | partial |  | Files, folders, symbolic links and hard links, through the shared placement, link and collision policy; a path outside the destination is left out and two entries with one path stay two entries. In a DEB, an RPM and a CPIO that starts Linux, a link to an absolute path is written as a relative link to the same place in the destination. Each compressed part is decoded once. Device files, FIFOs and entries without their data are skipped and reported. Package scripts are written as text files and nothing runs them. |
| transformed_export | unsupported |  | The members are files already; there is no decoded representation to export. |
| test | partial |  | Reads files and compares all recorded POSIX cksum, SHA-1, SHA-256, SHA-384 and SHA-512 values. Files without a digest or a verified covering stream remain unverified. |
| create | unsupported |  | Read only: TAR, which ArcForge writes, holds the same files with more of their metadata. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Damage is reported; writing a repaired file is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Encrypted Apple Archives are unsupported. |
| header_encryption | unsupported |  | Encrypted Apple Archives are unsupported. |
| solid_streams | partial |  | A compressed archive is read in order. Going back starts a new decoder. |
| volumes | unsupported |  | The format is one file. A byte split of one opens from any part as the joined file (#84). |
| comments | unsupported |  | No editable archive comment. |
| metadata_preservation | partial |  | Files get their modification times and permissions, as for TAR. Owners, capabilities, extended attributes and the set-ID and sticky bits are shown or named and never applied; docs/packages.md lists them. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Plain headers and raw chunks. |
| deflate | partial | unsupported |  | Zlib in pbzz. |
| lzma2 | partial | unsupported |  | XZ in pbzx, as aa -a lzma writes. |
| lzfse | partial | unsupported |  | LZFSE v2, LZVN and literal blocks in pbze or pbzx. |
| lz4 | partial | unsupported |  | Apple LZ4 frames in pbz4. |

### XAR (`xar`)

Epic #6 row: AR/DEB/CPIO/CPGZ/RPM/XAR. Provider: `container-rs`. Format version 1. An encoding of another name is listed and its member refused by name.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | By the signature xar!. An archive with PackageInfo or Distribution at its top, or PackageInfo in a top folder, opens as a PKG, with XAR under Open As. |
| list | partial |  | Every member in one pass, with no entry, metadata, read or time limit: opening shows how much of the file it has read and stops when canceled. Lengths, offsets, alignment and counts are checked before they are used, and a file damaged after its first member lists what comes before the damage, with a warning. |
| metadata | partial |  | Names, modification times, owners and groups, permissions, device numbers, links and the encoding of each member from the table of contents; extended attributes are named. |
| read_stream | partial |  | Preview and Hash read the member. In a compressed part, the part is decoded from its start to the member, within the preview's read and time limits; a member whose earlier data is over the automatic preview's budget waits for Load Preview. Hash gives the SHA-256 of a member the archive records no check for, marked unconfirmed. |
| raw_extract | partial |  | Files, folders, symbolic links and hard links, through the shared placement, link and collision policy; a path outside the destination is left out and two entries with one path stay two entries. In a DEB, an RPM and a CPIO that starts Linux, a link to an absolute path is written as a relative link to the same place in the destination. Each compressed part is decoded once. Device files, FIFOs and entries without their data are skipped and reported. Package scripts are written as text files and nothing runs them. |
| transformed_export | unsupported |  | The members are files already; there is no decoded representation to export. |
| test | partial |  | The table of contents must match its checksum before anything is listed. Each member is compared with the SHA-1, SHA-256, SHA-512 or MD5 the table records for it. |
| create | unsupported |  | Read only: TAR, which ArcForge writes, holds the same files with more of their metadata. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Damage is reported; writing a repaired file is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | unsupported |  | Each member is compressed on its own. |
| volumes | unsupported |  | The format is one file. A byte split of one opens from any part as the joined file (#84). |
| comments | unsupported |  | XAR has no comments. |
| metadata_preservation | partial |  | Files get their modification times and permissions, as for TAR. Owners, capabilities, extended attributes and the set-ID and sticky bits are shown or named and never applied; docs/packages.md lists them. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Members stored as they are. |
| deflate | partial | unsupported |  | The gzip encoding, which holds zlib data. |
| bzip2 | partial | unsupported |  | The bzip2 encoding. |
| lzma | partial | unsupported |  | The lzma encoding; XZ data under that name is read too. |
| lzma2 | partial | unsupported |  | The xz encoding. |

### DEB (`deb`)

Epic #6 row: AR/DEB/CPIO/CPGZ/RPM/XAR. Provider: `package-rs`. Also: udeb. The installed files are at the top and the package's own files in Package Data. Nothing installs, and no script runs. Dependencies are text.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | By the ar signature with debian-binary as the first member, or by the version line of the format before 2.0. Open As AR shows the members as they are. |
| list | partial |  | Every member in one pass, with no entry, metadata, read or time limit: opening shows how much of the file it has read and stops when canceled. Lengths, offsets, alignment and counts are checked before they are used, and a file damaged after its first member lists what comes before the damage, with a warning. |
| metadata | partial |  | The fields of the control file as data: name, version, architecture, description, maintainer, dependencies and others, and the names of the scripts. A signature member is reported as present or absent and is never checked, so neither opening nor testing says who made the package. |
| read_stream | partial |  | Preview and Hash read the member. In a compressed part, the part is decoded from its start to the member, within the preview's read and time limits; a member whose earlier data is over the automatic preview's budget waits for Load Preview. Hash gives the SHA-256 of a member the archive records no check for, marked unconfirmed. |
| raw_extract | partial |  | Files, folders, symbolic links and hard links, through the shared placement, link and collision policy; a path outside the destination is left out and two entries with one path stay two entries. In a DEB, an RPM and a CPIO that starts Linux, a link to an absolute path is written as a relative link to the same place in the destination. Each compressed part is decoded once. Device files, FIFOs and entries without their data are skipped and reported. Package scripts are written as text files and nothing runs them. |
| transformed_export | unsupported |  | The members are files already; there is no decoded representation to export. |
| test | partial |  | Reads both members to their end and compares the check of their compression. Installed files are also compared with the package's md5sums list, which is all that a stored or .lzma member has. |
| create | unsupported |  | Read only: a package is made by its system's own tools, which fill in what its package manager checks. |
| rewrite | unsupported |  | Read only: a changed package would no longer match its signature and its package manager's checks. |
| repair | unsupported |  | Damage is reported; writing a repaired file is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | partial |  | The control and the data member are one stream each, decoded in archive order. |
| volumes | unsupported |  | The format is one file. A byte split of one opens from any part as the joined file (#84). |
| comments | unsupported |  | DEB has no comments; the description is shown in Info. |
| metadata_preservation | partial |  | Files get their modification times and permissions, as for TAR. Owners, capabilities, extended attributes and the set-ID and sticky bits are shown or named and never applied; docs/packages.md lists them. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | control.tar and data.tar. |
| deflate | partial | unsupported |  | gzip members. |
| bzip2 | partial | unsupported |  | A bzip2 data member. |
| lzma | partial | unsupported |  | An .lzma data member. |
| lzma2 | partial | unsupported |  | XZ members. |
| zstd | partial | unsupported |  | Zstandard members, as Ubuntu writes. |

### RPM (`rpm`)

Epic #6 row: AR/DEB/CPIO/CPGZ/RPM/XAR. Provider: `package-rs`. Also: srpm. Payloads in CPIO, with names in it or in the header alone. A delta RPM or an unknown compressor still lists files from the header and explains why their content is unavailable. Reconstructing deltas is not planned because it requires the exact installed base package, which ArcForge does not consult. Nothing installs, and no script runs.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | By the signature of the RPM lead. Versions 3, 4 and 6 of the format, binary and source packages. |
| list | partial |  | Every member in one pass, with no entry, metadata, read or time limit: opening shows how much of the file it has read and stops when canceled. Lengths, offsets, alignment and counts are checked before they are used, and a file damaged after its first member lists what comes before the damage, with a warning. |
| metadata | partial |  | The header as data: name, version, architecture, summary, license, build host and time, digests and scripts, and each file's owner, permissions and flags; a file that the package only names is counted and not listed. A signature is reported as present or absent and is never checked, so neither opening nor testing says who made the package. |
| read_stream | partial |  | Preview and Hash read the member. In a compressed part, the part is decoded from its start to the member, within the preview's read and time limits; a member whose earlier data is over the automatic preview's budget waits for Load Preview. Hash gives the SHA-256 of a member the archive records no check for, marked unconfirmed. |
| raw_extract | partial |  | Files, folders, symbolic links and hard links, through the shared placement, link and collision policy; a path outside the destination is left out and two entries with one path stay two entries. In a DEB, an RPM and a CPIO that starts Linux, a link to an absolute path is written as a relative link to the same place in the destination. Each compressed part is decoded once. Device files, FIFOs and entries without their data are skipped and reported. Package scripts are written as text files and nothing runs them. |
| transformed_export | unsupported |  | The members are files already; there is no decoded representation to export. |
| test | partial |  | When a package opens, every recorded SHA-1, SHA-256 or SHA3-256 header digest must match. ArcForge checks the stored and decoded payload against the recorded SHA-256, SHA-512 and SHA3-256 digests, and separately checks any MD5 of the header and payload. The report names any unsupported payload digest algorithm. A mismatch in any check is damage. Each file is compared with the digest in the header. Signatures are not verified. |
| create | unsupported |  | Read only: a package is made by its system's own tools, which fill in what its package manager checks. |
| rewrite | unsupported |  | Read only: a changed package would no longer match its signature and its package manager's checks. |
| repair | unsupported |  | Damage is reported; writing a repaired file is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | partial |  | The payload is one stream: files asked for in archive order are read in one pass. |
| volumes | unsupported |  | The format is one file. A byte split of one opens from any part as the joined file (#84). |
| comments | unsupported |  | RPM has no comments; the description is shown in Info. |
| metadata_preservation | partial |  | Files get their modification times and permissions, as for TAR. Owners, capabilities, extended attributes and the set-ID and sticky bits are shown or named and never applied; docs/packages.md lists them. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | A payload without compression. |
| deflate | partial | unsupported |  | A gzip payload. |
| bzip2 | partial | unsupported |  | A bzip2 payload. |
| lzma | partial | unsupported |  | An lzma payload. |
| lzma2 | partial | unsupported |  | An XZ payload. |
| zstd | partial | unsupported |  | A Zstandard payload. |

### PKG (`pkg`)

Epic #6 row: AR/DEB/CPIO/CPGZ/RPM/XAR. Provider: `package-rs`. Also: mpkg. Flat component and product packages. The files are shown where they would be installed and the package's own files in Package Data. CPIO and Apple Archive payloads expand into their files. The older package that is a folder is not a file to open. Nothing installs, and no script runs.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | By the XAR signature and PackageInfo or Distribution in its table of contents. Open As XAR shows the members as they are. |
| list | partial |  | Every member in one pass, with no entry, metadata, read or time limit: opening shows how much of the file it has read and stops when canceled. Lengths, offsets, alignment and counts are checked before they are used, and a file damaged after its first member lists what comes before the damage, with a warning. |
| metadata | partial |  | Identifier, version, title, install location, installed size and the components of a product, from PackageInfo and Distribution, and the names of the scripts. A signature is reported as present or absent and is never checked, so neither opening nor testing says who made the package. |
| read_stream | partial |  | Preview and Hash read the member. In a compressed part, the part is decoded from its start to the member, within the preview's read and time limits; a member whose earlier data is over the automatic preview's budget waits for Load Preview. Hash gives the SHA-256 of a member the archive records no check for, marked unconfirmed. |
| raw_extract | partial |  | Files, folders, symbolic links and hard links, through the shared placement, link and collision policy; a path outside the destination is left out and two entries with one path stay two entries. In a DEB, an RPM and a CPIO that starts Linux, a link to an absolute path is written as a relative link to the same place in the destination. Each compressed part is decoded once. Device files, FIFOs and entries without their data are skipped and reported. Package scripts are written as text files and nothing runs them. |
| transformed_export | unsupported |  | The members are files already; there is no decoded representation to export. |
| test | partial |  | Every member is compared with its checksum in the table of contents, the payloads when the package opens and again to their end in a test. |
| create | unsupported |  | Read only: a package is made by its system's own tools, which fill in what its package manager checks. |
| rewrite | unsupported |  | Read only: a changed package would no longer match its signature and its package manager's checks. |
| repair | unsupported |  | Damage is reported; writing a repaired file is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | partial |  | A component's payload is one stream, decoded in archive order. |
| volumes | unsupported |  | The format is one file. A byte split of one opens from any part as the joined file (#84). |
| comments | unsupported |  | PKG has no comments. |
| metadata_preservation | partial |  | Files get their modification times and permissions, as for TAR. Owners, capabilities, extended attributes and the set-ID and sticky bits are shown or named and never applied; docs/packages.md lists them. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Members stored as they are. |
| deflate | partial | unsupported |  | A gzip payload, and the XAR's gzip encoding. |
| bzip2 | partial | unsupported |  | The XAR's bzip2 encoding. |
| lzma | partial | unsupported |  | The XAR's lzma encoding. |
| lzma2 | partial | unsupported |  | A payload in pbzx chunks, as pkgbuild --compression latest writes. |
| lzfse | partial | unsupported |  | LZFSE v2 or LZVN in an Apple Archive payload. |
| lz4 | partial | unsupported |  | Apple LZ4 in an Apple Archive payload. |

### Microsoft Cabinet (`cab`)

Epic #6 row: CAB None/MSZIP/LZX/Quantum, cabinet sets. Provider: `cab-rs`. Microsoft cabinets and cabinet sets; see [CAB support](cab.md). [InstallShield cabinets](installshield.md) are another format, and the cabinets inside an MSI package are read through the MSI record (#90).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The MSCF signature followed by four zero bytes, also behind a Windows, DOS or Linux program and in the CABINET resource of an IExpress setup (#1119). An InstallShield cabinet, which starts with ISc(, is [another format](installshield.md). |
| list | partial |  | Every file of a cabinet or of its set, with no entry, metadata, read or time limit: opening shows its progress and stops when canceled. Counts, offsets and sizes are checked against the cabinet's length before they are used; the files of a cabinet damaged after its records are listed, and those past the damage fail when read. |
| metadata | partial |  | Names, UTF-8 where a file's attributes say so, sizes, MS-DOS times, attributes, each file's folder and method, the cabinets of a set and their reserved space. An Authenticode signature is reported as present and never checked, so neither opening nor testing says who signed the cabinet. |
| read_stream | partial |  | Stored, MSZIP, LZX and Quantum folders, LZX with windows of 32 KiB to 2 MiB and Quantum with windows of 1 KiB to 2 MiB. A file in a stored folder reads its own blocks; one in a compressed folder is decoded from the folder's start, within the preview's read, memory and time limits. Each block checksum the cabinet records is compared as the block is read. |
| raw_extract | partial |  | Files through the shared placement and collision policy: a path outside the destination is refused, and two files of one name stay two entries, and an extraction to one folder gives the second a new name. Each folder is decoded once, in archive order. Attributes are shown and not applied. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Decodes every file and compares the checksum of every data block that records one; a file in blocks without a checksum is reported unverified. A cabinet records no checksum of decoded data. |
| create | partial |  | Writes one cabinet with stored files. The staged file is checked against the selected inputs before publishing. Parent paths imply folders, and empty folders are refused. |
| rewrite | unsupported |  | Rewriting is unavailable: a changed cabinet would lose its Authenticode signature, and an installer would no longer find it in its set. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | partial |  | A compressed folder is one stream for its files: a test or an extraction decodes it once from its start, a preview up to the file. |
| volumes | partial |  | A cabinet set opens from any of its cabinets: the others are found through the names each cabinet records, in the same folder, or chosen with Choose File… or `--sidecar`, and a missing cabinet or one of another set, place or method is named. A file that continues across cabinets reads as one. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Times can be restored. They have no time zone and are taken for the local time of this computer. Attributes are shown and not applied. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | partial |  | Blocks stored as they are. |
| mszip | partial | unsupported |  | Deflate blocks of at most 32 KiB, each with the 32 KiB of data before it as its history. |
| lzx | partial | unsupported |  | Windows of 2^15 to 2^21 bytes, decoded by the lzxd crate; damaged data is reported, never a crash. |
| quantum | partial | unsupported |  | Windows of 2^10 to 2^21 bytes, decoded by ArcForge's own decoder, written from a public description of the format; damaged data is reported, never a crash. ArcForge does not write Quantum. |

### Windows image (`wim`)

Epic #6 row: WIM/split WIM/ESD/solid variants; Numbered raw byte splits/native ZIP/7z/RAR/SFX volumes. Provider: `wim-rs`. WIM, split WIM and ESD files, without mounting them and without Windows or administrator rights; see [Windows images](wim.md). Virtual disks with Windows on them are disk images.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The MSWIM signature, of an image file, a part of a split one or an ESD file. A pipable image, a layout of wimlib, is named and refused. |
| list | partial |  | The files of one image at the top, or a folder for each of several images, named by number and name. No entry, metadata, read or time limit in work the user starts: opening shows its progress and stops when canceled. Every size, offset and count is checked against the file before it is used, and a list of files that leads back to itself is refused. An image whose metadata is damaged is named, and the others are listed. |
| metadata | partial |  | For the file: the images with their names and editions, compression, parts, identifier and integrity table. For an entry: times, attributes, short name, owner, group and number of access rules, alternate data streams, hard links, reparse point, SHA-1 and how its data is stored. |
| read_stream | partial |  | Stored, XPRESS, LZX and LZMS data, alone or in solid resources, decoded a chunk at a time and compared with its SHA-1. A file in solid data needs the chunk around it, 64 MiB in an ESD file, within the preview's read, memory and time limits. |
| raw_extract | partial |  | Files through the shared placement and collision policy, in the order of solid data. No privilege or mounting is needed, and none is used: security descriptors, attributes, short names and alternate data streams are shown and not applied. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Decodes the data of every file and alternate data stream and compares its SHA-1. The metadata of every image is compared when the file opens. The integrity table, which covers the file as stored, is not compared. |
| create | partial |  | Writes a WIM with one image: LZX, XPRESS or stored data in chunks of 32 KiB, equal files stored once, and an integrity table. The new file is read back and compared with the selected inputs before it is published. |
| rewrite | partial |  | Deletes, renames, adds and replaces files and makes folders inside the images of a WIM in one file with stored, XPRESS or LZX data. Kept data and the other images are copied as they are stored. A split, solid or LZMS file, one marked read-only and one with damage is read only, and the images themselves cannot be added, removed or renamed. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The encrypted ESD files of Windows Update are named and refused: their key is not in the file. A file encrypted by EFS is listed and left out of an extraction. |
| header_encryption | unsupported |  | The format has no encryption of its own. |
| solid_streams | partial |  | Solid resources, as ESD files have them, are read and not written. Files are listed in the order of their data, so a test or an extraction decodes each chunk once. |
| volumes | partial |  | A split image (name.swm, name2.swm, …) opens from any of its parts: the others are found by name beside it, or chosen with Choose File… or `--sidecar`. A missing part, and one of another image or place, is named. Split images are read and not written. |
| comments | unsupported |  | The format has no comments; an image's description is shown in Info. |
| metadata_preservation | partial |  | Extraction restores modification times when asked, makes hard links again, and makes symbolic links and junctions whose target stays inside the destination. It reports the others, other reparse points and EFS files as left out. A save keeps the times, attributes, security descriptors, alternate data streams, hard links and reparse points of what it keeps; a renamed file loses its short name. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | partial |  | Data stored as it is, also chunk by chunk where compression did not make it smaller. |
| xpress | partial | partial |  | XPRESS with Huffman codes, in chunks of 4 to 64 KiB. A new file has chunks of 32 KiB; an edited one keeps its own. |
| lzx | partial | partial |  | LZX in chunks of 32 KiB to 2 MiB. A new file has chunks of 32 KiB; an edited one keeps its own. |
| lzms | partial | unsupported |  | LZMS in chunks of 32 KiB to 1 GiB, within the memory allowed. |

### LHA archive (`lha`)

Epic #6 row: LHA/LZH/ARJ/CHM/HXS. Provider: `lha-rs`. Archives of LHA, LArc, PMarc, LHARK and MacLHA. Methods `-lh2-`, `-lh3-` and unknown ones are named and not read. See [LHA archives](lha.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Member headers of LHA, LArc and PMarc at the start of the file, levels 0 through 3. PMarc and unknown methods need a matching header checksum. A self-extracting program opens like the archive in it. |
| list | partial |  | LHA, LZH, LZS and PMA, read in process without a temporary copy. MS-DOS and Windows names default to code page 932, Mac names to that or Mac Roman. Other names are read as UTF-8, or else as code page 437 until another encoding is chosen. A file of MacLHA is its data fork, with a `._` item for the rest. |
| metadata | partial |  | Original names and sizes, compression method, header level, CRC-16, comments, timestamps, Unix modes, numeric user and group IDs, link targets and Finder information when present. |
| read_stream | partial |  | Read, preview and hash one member at a time. Check its decoded length and CRC-16 before reporting success. A file whose method is not read is listed, and the others stay usable. |
| raw_extract | partial |  | Files, folders and symbolic links through the shared placement, link and collision policy. |
| transformed_export | unsupported |  | LHA stores each member's bytes; there is no other representation to export. |
| test | partial |  | Read each selected member again and verify its decoded length and CRC-16. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Damaged files are not repaired. The others can be read. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | LHA has no encryption. |
| header_encryption | unsupported |  | LHA has no encryption. |
| solid_streams | unsupported |  | Each member is compressed on its own. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The comment of a file is shown in the inspector, in the encoding of its name. It cannot be edited. LHA has no comment for the archive. |
| metadata_preservation | partial |  | Files get their modification times and permissions, as for TAR. Owners are shown and never applied. On macOS, extraction gives a file of MacLHA its resource fork and Finder information; elsewhere they can be kept as a ._name file. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| lh0 | partial | unsupported |  | Stored. |
| lh1 | partial | unsupported |  | LZHUF with adaptive codes and a 4 KiB window, decoded by delharc. |
| lh4 | partial | unsupported |  | LZHUFF with a 4 KiB window, decoded by delharc. |
| lh5 | partial | unsupported |  | LZHUFF with an 8 KiB window, decoded by delharc. |
| lh6 | partial | unsupported |  | LZHUFF with a 32 KiB window, decoded by delharc. |
| lh7 | partial | unsupported |  | LZHUFF with a 64 KiB window, decoded by delharc. |
| lhx | partial | unsupported |  | LZHUFF with a 512 KiB window, decoded by delharc. |
| lhark | partial | unsupported |  | LHARK's own method, which its files call -lh7-, decoded by ArcForge. The CRC-16 decides which of the two a file has. |
| lzs | partial | unsupported |  | Early LArc, with a 2 KiB window, decoded by delharc. |
| larc-lz4 | partial | unsupported |  | -lz4- of LArc, stored. This is not the LZ4 of other formats. |
| lz5 | partial | unsupported |  | LArc 3, with a 4 KiB window, decoded by delharc. |
| pm0 | partial | unsupported |  | PMarc, stored. |
| pm1 | partial | unsupported |  | PMarc 1, with a 16 KiB window, decoded by delharc. |
| pm2 | partial | unsupported |  | PMarc 2, with an 8 KiB window, decoded by delharc. |

### ARJ (`arj`)

Epic #6 row: LHA/LZH/ARJ/CHM/HXS. Provider: `arj-rs`. Archives in one file, in volumes or after a program. Files encrypted with GOST and chapters are listed as open work in the [research](research/legacy-archives.md). See [ARJ archives](arj.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | A main header whose size and CRC-32 are right, at the start of the file or after the program of a self-extracting archive. |
| list | partial |  | Files and folders from their headers, each compared with its CRC-32. Names have no recorded encoding, so the user can choose one. A list that ends at damage says so. The files of all chapters are in one list. |
| metadata | partial |  | Sizes, methods, CRC-32, times, DOS attributes or Unix permissions, the host system, the version of ARJ, the volumes and the comments. Extended headers are counted and not read. |
| read_stream | partial |  | Methods 0 to 4, one file at a time, each compared with its size and CRC-32. A text file keeps its line ends as stored. |
| raw_extract | partial |  | Files and folders through the shared placement and collision policy. A file that is not read is left out and reported. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Read each selected file and compare its size and CRC-32. An archive cut off or damaged after its last listed file is reported as damaged. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | partial |  | A garbled (encrypted) file is read with the password given once for the session. ARJ has no value to check a password with, so a wrong one shows as a file that does not match its CRC-32. A file encrypted with GOST is named and not read. |
| header_encryption | unsupported |  | ARJ headers are never encrypted. |
| solid_streams | unsupported |  | Each file is compressed on its own. |
| volumes | partial |  | Sets named .arj, .a01 to .a99, then .100, opened from any volume. A split file is joined, and each part is compared with its CRC-32. A volume that is missing or of another set is named, and the files that do not need it are read. Volumes are not written. |
| comments | unsupported |  | The comments of the archive and of its files are shown, as text when they are ASCII or UTF-8 and as bytes otherwise. They cannot be edited. |
| metadata_preservation | partial |  | Files get their modification times and, from Unix programs, permissions, as for TAR. DOS times have no time zone and are taken for the local time of this computer. DOS attributes are shown. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Method 0. |
| arj1 | partial | unsupported |  | Method 1, Huffman codes. |
| arj2 | partial | unsupported |  | Method 2, Huffman codes. |
| arj3 | partial | unsupported |  | Method 3, Huffman codes. |
| arj4 | partial | unsupported |  | Method 4, without Huffman codes. |

### Compiled HTML Help (`chm`)

Epic #6 row: LHA/LZH/ARJ/CHM/HXS. Provider: `chm-rs`. Read-only. The table of contents, the index and links between pages are not used. HXS is another container with its own record. See [CHM help files](chm.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The ITSF signature and a version number at the start. Versions 2 and 3 are read; another version is refused by name. |
| list | partial |  | Pages, pictures and other files in folders, with UTF-8 names. The streams of the help viewer are counted and not listed. Files on a page of the list that no other page leads to are listed and reported as damage. |
| metadata | partial |  | Sizes, the title, the first page, the program that wrote the file and its language. The format has no dates, permissions or comments. |
| read_stream | partial |  | Stored and LZX files. A compressed file is read from the last point in front of it where the decoder starts anew. |
| raw_extract | partial |  | Files and folders through the shared placement and collision policy. A file that is not read is left out and reported. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Decode each selected file. The format has no checksum, and the report says so. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | partial |  | All compressed files share one LZX stream, which starts anew at fixed points. Damage affects the files up to the next one. |
| volumes | unsupported |  | A help file is one file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data, which is all that the format has. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Section 0. |
| lzx | partial | unsupported |  | Section 1, one LZX stream with a reset table. |

### Windows program resources (`pe`)

Epic #6 row: PE EXE/DLL/SYS sections/resource tree/overlay; SFX and embedded archive alternate views. Provider: `object-views-rs`. Also: exe, dll, sys, sfx. Standard PE images, with checked embedded ZIP windows under Open As. Signed and unsigned images stay read-only. See [Object files](object-files.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | PE32 and PE32+ signatures at the position specified by the DOS header. |
| list | partial |  | Sections, overlay and resources by type, name or ID, and language. |
| metadata | partial |  | Record identities, physical offsets and resource languages and conversion inputs. No signature validation. |
| read_stream | partial |  | Preview and hash the selected view without starting the program. |
| raw_extract | partial |  | Export the stored bytes. Repeated names keep separate entry IDs and share the output collision rules. |
| transformed_export | partial |  | Separate ICO, CUR, BMP, numbered strings and fixed version fields with the original resource IDs. |
| test | partial |  | Check structure and lengths and read the payloads. There is no per-section integrity claim. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Raw section and resource bytes. |

### ELF, Mach-O, COFF and TE sections (`object-files`)

Epic #6 row: ELF/Mach-O universal/COFF/TE. Provider: `object-views-rs`. Also: elf, mach-o, coff, te. Ordinary section tables only. No linking, disassembly or reconstruction of loadable files. See [Object files](object-files.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | ELF and Mach-O headers, standard COFF objects and UEFI terse images. |
| list | partial |  | File-backed sections, with separate roots for the slices of a universal binary. |
| metadata | partial |  | Record identities, physical offsets and section identifiers. No signature validation. |
| read_stream | partial |  | Preview and hash the selected view without starting the program. |
| raw_extract | partial |  | Export the stored bytes. Repeated names keep separate entry IDs and share the output collision rules. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Check structure and lengths and read the payloads. There is no per-section integrity claim. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Raw section and resource bytes. |

### Windows Installer database or merge module (`msi`)

Epic #6 row: MSI/MSM tables and logical payload tree. Provider: `compound-rs`. Static MSI and MSM reading only. See [Windows Installer](compound-storage.md#windows-installer).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The compound file signature and Windows Installer database class ID. The file extension does not determine the format. |
| list | partial |  | Files by target path from the Directory, Component, File and Media tables, alongside raw structured storage. A merge module uses MergeModule.CABinet. |
| metadata | partial |  | Synthetic JSON views of the Registry, ServiceInstall, Environment, Shortcut and CustomAction tables identify their source. No installation code runs. |
| read_stream | partial |  | Embedded and neighboring cabinets, explicitly chosen loose files and the original compound streams. Missing sources are identified per file. |
| raw_extract | partial |  | Static payloads, original streams and labeled table views are separate selections. Target names use long names. Installation properties and transforms are not applied. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Check table links, storage, media, decoded lengths and any cabinet block checksums. No installer signature verification. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | No encrypted payloads. |
| header_encryption | unsupported |  | No encrypted tables. |
| solid_streams | partial |  | Cabinet files can share compressed folders. |
| volumes | unsupported |  | Individual media cabinets only. Split cabinets are not joined. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Original raw streams and target names remain available. No registry, service or permission changes are applied. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Compound streams, cabinet blocks and loose files. |
| mszip | partial | unsupported |  | MSZIP blocks in a single media cabinet. |
| lzx | partial | unsupported |  | LZX folders in a single media cabinet. |
| quantum | partial | unsupported |  | Quantum folders in a single media cabinet. |

### NSIS installer (`nsis`)

Epic #6 row: NSIS. Provider: `package-rs`. The script is read and never run, so folders that only the installer knows keep the name of their variable. Unicode builds of NSIS 2 and changed builds with another header layout are named and not read. See [Installer files](installer-files.md#nsis).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The Nullsoft first header at the end of a PE image. Open As keeps the enclosing program available. |
| list | partial |  | Every data block of NSIS 3 installers, Unicode and ANSI, and of ANSI ones of NSIS 2, with the paths from the file records. The header and data without a record are under Installer data. |
| metadata | partial |  | Paths with their variables, dates, languages, the instruction offset in Header.bin and the data block. Names in ANSI installers can be read in another encoding. |
| read_stream | partial |  | Read individual file contents or the decoded header. Solid blocks decode from the beginning. |
| raw_extract | partial |  | Copy the file data by entry ID without running the setup program. The uninstaller is put together from the program and its data. Duplicate destinations stay distinct. |
| transformed_export | unsupported |  | No original script recovery. |
| test | partial |  | Check the installer CRC32 on open, if there is one, complete data frames and file offsets. There is no separate per-file checksum. |
| create | unsupported |  | Read only: a package is made by its system's own tools, which fill in what its package manager checks. |
| rewrite | unsupported |  | Read only: a changed package would no longer match its signature and its package manager's checks. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Encrypted files are not offered. |
| header_encryption | unsupported |  | No encrypted headers. |
| solid_streams | partial |  | Frames can share one compressed stream. A later file requires decoding its prefix. |
| volumes | unsupported |  | Only a self-contained setup file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Static relative paths and file content only. No installer actions or permission changes. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Uncompressed blocks. |
| deflate | partial | unsupported |  | NSIS zlib, per block and solid. |
| bzip2 | partial | unsupported |  | NSIS bzip2, which has no checksums, per block and solid. |
| lzma | partial | unsupported |  | NSIS LZMA without filters, per block and solid. |

### Inno Setup installer (`inno`)

Epic #6 row: Inno Setup. Provider: `package-rs`. Installers of Inno Setup 5.5.0 to 7.1.1. Files that the compiler of 6.0.5 wrote confirm the reader. The other versions are tested with installers that the tests write. Older versions and modified editions are refused by name. Scripts are not read, and nothing runs. See [Installer files](installer-files.md#inno-setup).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The PE resource points to the setup index. Open As keeps the enclosing program available. |
| list | partial |  | Every file whose data is in the installer, with the constant that setup replaces as its first folder. Files with conditions are listed. Shortcuts, registry entries and other actions are counted in Info. |
| metadata | partial |  | Application name and version. For a file its destination, conditions, version, modification time and SHA-1 or SHA-256. |
| read_stream | partial |  | Decode the selected file and undo the filter for programs. Files in a solid chunk require decoding from its beginning. |
| raw_extract | partial |  | Copy file data by entry ID without running the setup program. Duplicate names stay distinct. |
| transformed_export | unsupported |  | No setup script export. |
| test | partial |  | Check table CRC32 values on open and compare file bytes against their recorded SHA-1 or SHA-256 digests. |
| create | unsupported |  | Read only: a package is made by its system's own tools, which fill in what its package manager checks. |
| rewrite | unsupported |  | Read only: a changed package would no longer match its signature and its package manager's checks. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | partial |  | ARC4 up to 6.3 and XChaCha20 from 6.4 on. The setup data has a value to check the password with. |
| header_encryption | partial |  | The full encryption of 6.5 and later. The list needs the password. |
| solid_streams | partial |  | Files can share one compressed chunk. A later file requires decoding its prefix. |
| volumes | partial |  | Data files beside the setup program, NAME-1.bin and on or NAME-1a.bin and on, through the volume resolver. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | File names, content and modification times. A time without a zone is shown as it is stored. No setup actions. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Uncompressed chunks. |
| deflate | partial | unsupported |  | Zlib streams in independent and solid chunks. |
| bzip2 | partial | unsupported |  | Bzip2 chunks. |
| lzma | partial | unsupported |  | LZMA, independent or solid, with any dictionary. |
| lzma2 | partial | unsupported |  | LZMA2, independent or solid, with any dictionary. |

### InstallShield Cabinet (`installshield-cab`)

Epic #6 row: InstallShield CAB/HDR/old .Z/EXE wrappers. Provider: `installshield-rs`. Also: hdr. Real cabinets of version 5, of version 7 and from before version 5 were tested. For version 17 there is a test file that no InstallShield program made. Versions 6, 8 to 16 and from 18 on are read when their records fit, and no sample of them was tested. See [InstallShield files](installshield.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The ISc( signature at the start of data1.hdr or of a volume. A Microsoft cabinet has the same .cab extension and another signature. |
| list | partial |  | Files in their file groups and folders. Names before version 17 have no recorded encoding, so the user can choose one. A file that lies beside the cabinet, and one whose volume is missing, says so. |
| metadata | partial |  | Sizes, times without a time zone, DOS attributes, the MD5 and the volumes of each file, and the version of the cabinet. |
| read_stream | partial |  | Stored, compressed and obfuscated files, one at a time, each compared with its size and with its MD5 when it has one. A file with flags that ArcForge does not know, as an encrypted one can have, is named and not read. |
| raw_extract | partial |  | Files and folders through the shared placement and collision policy. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Decode each selected file and compare its size and its MD5. Cabinets from before version 5 have no MD5, and the report says so. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | A file with unknown flags can be encrypted. It is named and not read, and no sample of one was found. |
| header_encryption | unsupported |  | No encryption of the list is known. |
| solid_streams | unsupported |  | Each file is compressed on its own. |
| volumes | partial |  | A set opens from data1.hdr or from any of its volumes, in a folder or inside another archive, and a file that goes on in the next volume reads as one. A missing file of the set is named, and it can be chosen with Choose File… or `--sidecar`. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Times can be restored. They have no time zone and are taken for the local time of this computer. DOS attributes are shown. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Files without the compression flag. |
| deflate | partial | unsupported |  | Chunks of raw Deflate with their lengths, and the one stream without lengths of some old cabinets. |

### InstallShield 3 (`installshield-z`)

Epic #6 row: InstallShield CAB/HDR/old .Z/EXE wrappers. Provider: `installshield-rs`. Archives in one volume. See [InstallShield files](installshield.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The signature of InstallShield 3 at the start of the file. A Unix compress file has the same .Z extension and another signature. |
| list | partial |  | Files in their folders, and empty folders. Names have no recorded encoding, so the user can choose one. A list that ends at a damaged record says so. |
| metadata | partial |  | Sizes, times without a time zone, DOS attributes, the method of each file and when the archive was made. |
| read_stream | partial |  | Stored and compressed files, one at a time, each compared with its size. |
| raw_extract | partial |  | Files and folders through the shared placement and collision policy. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Decode each selected file and compare its size. The format has no checksum, and the report says so. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | No encryption is known in this format. |
| header_encryption | unsupported |  | No encryption is known in this format. |
| solid_streams | unsupported |  | Each file is compressed on its own. |
| volumes | unsupported |  | An archive in several volumes is refused by name, from any of its files. No sample of one was found. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Times can be restored. They have no time zone and are taken for the local time of this computer. DOS attributes are shown. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Files with the flag 0x10. |
| pkware-dcl | partial | unsupported |  | The implode method of the PKWARE Data Compression Library. |

### InstallShield installer (`installshield-setup`)

Epic #6 row: InstallShield CAB/HDR/old .Z/EXE wrappers. Provider: `installshield-rs`. Real programs of the layouts ISSetupStream, PackageForTheWeb, coded list and plain list were tested. For the InstallShield layout there is a test file that no InstallShield program made. 16-bit programs are not read. A compiled setup script inside is a file like the others. See [InstallShield files](installshield.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Files after the last section of a PE program, in one of five layouts: ISSetupStream, InstallShield, PackageForTheWeb, a list with coded names and a plain list. Open As keeps the program itself available. |
| list | partial |  | The files with their names. Names of the InstallShield layout and of the plain list have no recorded encoding, so the user can choose one. Coded names are not known, so those files have numbers. |
| metadata | partial |  | The layout, where the files start in the program, and the stored size of each file. These setups record no dates. A zlib stream does not say its unpacked size. |
| read_stream | partial |  | Stored files, files coded with their name, and zlib streams, one at a time. An MSI package, a cabinet or a .Z archive among them opens in place. |
| raw_extract | partial |  | Copy the files through the shared placement and collision policy, without running the setup program. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Decode each selected file. A zlib stream has an Adler-32, which is compared. Other files have no checksum, and the report says so. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | A file coded with its name is read, because the name is in the program. No setup with a password was found. |
| header_encryption | unsupported |  | Coded names and the settings of PackageForTheWeb are not read. |
| solid_streams | unsupported |  | Each file is compressed on its own. |
| volumes | unsupported |  | All files are in the program. A cabinet set among them opens with its volumes. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | The setup records no dates or attributes, so there are none to restore. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Files as they are, and files coded with their name. |
| deflate | partial | unsupported |  | Zlib streams. |

### Wise installer (`wise`)

Epic #6 row: Wise/Setup Factory/CreateInstall/Gentee/VISE. Provider: `installers-rs`. Installers whose files are ZIP entries. Five real ones were tested, one of them behind a 16-bit program. The older form without ZIP records is refused by name; no sample of it with clear terms was found. See [Setup programs](setup-programs.md#wise).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The header of Wise after a PE program or a 16-bit Windows program, which has the length of the whole file. Open As keeps a PE program itself available. |
| list | partial |  | The files under the paths that the script of the installer gives them. A file that it does not name keeps its number, under Installer data. Paths have no recorded encoding, so the user can choose one. |
| metadata | partial |  | The path as the script has it, sizes and times without a time zone. |
| read_stream | partial |  | Stored and Deflate files, one at a time. An archive among them opens in place. |
| raw_extract | partial |  | Copy the files through the shared placement and collision policy, without running the installer. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Decode each selected file and compare its CRC-32. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | No encrypted file was found. One is listed and not read. |
| header_encryption | unsupported |  | No encryption is known in this format. |
| solid_streams | unsupported |  | Each file is compressed on its own. |
| volumes | unsupported |  | All files are in the installer. Installers for several floppy disks are not read. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Times can be restored. They have no time zone and are taken for the local time of this computer. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Files as they are. |
| deflate | partial | unsupported |  | Files of the ZIP. |

### CreateInstall installer (`createinstall`)

Epic #6 row: Wise/Setup Factory/CreateInstall/Gentee/VISE. Provider: `installers-rs`. Also: gentee. Setups with a GEA 2 archive. One real setup of CreateInstall 8 was tested. A GEA 1 archive, a setup of 2003, PPMd, a password and several volumes are refused by name; of these, only a setup of 2003 was at hand. See [Setup programs](setup-programs.md#createinstall).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The record of the launcher in a PE program, which has its own offset, and the archive that it gives. Open As keeps the program itself available. |
| list | partial |  | The files in their folders. Names have no recorded encoding, so the user can choose one. |
| metadata | partial |  | Sizes, times, attributes, the version of each file and when the setup was made. |
| read_stream | partial |  | Stored and LZGE files, also when several share a solid block. An archive among them opens in place. |
| raw_extract | partial |  | Copy the files through the shared placement and collision policy, without running the installer. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Decode each selected file and compare its CRC-32. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | A file with a password is listed and not read. No sample of one was found. |
| header_encryption | unsupported |  | The list of files is not encrypted. |
| solid_streams | partial |  | Files that share a solid block are reached through the ones before them. |
| volumes | unsupported |  | An archive in several volumes is refused by name. No sample of one was found. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Times can be restored. Attributes are shown. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Blocks as they are. |
| lzge | partial | unsupported |  | The LZ77 method of the Gentee language. |

### install4j installer (`install4j`)

Epic #6 row: Install4j. Provider: `installers-rs`. Installers of versions 7, 10 and 13 for Windows and Unix were tested. A macOS installer is a disk image, and its .dat files open as the ZIP files they are. A password and pack200 are refused by name; no sample of either was found. See [Setup programs](setup-programs.md#install4j).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The table of the launcher after a PE program, or a shell script that states the length of its data. Open As keeps the program itself available. |
| list | partial |  | The installed files and folders under the paths that they get, and the files of the launcher under Installer data. The license key in the table is not shown. |
| metadata | partial |  | The system, the data file that each file is in, sizes and times without a time zone. |
| read_stream | partial |  | Files of ZIP data, also when the ZIP is compressed again with LZMA. An archive among them opens in place. |
| raw_extract | partial |  | Copy the files through the shared placement and collision policy, without running the installer. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Decode each selected file and compare its CRC-32. The data after a Windows launcher has a CRC-32 of its own, which is compared when the installer is opened. The runtime archive after a shell script has none, and the report says so. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | A data file that is not a ZIP is listed and not read, because a password can protect it. No sample of one was found. |
| header_encryption | unsupported |  | The names in a protected data file are not listed. |
| solid_streams | partial |  | Files in an LZMA data file are reached through the ones before them. |
| volumes | unsupported |  | All files are in the installer. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Times can be restored. They have no time zone and are taken for the local time of this computer. The Unix modes that the ZIP can have are not restored. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Files as they are. |
| deflate | partial | unsupported |  | Files of the ZIP. |
| lzma | partial | unsupported |  | A ZIP that is compressed as a whole. |

### ISO 9660 image (`iso9660`)

Epic #6 row: ISO-9660/Joliet/Rock Ridge/UDF. Provider: `disk-images-rs`. Also: joliet, rock ridge. ISO 9660 with Joliet, the ISO 9660:1999 descriptor, Rock Ridge names, modes, owners, times, links, devices and relocated directories, zisofs and multi-extent files. A Rock Ridge name that is not UTF-8 needs an encoding. Interleaved and Rock Ridge sparse files are marked and not read; associated files are not listed. Boot images, the partition tables of a hybrid image and other file systems of the disc are views under Open As. ISO writing needs its own decision. See [Disk images](disk-images.md#optical-images-106).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read the volume descriptors from byte 32768, also behind a hybrid image's partition table. |
| list | partial |  | Read one directory tree without mounting the image. |
| metadata | partial |  | Show recorded modes, owners and modification times as information. |
| read_stream | partial |  | Follow file extents, logical zeros and zisofs blocks. |
| raw_extract | partial |  | Use the common link policy. Skip device nodes, sockets and FIFOs. Leave privileged modes alone. |
| transformed_export | unsupported |  | Read the original file bytes. |
| test | partial |  | Check descriptor tags, CRCs and extent ranges. File contents have no checksum. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | File extents read in place. |
| deflate | partial | unsupported |  | zisofs blocks recorded by Rock Ridge ZF entries. |

### UDF image (`udf`)

Epic #6 row: ISO-9660/Joliet/Rock Ridge/UDF. Provider: `disk-images-rs`. UDF 1.02 to 2.60 on type 1 partitions and the UDF 2.50 metadata partition, with short and long allocation descriptors, embedded data and symbolic links. No virtual (VAT) or sparable partitions, ICB strategy 4096 or extended allocation descriptors. A bridge disc opens as UDF when it has no Rock Ridge names or when only UDF has a file as a whole; otherwise UDF is a view under Open As. See [Disk images](disk-images.md#optical-images-106).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read the volume descriptors from byte 32768, also behind a hybrid image's partition table. |
| list | partial |  | Read one directory tree without mounting the image. |
| metadata | partial |  | Show recorded modes, owners and modification times as information. |
| read_stream | partial |  | Follow file extents, logical zeros and zisofs blocks. |
| raw_extract | partial |  | Use the common link policy. Skip device nodes, sockets and FIFOs. Leave privileged modes alone. |
| transformed_export | unsupported |  | Read the original file bytes. |
| test | partial |  | Check descriptor tags, CRCs and extent ranges. File contents have no checksum. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | File data from a volume, including logical zeros where supported. |

### CUE sheet (`cue`)

Epic #6 row: NRG/CUE-BIN/MDF-MDS/ISZ. Provider: `disk-images-rs`. BINARY and MOTOROLA files with AUDIO, CDG, MODE1/2048, MODE1/2352, MODE2/2336, MODE2/2352, CDI/2336 and CDI/2352 tracks, PREGAP and POSTGAP. The files must be beside the sheet. CDG tracks yield audio and separate raw subchannels. WAVE and AIFF files with 16-bit stereo sound at 44.1 kHz. No MP3, FLAC or other compressed sound. See [Disk images](disk-images.md#disc-images-with-tracks-106).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read the NRG footer, the MDS or ISZ signature, or the commands of a CUE sheet. |
| list | partial |  | List one file per track: a data track as its 2048-byte sectors, a Mode 2 Form 2 track as its 2324-byte sectors, audio as WAV or AIFF. |
| metadata | partial |  | Show each track's mode, start sector on the disc, sector count, pregap and file. |
| read_stream | partial |  | Read sectors in place without their headers and subchannel bytes. Decode ISZ one chunk at a time. |
| raw_extract | partial |  | Export a track file or open a data track as its file system. |
| transformed_export | unsupported |  | A track file already holds the track's user data. |
| test | partial |  | Check the sync, address and EDC of raw data sectors and the zlib or bzip2 checks of ISZ chunks. Audio and 2048-byte sectors have no checksum. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | partial |  | Read the files that a descriptor, a segment table or the image itself names, beside the selected file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Track sectors read in place. |

### Nero image (`nrg`)

Epic #6 row: NRG/CUE-BIN/MDF-MDS/ISZ. Provider: `disk-images-rs`. Nero 5.5 and later (NER5) and older (NERO) images, disc at once or track at once, with 2048-, 2336- and 2352-byte sectors and 96 subchannel bytes. See [Disk images](disk-images.md#disc-images-with-tracks-106).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read the NRG footer, the MDS or ISZ signature, or the commands of a CUE sheet. |
| list | partial |  | List one file per track: a data track as its 2048-byte sectors, a Mode 2 Form 2 track as its 2324-byte sectors, audio as WAV or AIFF. |
| metadata | partial |  | Show each track's mode, start sector on the disc, sector count, pregap and file. |
| read_stream | partial |  | Read sectors in place without their headers and subchannel bytes. Decode ISZ one chunk at a time. |
| raw_extract | partial |  | Export a track file or open a data track as its file system. |
| transformed_export | unsupported |  | A track file already holds the track's user data. |
| test | partial |  | Check the sync, address and EDC of raw data sectors and the zlib or bzip2 checks of ISZ chunks. Audio and 2048-byte sectors have no checksum. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Track sectors read in place. |

### Alcohol 120% image (`mds`)

Epic #6 row: NRG/CUE-BIN/MDF-MDS/ISZ. Provider: `disk-images-rs`. MDS version 1 descriptors with one or more MDFs, CD sessions and DVD data, with 2048-, 2324-, 2336- and 2352-byte sectors and 96 interleaved subchannel bytes. No MDS version 2 (MDX). See [Disk images](disk-images.md#disc-images-with-tracks-106).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read the NRG footer, the MDS or ISZ signature, or the commands of a CUE sheet. |
| list | partial |  | List one file per track: a data track as its 2048-byte sectors, a Mode 2 Form 2 track as its 2324-byte sectors, audio as WAV or AIFF. |
| metadata | partial |  | Show each track's mode, start sector on the disc, sector count, pregap and file. |
| read_stream | partial |  | Read sectors in place without their headers and subchannel bytes. Decode ISZ one chunk at a time. |
| raw_extract | partial |  | Export a track file or open a data track as its file system. |
| transformed_export | unsupported |  | A track file already holds the track's user data. |
| test | partial |  | Check the sync, address and EDC of raw data sectors and the zlib or bzip2 checks of ISZ chunks. Audio and 2048-byte sectors have no checksum. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | partial |  | Read the files that a descriptor, a segment table or the image itself names, beside the selected file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Track sectors read in place. |

### ISZ image (`isz`)

Epic #6 row: NRG/CUE-BIN/MDF-MDS/ISZ. Provider: `disk-images-rs`. ISZ version 1 with 2048-byte sectors and stored, zero, zlib and bzip2 chunks. Split images start at .isz with .i01, .part01.isz or .part001.isz. No encrypted images. See [Disk images](disk-images.md#disc-images-with-tracks-106).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read the NRG footer, the MDS or ISZ signature, or the commands of a CUE sheet. |
| list | partial |  | List one file per track: a data track as its 2048-byte sectors, a Mode 2 Form 2 track as its 2324-byte sectors, audio as WAV or AIFF. |
| metadata | partial |  | Show each track's mode, start sector on the disc, sector count, pregap and file. |
| read_stream | partial |  | Read sectors in place without their headers and subchannel bytes. Decode ISZ one chunk at a time. |
| raw_extract | partial |  | Export a track file or open a data track as its file system. |
| transformed_export | unsupported |  | A track file already holds the track's user data. |
| test | partial |  | Check the sync, address and EDC of raw data sectors and the zlib or bzip2 checks of ISZ chunks. Audio and 2048-byte sectors have no checksum. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | partial |  | Read the files that a descriptor, a segment table or the image itself names, beside the selected file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Stored chunks and zero chunks. |
| deflate | partial | unsupported |  | zlib chunks. |
| bzip2 | partial | unsupported |  | bzip2 chunks, whose stream signature UltraISO overwrites. |

### Raw CD sectors (`cd-sectors`)

Epic #6 row: NRG/CUE-BIN/MDF-MDS/ISZ. Provider: `disk-images-rs`. Sectors of 2352 bytes, with or without 96 subchannel bytes, without a file that describes them. The data tracks are found by their sectors, and all sound is one track. See [Disk images](disk-images.md#disc-images-with-tracks-106).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read the NRG footer, the MDS or ISZ signature, or the commands of a CUE sheet. |
| list | partial |  | List one file per track: a data track as its 2048-byte sectors, a Mode 2 Form 2 track as its 2324-byte sectors, audio as WAV or AIFF. |
| metadata | partial |  | Show each track's mode, start sector on the disc, sector count, pregap and file. |
| read_stream | partial |  | Read sectors in place without their headers and subchannel bytes. Decode ISZ one chunk at a time. |
| raw_extract | partial |  | Export a track file or open a data track as its file system. |
| transformed_export | unsupported |  | A track file already holds the track's user data. |
| test | partial |  | Check the sync, address and EDC of raw data sectors and the zlib or bzip2 checks of ISZ chunks. Audio and 2048-byte sectors have no checksum. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Track sectors read in place. |

### MBR partition table (`mbr`)

Epic #6 row: MBR/GPT/Apple Partition Map. Provider: `disk-images-rs`. 512-byte sectors. Primary partitions and one linked extended table. See [Disk images](disk-images.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Inspect supported table headers. Raw disk is an explicit choice on a recognized image. |
| list | partial |  | List only the data partitions, or one complete disk in the raw view. |
| metadata | partial |  | Record the original slot, sector size, type and byte range for each partition. |
| read_stream | partial |  | Read and hash bytes inside the selected range. |
| raw_extract | partial |  | Copy a range to a regular file. Do not mount or write the disk. |
| transformed_export | unsupported |  | Each entry is an original byte range. |
| test | partial |  | Check geometry and both GPT tables. No data checksums are implied. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Exact ranges in the table or disk view. |

### GUID partition table (`gpt`)

Epic #6 row: MBR/GPT/Apple Partition Map. Provider: `disk-images-rs`. Version 1.0 with 512-byte or 4 KiB sectors and any number of entries. The first header decides; a backup that is lost, moved or different is a warning, and it replaces a first header that is lost. The other table of a hybrid disk or ISO image is a view under Open As. See [Disk images](disk-images.md#partition-tables-115).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Inspect supported table headers. Raw disk is an explicit choice on a recognized image. |
| list | partial |  | List only the data partitions, or one complete disk in the raw view. |
| metadata | partial |  | Record the original slot, sector size, type and byte range for each partition. |
| read_stream | partial |  | Read and hash bytes inside the selected range. |
| raw_extract | partial |  | Copy a range to a regular file. Do not mount or write the disk. |
| transformed_export | unsupported |  | Each entry is an original byte range. |
| test | partial |  | Check geometry and both GPT tables. No data checksums are implied. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Exact ranges in the table or disk view. |

### Apple partition map (`apm`)

Epic #6 row: MBR/GPT/Apple Partition Map. Provider: `disk-images-rs`. Big-endian driver descriptor, an initial self-description and ASCII names. Free space stays out of the list. The map of a hybrid ISO image is a view under Open As.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Inspect supported table headers. Raw disk is an explicit choice on a recognized image. |
| list | partial |  | List only the data partitions, or one complete disk in the raw view. |
| metadata | partial |  | Record the original slot, sector size, type and byte range for each partition. |
| read_stream | partial |  | Read and hash bytes inside the selected range. |
| raw_extract | partial |  | Copy a range to a regular file. Do not mount or write the disk. |
| transformed_export | unsupported |  | Each entry is an original byte range. |
| test | partial |  | Check geometry and both GPT tables. No data checksums are implied. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Exact ranges in the table or disk view. |

### El Torito boot images (`el-torito`)

Epic #6 row: MBR/GPT/Apple Partition Map. Provider: `disk-images-rs`. Choose this view in Open As on an ISO image that a computer can start from. The length of a boot image comes from the file or partition at its place; without one, only the part that a computer loads is shown. See [Disk images](disk-images.md#optical-images-106).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Inspect supported table headers. Raw disk is an explicit choice on a recognized image. |
| list | partial |  | List only the data partitions, or one complete disk in the raw view. |
| metadata | partial |  | Record the original slot, sector size, type and byte range for each partition. |
| read_stream | partial |  | Read and hash bytes inside the selected range. |
| raw_extract | partial |  | Copy a range to a regular file. Do not mount or write the disk. |
| transformed_export | unsupported |  | Each entry is an original byte range. |
| test | partial |  | Check geometry and both GPT tables. No data checksums are implied. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Exact ranges in the table or disk view. |

### Earlier disc sessions (`disc-sessions`)

Epic #6 row: MBR/GPT/Apple Partition Map. Provider: `disk-images-rs`. Choose this view in Open As on an image of a disc that was written in several sessions. The last session opens by default. Each entry here is the disc as it was after an earlier one, and opens with its files. See [Disk images](disk-images.md#discs-with-several-sessions-1135).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Inspect supported table headers. Raw disk is an explicit choice on a recognized image. |
| list | partial |  | List only the data partitions, or one complete disk in the raw view. |
| metadata | partial |  | Record the original slot, sector size, type and byte range for each partition. |
| read_stream | partial |  | Read and hash bytes inside the selected range. |
| raw_extract | partial |  | Copy a range to a regular file. Do not mount or write the disk. |
| transformed_export | unsupported |  | Each entry is an original byte range. |
| test | partial |  | Check geometry and both GPT tables. No data checksums are implied. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Exact ranges in the table or disk view. |

### Raw disk image (`raw-disk`)

Epic #6 row: MBR/GPT/Apple Partition Map. Provider: `disk-images-rs`. Choose the original disk explicitly to export its full byte range.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Inspect supported table headers. Raw disk is an explicit choice on a recognized image. |
| list | partial |  | List only the data partitions, or one complete disk in the raw view. |
| metadata | partial |  | Record the original slot, sector size, type and byte range for each partition. |
| read_stream | partial |  | Read and hash bytes inside the selected range. |
| raw_extract | partial |  | Copy a range to a regular file. Do not mount or write the disk. |
| transformed_export | unsupported |  | Each entry is an original byte range. |
| test | partial |  | Check geometry and both GPT tables. No data checksums are implied. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Exact ranges in the table or disk view. |

### VirtualBox disk image (`vdi`)

Epic #6 row: Raw/VDI/VMDK/VHD-VHDX/QCOW-QCOW2/XVA. Provider: `disk-images-rs`. Standalone VDI 1.1 fixed and dynamic base disks without per-block headers. See [Disk images](disk-images.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Inspect the header and, for VHD, the final sector. |
| list | partial |  | Show a single logical disk after validating the block map. |
| metadata | partial |  | Show logical length and allocated data bytes. |
| read_stream | partial |  | Read the mapped sectors and return zeros for holes. |
| raw_extract | partial |  | Export the disk bytes or open them as a partition table or filesystem. |
| transformed_export | unsupported |  | The entry already represents the guest disk. |
| test | partial |  | Check block references. The format does not supply a checksum for the whole guest. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Exact ranges in the table or disk view. |

### Virtual hard disk (`vhd`)

Epic #6 row: Raw/VDI/VMDK/VHD-VHDX/QCOW-QCOW2/XVA. Provider: `disk-images-rs`. Standalone VHD 1.0 fixed or dynamic. Sector bitmaps determine which bytes belong to the guest.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Inspect the header and, for VHD, the final sector. |
| list | partial |  | Show a single logical disk after validating the block map. |
| metadata | partial |  | Show logical length and allocated data bytes. |
| read_stream | partial |  | Read the mapped sectors and return zeros for holes. |
| raw_extract | partial |  | Export the disk bytes or open them as a partition table or filesystem. |
| transformed_export | unsupported |  | The entry already represents the guest disk. |
| test | partial |  | Check block references. The format does not supply a checksum for the whole guest. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Exact ranges in the table or disk view. |

### Hyper-V disk image (`vhdx`)

Epic #6 row: Raw/VDI/VMDK/VHD-VHDX/QCOW-QCOW2/XVA. Provider: `disk-images-rs`. Clean standalone VHDX version 1, fixed or dynamic, with 512-byte or 4 KiB logical sectors. No log replay.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Inspect the header and, for VHD, the final sector. |
| list | partial |  | Show a single logical disk after validating the block map. |
| metadata | partial |  | Show logical length and allocated data bytes. |
| read_stream | partial |  | Read the mapped sectors and return zeros for holes. |
| raw_extract | partial |  | Export the disk bytes or open them as a partition table or filesystem. |
| transformed_export | unsupported |  | The entry already represents the guest disk. |
| test | partial |  | Check block references. The format does not supply a checksum for the whole guest. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Exact ranges in the table or disk view. |

### VMware disk image (`vmdk`)

Epic #6 row: Raw/VDI/VMDK/VHD-VHDX/QCOW-QCOW2/XVA. Provider: `disk-images-rs`. Sparse, stream-optimized, flat and split disks and the sparse extents of ESX servers, with their descriptor in the file or beside it, and disks with a parent. The parts are beside the image, or in the same folder of an archive. No SESPARSE extents and no links to physical disks. See [Disk images](disk-images.md#virtual-disks-107).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Inspect the header and, for VHD, the final sector. |
| list | partial |  | Show a single logical disk after validating the block map. |
| metadata | partial |  | Show logical length and allocated data bytes. |
| read_stream | partial |  | Read the mapped sectors and return zeros for holes. |
| raw_extract | partial |  | Export the disk bytes or open them as a partition table or filesystem. |
| transformed_export | unsupported |  | The entry already represents the guest disk. |
| test | partial |  | Check block references. The format does not supply a checksum for the whole guest. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | partial |  | Read the files that a descriptor, a segment table or the image itself names, beside the selected file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Exact ranges in the table or disk view. |
| deflate | partial | unsupported |  | Clusters or grains compressed with zlib. |

### QCOW disk image (`qcow`)

Epic #6 row: Raw/VDI/VMDK/VHD-VHDX/QCOW-QCOW2/XVA. Provider: `disk-images-rs`. QEMU version 1 disks, also with compressed clusters or a backing file. No encrypted disks.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Inspect the header and, for VHD, the final sector. |
| list | partial |  | Show a single logical disk after validating the block map. |
| metadata | partial |  | Show logical length and allocated data bytes. |
| read_stream | partial |  | Read the mapped sectors and return zeros for holes. |
| raw_extract | partial |  | Export the disk bytes or open them as a partition table or filesystem. |
| transformed_export | unsupported |  | The entry already represents the guest disk. |
| test | partial |  | Check block references. The format does not supply a checksum for the whole guest. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | partial |  | Read the files that a descriptor, a segment table or the image itself names, beside the selected file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Exact ranges in the table or disk view. |
| deflate | partial | unsupported |  | Clusters or grains compressed with zlib. |

### QCOW2 disk image (`qcow2`)

Epic #6 row: Raw/VDI/VMDK/VHD-VHDX/QCOW-QCOW2/XVA. Provider: `disk-images-rs`. The active disk of version 2 and 3, with compressed clusters, extended L2 entries, reference counts of any width, backing files and an external data file. Info names the snapshots. No encrypted disks. See [Disk images](disk-images.md#virtual-disks-107).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Inspect the header and, for VHD, the final sector. |
| list | partial |  | Show a single logical disk after validating the block map. |
| metadata | partial |  | Show logical length and allocated data bytes. |
| read_stream | partial |  | Read the mapped sectors and return zeros for holes. |
| raw_extract | partial |  | Export the disk bytes or open them as a partition table or filesystem. |
| transformed_export | unsupported |  | The entry already represents the guest disk. |
| test | partial |  | Check block references. The format does not supply a checksum for the whole guest. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | partial |  | Read the files that a descriptor, a segment table or the image itself names, beside the selected file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Exact ranges in the table or disk view. |
| deflate | partial | unsupported |  | Clusters compressed with zlib. |
| zstd | partial | unsupported |  | Clusters compressed with Zstandard. |

### DMG (UDIF) (`dmg`)

Epic #6 row: DMG/UDIF compressed/encrypted. Provider: `disk-images-rs`. Read single-segment UDIF v4 with XML block maps and CRC-32, and encrypted images with their password. No multi-part, sparse or legacy resource forks. The [file system](disk-images.md) has its own support limits.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Inspect the UDIF trailer before considering a stream at offset zero. |
| list | partial |  | Show one logical disk after checking the data fork and resource ranges. |
| metadata | partial |  | Show encoding, stored bytes and logical size. |
| read_stream | partial |  | Decode one bounded chunk at a time. Return zeros for skipped sectors. |
| raw_extract | partial |  | Export the disk or open its partition table or file system. |
| transformed_export | unsupported |  | Open As can expose the original image bytes separately. |
| test | partial |  | Check block maps, the data fork and allocated sectors by CRC-32. No signature check. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | partial |  | Images encrypted with AES-128 or AES-256 open with their password, which the key in the header checks. An image that only a certificate opens is refused. ArcForge does not write encrypted images. |
| header_encryption | partial |  | The whole image is encrypted, so nothing in it is listed without the password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | UDRO and literal chunks. |
| deflate | partial | unsupported |  | UDZO with zlib streams. |
| bzip2 | partial | unsupported |  | UDBZ chunks. |
| lzfse | partial | unsupported |  | ULFO with LZFSE v2, LZVN or literal blocks. |
| lzma2 | partial | unsupported |  | ULMO with XZ streams. |

### FAT volume (`fat`)

Epic #6 row: FAT/NTFS/ext2/ext3/ext4. Provider: `disk-images-rs`. FAT12, FAT16 and FAT32 with long names. A short name that is not ASCII needs an encoding. A volume that was not unmounted cleanly opens with a warning, and an item that cannot be read is marked. See [Disk images](disk-images.md#fat-1105).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read boot data or a superblock inside the selected window. |
| list | partial |  | List files and folders, and on NTFS and the file systems of Unix also links and special files. An item that cannot be read is marked. |
| metadata | partial |  | Report the entry location, logical length, file attributes and modification time where available. |
| read_stream | partial |  | Follow allocated ranges and produce zeros for logical holes within the output limit. |
| raw_extract | partial |  | Use the common extraction plan and link policy. Keep device nodes and privileged modes off the host. |
| transformed_export | unsupported |  | Read the original file contents. |
| test | partial |  | Validate referenced metadata and allocation. File contents have no independent checksum. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | File data from a volume, including logical zeros where supported. |

### NTFS volume (`ntfs`)

Epic #6 row: FAT/NTFS/ext2/ext3/ext4. Provider: `disk-images-rs`. NTFS 1.2 to 3.1 with sectors to 4 KiB and clusters to 2 MiB: hard links, symbolic links and junctions, compressed and sparse files, files compressed by Windows, and attribute lists. Short names and alternate streams are in Info. Encrypted files and those whose data is elsewhere are marked. The log is not replayed. See [Disk images](disk-images.md#ntfs-1098).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read boot data or a superblock inside the selected window. |
| list | partial |  | List files and folders, and on NTFS and the file systems of Unix also links and special files. An item that cannot be read is marked. |
| metadata | partial |  | Report the entry location, logical length, file attributes and modification time where available. |
| read_stream | partial |  | Follow allocated ranges and produce zeros for logical holes within the output limit. |
| raw_extract | partial |  | Use the common extraction plan and link policy. Keep device nodes and privileged modes off the host. |
| transformed_export | unsupported |  | Read the original file contents. |
| test | partial |  | Validate referenced metadata and allocation. File contents have no independent checksum. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Clusters of the volume, and zeros for holes. |
| lznt1 | partial | unsupported |  | Files that NTFS compresses, in units of clusters. |
| xpress | partial | unsupported |  | Files that Windows compressed in chunks of 4, 8 or 16 KiB. |
| lzx | partial | unsupported |  | Files that Windows compressed in chunks of 32 KiB. |

### ext2 volume (`ext2`)

Epic #6 row: FAT/NTFS/ext2/ext3/ext4. Provider: `disk-images-rs`. Revisions 0 and 1 with blocks to 64 KiB, links, special files and extended attributes. See [Disk images](disk-images.md#ext2-ext3-and-ext4-1097).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read boot data or a superblock inside the selected window. |
| list | partial |  | List files and folders, and on NTFS and the file systems of Unix also links and special files. An item that cannot be read is marked. |
| metadata | partial |  | Report the entry location, logical length, file attributes and modification time where available. |
| read_stream | partial |  | Follow allocated ranges and produce zeros for logical holes within the output limit. |
| raw_extract | partial |  | Use the common extraction plan and link policy. Keep device nodes and privileged modes off the host. |
| transformed_export | unsupported |  | Read the original file contents. |
| test | partial |  | Validate referenced metadata and allocation. File contents have no independent checksum. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | File data from a volume, including logical zeros where supported. |

### ext3 volume (`ext3`)

Epic #6 row: FAT/NTFS/ext2/ext3/ext4. Provider: `disk-images-rs`. Read as ext2. The journal is not replayed: a volume that was not unmounted cleanly opens with a warning.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read boot data or a superblock inside the selected window. |
| list | partial |  | List files and folders, and on NTFS and the file systems of Unix also links and special files. An item that cannot be read is marked. |
| metadata | partial |  | Report the entry location, logical length, file attributes and modification time where available. |
| read_stream | partial |  | Follow allocated ranges and produce zeros for logical holes within the output limit. |
| raw_extract | partial |  | Use the common extraction plan and link policy. Keep device nodes and privileged modes off the host. |
| transformed_export | unsupported |  | Read the original file contents. |
| test | partial |  | Validate referenced metadata and allocation. File contents have no independent checksum. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | File data from a volume, including logical zeros where supported. |

### ext4 volume (`ext4`)

Epic #6 row: FAT/NTFS/ext2/ext3/ext4. Provider: `disk-images-rs`. Read as ext3, with extents, inline data, clusters, large and indexed folders, and checksums of the metadata. Encrypted files are marked. An unknown feature that changes how files are read is named. See [Disk images](disk-images.md#ext2-ext3-and-ext4-1097).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read boot data or a superblock inside the selected window. |
| list | partial |  | List files and folders, and on NTFS and the file systems of Unix also links and special files. An item that cannot be read is marked. |
| metadata | partial |  | Report the entry location, logical length, file attributes and modification time where available. |
| read_stream | partial |  | Follow allocated ranges and produce zeros for logical holes within the output limit. |
| raw_extract | partial |  | Use the common extraction plan and link policy. Keep device nodes and privileged modes off the host. |
| transformed_export | unsupported |  | Read the original file contents. |
| test | partial |  | Validate referenced metadata and allocation. File contents have no independent checksum. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | File data from a volume, including logical zeros where supported. |

### XFS volume (`xfs`)

Epic #6 row: FAT/NTFS/ext2/ext3/ext4. Provider: `disk-images-rs`. Versions 4 and 5, with checksums of the metadata on version 5. Folders and extents in all their forms, holes, shared extents and extended attributes. The log is not replayed: a volume that was not unmounted cleanly opens with a warning. Files in the area for real time are marked. See [Disk images](disk-images.md#xfs-1143).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read boot data or a superblock inside the selected window. |
| list | partial |  | List files and folders, and on NTFS and the file systems of Unix also links and special files. An item that cannot be read is marked. |
| metadata | partial |  | Report the entry location, logical length, file attributes and modification time where available. |
| read_stream | partial |  | Follow allocated ranges and produce zeros for logical holes within the output limit. |
| raw_extract | partial |  | Use the common extraction plan and link policy. Keep device nodes and privileged modes off the host. |
| transformed_export | unsupported |  | Read the original file contents. |
| test | partial |  | Validate referenced metadata and allocation. File contents have no independent checksum. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | File data from a volume, including logical zeros where supported. |

### Btrfs volume (`btrfs`)

Epic #6 row: FAT/NTFS/ext2/ext3/ext4. Provider: `disk-images-rs`. The subvolume that Linux mounts, with the subvolumes and snapshots in it as folders. All checksums, compressed files and all profiles. A volume over several devices opens when they are partitions of one image. The log is not replayed. See [Disk images](disk-images.md#btrfs-1144).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read boot data or a superblock inside the selected window. |
| list | partial |  | List files and folders, and on NTFS and the file systems of Unix also links and special files. An item that cannot be read is marked. |
| metadata | partial |  | Report the entry location, logical length, file attributes and modification time where available. |
| read_stream | partial |  | Follow allocated ranges and produce zeros for logical holes within the output limit. |
| raw_extract | partial |  | Use the common extraction plan and link policy. Keep device nodes and privileged modes off the host. |
| transformed_export | unsupported |  | Read the original file contents. |
| test | partial |  | Validate referenced metadata and check the data with the checksums of the volume, but for files that have none. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | partial |  | Read the other partitions of the same disk image that belong to it. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Data that is not compressed, small files in the metadata, and logical zeros. |
| deflate | partial | unsupported |  | Extents that are compressed with zlib. |
| lzo | partial | unsupported |  | LZO1X, a sector at a time. |
| zstd | partial | unsupported |  | Zstandard frames. |

### Btrfs subvolumes (`btrfs-subvolumes`)

Epic #6 row: FAT/NTFS/ext2/ext3/ext4. Provider: `disk-images-rs`. Choose this view in Open As on a Btrfs volume that shows one subvolume. It has all of them in their folders. See [Disk images](disk-images.md#btrfs-1144).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read boot data or a superblock inside the selected window. |
| list | partial |  | List files and folders, and on NTFS and the file systems of Unix also links and special files. An item that cannot be read is marked. |
| metadata | partial |  | Report the entry location, logical length, file attributes and modification time where available. |
| read_stream | partial |  | Follow allocated ranges and produce zeros for logical holes within the output limit. |
| raw_extract | partial |  | Use the common extraction plan and link policy. Keep device nodes and privileged modes off the host. |
| transformed_export | unsupported |  | Read the original file contents. |
| test | partial |  | Validate referenced metadata and check the data with the checksums of the volume, but for files that have none. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | partial |  | Read the other partitions of the same disk image that belong to it. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Data that is not compressed, small files in the metadata, and logical zeros. |
| deflate | partial | unsupported |  | Extents that are compressed with zlib. |
| lzo | partial | unsupported |  | LZO1X, a sector at a time. |
| zstd | partial | unsupported |  | Zstandard frames. |

### HFS volume (`hfs`)

Epic #6 row: HFS/HFS+/APFS. Provider: `disk-images-rs`. Mac OS Standard volumes, the format before HFS+ that later systems still wrote: overflow extents, Mac OS Roman names, local times, and resource forks and Finder info as AppleDouble. An HFS+ volume in an HFS wrapper opens as HFS+. See [Disk images](disk-images.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read the master directory block inside a file or partition. |
| list | partial |  | Read the catalog without mounting. Show Mac OS Roman names as stored, with a slash as a colon. |
| metadata | partial |  | Show local modification times, type and creator codes and the locked flag. Keep resource forks and Finder info in a `._name` AppleDouble member beside the item. |
| read_stream | partial |  | Follow extents and overflow extents. |
| raw_extract | partial |  | Use the common extraction plan. On macOS a file's AppleDouble member becomes its own resource fork and Finder info. |
| transformed_export | unsupported |  | Read the original file contents. |
| test | partial |  | Check B-tree nodes and counts, folder valences, the volume's file and folder counts, and that every extent is in allocated blocks that no other fork uses. File contents have no checksum. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. On macOS a `._name` AppleDouble member becomes the item's resource fork, Finder info and extended attributes; elsewhere it is written as a file. Modification times can be restored, and so can the permissions of HFS+ and APFS, as for TAR. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | File data from a volume, including logical zeros where supported. |

### HFS+ volume (`hfsplus`)

Epic #6 row: HFS/HFS+/APFS. Provider: `disk-images-rs`. Clean or journaled HFS+ with an empty journal, overflow extents, hard links, Apple file compression and Mac metadata as AppleDouble. Folder hard links stay visible, unfollowed. See [Disk images](disk-images.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read the HFS+ volume header or the APFS container superblock inside a file or partition. |
| list | partial |  | Read the catalog or the file-system tree without mounting. Show hard links as the file behind them, and each APFS volume of several as a folder. |
| metadata | partial |  | Show modes, ownership and modification times. Keep resource forks, Finder info and extended attributes in a `._name` AppleDouble member beside the item. |
| read_stream | partial |  | Follow extents, overflow extents and holes, and decode Apple file compression. |
| raw_extract | partial |  | Use the common extraction plan. On macOS a file's AppleDouble member becomes its own resource fork and attributes. |
| transformed_export | unsupported |  | Read the original file contents. |
| test | partial |  | Check B-tree nodes and counts, link counts, and that every extent is in allocated blocks that no other fork uses. File contents have no checksum. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. On macOS a `._name` AppleDouble member becomes the item's resource fork, Finder info and extended attributes; elsewhere it is written as a file. Modification times can be restored, and so can the permissions of HFS+ and APFS, as for TAR. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | File data in extents, and zeros for the holes of an APFS file. |
| deflate | partial | unsupported |  | Apple file compression with zlib, in the attribute or in resource fork chunks. |
| lzfse | partial | unsupported |  | Apple file compression with LZVN or LZFSE. |

### HFSX volume (`hfsx`)

Epic #6 row: HFS/HFS+/APFS. Provider: `disk-images-rs`. Case-sensitive HFS+, read as HFS+.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read the HFS+ volume header or the APFS container superblock inside a file or partition. |
| list | partial |  | Read the catalog or the file-system tree without mounting. Show hard links as the file behind them, and each APFS volume of several as a folder. |
| metadata | partial |  | Show modes, ownership and modification times. Keep resource forks, Finder info and extended attributes in a `._name` AppleDouble member beside the item. |
| read_stream | partial |  | Follow extents, overflow extents and holes, and decode Apple file compression. |
| raw_extract | partial |  | Use the common extraction plan. On macOS a file's AppleDouble member becomes its own resource fork and attributes. |
| transformed_export | unsupported |  | Read the original file contents. |
| test | partial |  | Check B-tree nodes and counts, link counts, and that every extent is in allocated blocks that no other fork uses. File contents have no checksum. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. On macOS a `._name` AppleDouble member becomes the item's resource fork, Finder info and extended attributes; elsewhere it is written as a file. Modification times can be restored, and so can the permissions of HFS+ and APFS, as for TAR. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | File data in extents, and zeros for the holes of an APFS file. |
| deflate | partial | unsupported |  | Apple file compression with zlib, in the attribute or in resource fork chunks. |
| lzfse | partial | unsupported |  | Apple file compression with LZVN or LZFSE. |

### APFS container (`apfs`)

Epic #6 row: HFS/HFS+/APFS. Provider: `disk-images-rs`. The newest checkpoint of an APFS container: every volume, hard links, sparse files, Apple file compression and Mac metadata as AppleDouble. Encrypted and sealed volumes are named, not read; snapshots are a separate view, and a volume marked to go back to one shows its files. No Fusion containers. See [Disk images](disk-images.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read the HFS+ volume header or the APFS container superblock inside a file or partition. |
| list | partial |  | Read the catalog or the file-system tree without mounting. Show hard links as the file behind them, and each APFS volume of several as a folder. |
| metadata | partial |  | Show modes, ownership and modification times. Keep resource forks, Finder info and extended attributes in a `._name` AppleDouble member beside the item. |
| read_stream | partial |  | Follow extents, overflow extents and holes, and decode Apple file compression. |
| raw_extract | partial |  | Use the common extraction plan. On macOS a file's AppleDouble member becomes its own resource fork and attributes. |
| transformed_export | unsupported |  | Read the original file contents. |
| test | partial |  | Check object checksums, B-tree nodes and counts, and link counts. Extent allocation is not checked, and file contents have no checksum. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. On macOS a `._name` AppleDouble member becomes the item's resource fork, Finder info and extended attributes; elsewhere it is written as a file. Modification times can be restored, and so can the permissions of HFS+ and APFS, as for TAR. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | File data in extents, and zeros for the holes of an APFS file. |
| deflate | partial | unsupported |  | Apple file compression with zlib, in the attribute or in resource fork chunks. |
| lzfse | partial | unsupported |  | Apple file compression with LZVN or LZFSE. |

### APFS snapshots (`apfs-snapshots`)

Epic #6 row: HFS/HFS+/APFS. Provider: `disk-images-rs`. Choose this view in Open As on an APFS container with snapshots. Each snapshot is an image that opens with its files of that time. See [Disk images](disk-images.md#apfs-snapshots-979).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Offered in Open As when a volume of the APFS container has snapshots. |
| list | partial |  | One image for each snapshot, in a folder for each volume of several. |
| metadata | partial |  | Report the volume, the snapshot's name and transaction, and when it was made. |
| read_stream | partial |  | Read the container's blocks, with superblocks that name this volume and snapshot alone. |
| raw_extract | partial |  | Write an image that macOS mounts with the files of the snapshot. |
| transformed_export | unsupported |  | Open the snapshot to read its files. |
| test | partial |  | Check the snapshot records and superblocks. Test an opened snapshot to check its files. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Blocks of the container. |

### LVM physical volume (`lvm`)

Epic #6 row: MBR/GPT/Apple Partition Map. Provider: `disk-images-rs`. Each logical volume is an entry that opens. Linear and striped volumes, mirrors, RAID of each level, thin volumes, snapshots, and volumes with a cache that writes through. The other physical volumes of the group can be partitions of the same image; a volume that needs one that is missing is marked. Mirrors and RAID 1 and 10 need one complete copy, and RAID 4, 5 and 6 all of the data. See [Disk images](disk-images.md#volume-groups-of-lvm-1143).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Inspect supported table headers. Raw disk is an explicit choice on a recognized image. |
| list | partial |  | List only the data partitions, or one complete disk in the raw view. |
| metadata | partial |  | Record the original slot, sector size, type and byte range for each partition. |
| read_stream | partial |  | Read and hash bytes inside the selected range. |
| raw_extract | partial |  | Copy a range to a regular file. Do not mount or write the disk. |
| transformed_export | unsupported |  | Each entry is an original byte range. |
| test | partial |  | Check geometry and both GPT tables. No data checksums are implied. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | partial |  | Read the other partitions of the same disk image that belong to it. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Exact ranges in the table or disk view. |

### CramFS volume (`cramfs`)

Epic #6 row: SquashFS/CramFS. Provider: `disk-images-rs`. CramFS v2 in either byte order with sorted directories and standard pointers. Opening verifies the image CRC-32. No hole flags, boot padding or alternate page sizes.

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read the volume header inside a file or partition. |
| list | partial |  | Read directories and inode references without mounting the volume. |
| metadata | partial |  | Show modes and ownership as information. Keep special records visible. |
| read_stream | partial |  | Decode the selected file and account for shared fragments. |
| raw_extract | partial |  | Use the common link policy. Skip device nodes, sockets and FIFOs. Leave privileged modes alone. |
| transformed_export | unsupported |  | Read the original file bytes. |
| test | partial |  | Check table and block ranges and zlib checksums. Stored SquashFS data has no checksum. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| deflate | partial | unsupported |  | Independent zlib blocks with 4 KiB pages. |

### SquashFS volume (`squashfs`)

Epic #6 row: SquashFS/CramFS. Provider: `disk-images-rs`. SquashFS 4.0 with each of its compressors and blocks up to 1 MiB. Info shows extended attributes and the options of the compressor. An image behind a program, as in an AppImage, is a choice under Open As. Older versions are named and not read. See [Disk images](disk-images.md#compressed-file-systems-118).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read the volume header inside a file or partition. |
| list | partial |  | Read directories and inode references without mounting the volume. |
| metadata | partial |  | Show modes and ownership as information. Keep special records visible. |
| read_stream | partial |  | Decode the selected file and account for shared fragments. |
| raw_extract | partial |  | Use the common link policy. Skip device nodes, sockets and FIFOs. Leave privileged modes alone. |
| transformed_export | unsupported |  | Read the original file bytes. |
| test | partial |  | Check table and block ranges and zlib checksums. Stored SquashFS data has no checksum. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Uncompressed blocks and logical zeros. |
| deflate | partial | unsupported |  | SquashFS gzip compression, including shared fragments. |
| lzma2 | partial | unsupported |  | XZ streams, also with a filter for programs. |
| lzma | partial | unsupported |  | The older LZMA streams. |
| lzo | partial | unsupported |  | LZO1X streams. |
| lz4 | partial | unsupported |  | LZ4 blocks. |
| zstd | partial | unsupported |  | Zstandard frames. |

### exFAT volume (`exfat`)

Epic #6 row: exFAT. Provider: `disk-images-rs`. exFAT 1.0 with one allocation table, valid data length and contiguous or chained files. A volume that was not unmounted cleanly opens with a warning, and an item that cannot be read is marked. See [Disk images](disk-images.md#exfat-1131).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Read boot data or a superblock inside the selected window. |
| list | partial |  | List files and folders, and on NTFS and the file systems of Unix also links and special files. An item that cannot be read is marked. |
| metadata | partial |  | Report the entry location, logical length, file attributes and modification time where available. |
| read_stream | partial |  | Follow allocated ranges and produce zeros for logical holes within the output limit. |
| raw_extract | partial |  | Use the common extraction plan and link policy. Keep device nodes and privileged modes off the host. |
| transformed_export | unsupported |  | Read the original file contents. |
| test | partial |  | Validate referenced metadata and allocation. File contents have no independent checksum. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | File data from a volume, including logical zeros where supported. |

### Intel HEX records (`ihex`)

Epic #6 row: UEFI/FFS/Intel HEX. Provider: `object-views-rs`. Also: intel hex, intel-hex. Records 00–05 with segments, 32-bit addresses or both. A damaged record is marked and its data left out. The lines of a file over 1 MiB are not listed one by one. See [Firmware files](firmware-files.md#intel-hex).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Inspect the content even without a filename extension. |
| list | partial |  | Separate original records from decoded content. Unknown types stay visible as raw entries with a warning. |
| metadata | partial |  | Entry IDs, record type, source positions and transformations. No signature validation. |
| read_stream | partial |  | Read or hash individual views without executing their content. |
| raw_extract | partial |  | Copy original records or sections without changing their bytes. |
| transformed_export | partial |  | Export decoded data under separate paths without writing gaps. |
| test | partial |  | Check structure, ranges, and recorded checksums when present. Reading the data does not authenticate it. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Original lines and decoded contiguous address ranges. |

### UEFI firmware files (`uefi`)

Epic #6 row: UEFI/FFS/Intel HEX. Provider: `object-views-rs`. Also: ffs2, ffs3, firmware. Images with any number of volumes, single volumes with the file systems FFS2 and FFS3, and single files. The variables of EDK II are listed by name. Volumes with another file system stay as original bytes. An image that begins with other data than a volume or empty space is not recognized. See [Firmware files](firmware-files.md#uefi-volumes-and-files).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Inspect the content even without a filename extension. |
| list | partial |  | Separate original records from decoded content. Unknown types stay visible as raw entries with a warning. |
| metadata | partial |  | Entry IDs, record type, source positions and transformations. No signature validation. |
| read_stream | partial |  | Read or hash individual views without executing their content. |
| raw_extract | partial |  | Copy original records or sections without changing their bytes. |
| transformed_export | partial |  | Export decoded data under separate paths without writing gaps. |
| test | partial |  | Check structure, ranges, and recorded checksums when present. Reading the data does not authenticate it. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Original file and section bytes. |
| lzma | partial | unsupported |  | Sections in the LZMA of EDK II, also with the filter for x86 code. |
| brotli | partial | unsupported |  | Sections in the Brotli of EDK II. |
| tiano | partial | unsupported |  | The compression of the UEFI specification and its variant with five position bits. |

### OLE compound storage (`ole-cfb`)

Epic #6 row: OLE/CFB compound storage. Provider: `compound-rs`. Raw OLE streams, including document-specific data. See [Compound storage](compound-storage.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The compound file signature and a valid version 3 or 4 sector layout. A file extension is not required. |
| list | partial |  | Storages and streams by directory ID, including empty and unknown streams. Allocation chains are checked without reading all payloads. |
| metadata | partial |  | The original UTF-16LE name bytes, directory ID, class ID, state and recorded FILETIME values. Control characters are shown by number. |
| read_stream | partial |  | Mini-stream and regular sectors in allocation order. Preview and hashing read the selected bytes. |
| raw_extract | partial |  | The original stream payloads, with the shared path and collision checks. There is no conversion to a document. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Readability, allocation and stream lengths only. The container has no payload checksums. Signatures are not validated. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | A document's encrypted data remains opaque. |
| header_encryption | unsupported |  | There is no header password. |
| solid_streams | unsupported |  | Streams have independent extents. |
| volumes | unsupported |  | A single compound file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps stream contents and hierarchy. The class, state and timestamps remain properties of the document. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Regular and mini-sector streams. |

### Email message (`eml`)

Epic #6 row: MIME/EML/MHT/MBox. Provider: `mail-rs`. Also: mime, rfc822, message. RFC 5322 and MIME messages with nested multiparts and attached messages, up to 32 levels. No remote content is fetched. See [Mail](mail.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | A header block with a field only mail has, a mailbox From line followed by a header, or the signature of a TNEF stream or a message base of The Bat!. A .eml, .mht or .mbox name opens a file whose first line is a header field. |
| list | partial |  | Every part of every message, numbered as IMAP numbers them. An attached message and each message of a mailbox are a raw .eml beside a folder of their parts. Names come from the part, or from the type when it has none, and are numbered when they repeat. |
| metadata | partial |  | Content type, charset, transfer encoding, disposition, stored name, Content-ID, Content-Location and positions; sender, recipients, date, subject and Message-ID of each message. No signature is checked. |
| read_stream | partial |  | Decode base64, quoted-printable and x-uuencode while reading. Nothing is rendered or fetched. |
| raw_extract | partial |  | Write each part's decoded bytes and each attached message as stored. |
| transformed_export | unsupported |  | Parts are exported as their transfer encoding decodes them; no other conversion. |
| test | partial |  | Read every part to its end. TNEF attribute checksums are checked on open; MIME has no checksums. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | S/MIME and PGP parts are listed as stored; nothing is decrypted. |
| header_encryption | unsupported |  | Mail has no header password. |
| solid_streams | unsupported |  | Each part is read on its own. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the part names and data. The date of the message can be restored as the time of the files. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | 7bit, 8bit and binary parts, and attached messages, as stored. |
| base64 | partial | unsupported |  | Characters outside the alphabet are skipped, as RFC 2045 says. |
| quoted-printable | partial | unsupported |  | Codes, soft line breaks and trailing blanks as RFC 2045 decodes them; line breaks stay as stored. |
| x-uuencode | partial | unsupported |  | The lines between begin and end, as Python's email package reads them. |

### MHTML web archive (`mht`)

Epic #6 row: MIME/EML/MHT/MBox. Provider: `mail-rs`. Pages saved as multipart/related. Parts are named by their Content-Location; links are kept as details and never followed. See [Mail](mail.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | A header block with a field only mail has, a mailbox From line followed by a header, or the signature of a TNEF stream or a message base of The Bat!. A .eml, .mht or .mbox name opens a file whose first line is a header field. |
| list | partial |  | Every part of every message, numbered as IMAP numbers them. An attached message and each message of a mailbox are a raw .eml beside a folder of their parts. Names come from the part, or from the type when it has none, and are numbered when they repeat. |
| metadata | partial |  | Content type, charset, transfer encoding, disposition, stored name, Content-ID, Content-Location and positions; sender, recipients, date, subject and Message-ID of each message. No signature is checked. |
| read_stream | partial |  | Decode base64, quoted-printable and x-uuencode while reading. Nothing is rendered or fetched. |
| raw_extract | partial |  | Write each part's decoded bytes and each attached message as stored. |
| transformed_export | unsupported |  | Parts are exported as their transfer encoding decodes them; no other conversion. |
| test | partial |  | Read every part to its end. TNEF attribute checksums are checked on open; MIME has no checksums. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | S/MIME and PGP parts are listed as stored; nothing is decrypted. |
| header_encryption | unsupported |  | Mail has no header password. |
| solid_streams | unsupported |  | Each part is read on its own. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the part names and data. The date of the message can be restored as the time of the files. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | 7bit, 8bit and binary parts, and attached messages, as stored. |
| base64 | partial | unsupported |  | Characters outside the alphabet are skipped, as RFC 2045 says. |
| quoted-printable | partial | unsupported |  | Codes, soft line breaks and trailing blanks as RFC 2045 decodes them; line breaks stay as stored. |
| x-uuencode | partial | unsupported |  | The lines between begin and end, as Python's email package reads them. |

### Mailbox (`mbox`)

Epic #6 row: MIME/EML/MHT/MBox. Provider: `mail-rs`. Also: mailbox. mboxo and mboxrd: a message starts at a From line after a blank line, or at one with a sender, a weekday and a time. Escaped >From lines stay as stored. See [Mail](mail.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | A header block with a field only mail has, a mailbox From line followed by a header, or the signature of a TNEF stream or a message base of The Bat!. A .eml, .mht or .mbox name opens a file whose first line is a header field. |
| list | partial |  | Every part of every message, numbered as IMAP numbers them. An attached message and each message of a mailbox are a raw .eml beside a folder of their parts. Names come from the part, or from the type when it has none, and are numbered when they repeat. |
| metadata | partial |  | Content type, charset, transfer encoding, disposition, stored name, Content-ID, Content-Location and positions; sender, recipients, date, subject and Message-ID of each message. No signature is checked. |
| read_stream | partial |  | Decode base64, quoted-printable and x-uuencode while reading. Nothing is rendered or fetched. |
| raw_extract | partial |  | Write each part's decoded bytes and each attached message as stored. |
| transformed_export | unsupported |  | Parts are exported as their transfer encoding decodes them; no other conversion. |
| test | partial |  | Read every part to its end. TNEF attribute checksums are checked on open; MIME has no checksums. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | S/MIME and PGP parts are listed as stored; nothing is decrypted. |
| header_encryption | unsupported |  | Mail has no header password. |
| solid_streams | unsupported |  | Each part is read on its own. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the part names and data. The date of the message can be restored as the time of the files. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | 7bit, 8bit and binary parts, and attached messages, as stored. |
| base64 | partial | unsupported |  | Characters outside the alphabet are skipped, as RFC 2045 says. |
| quoted-printable | partial | unsupported |  | Codes, soft line breaks and trailing blanks as RFC 2045 decodes them; line breaks stay as stored. |
| x-uuencode | partial | unsupported |  | The lines between begin and end, as Python's email package reads them. |

### Outlook PST (`pst`)

Epic #6 row: PST/OST. Provider: `outlook-rs`. Also: outlook, personal folders. Files of Outlook 2003 and later. Compared with libpff on files that Outlook and other programs wrote. What a damaged part lost is named. ArcForge registers no file type. See [Outlook files](outlook.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The signature, the kind and the version in the header. The extension does not matter. |
| list | partial |  | The folders from the one that Outlook shows as the top, and in each message its headers, text, HTML, RTF and attachments. An attached message is a folder. Folders that Outlook hides are under Other folders if they hold messages. |
| metadata | partial |  | Sender, recipients, subject, times and class of an item, type and Content-ID of an attachment, and the layout, encoding and password of the file. The user can choose how text without a recorded encoding is read. |
| read_stream | partial |  | Decode the blocks of a text or an attachment while reading. Nothing is rendered or fetched, and links are text. |
| raw_extract | partial |  | Write HTML and attachments as stored, RTF unpacked, text as UTF-8, and the properties of contacts, meetings and drafts as a text file. HTML or text that the store has only inside the RTF is taken out of it. |
| transformed_export | partial |  | Build an EML file of a message from its headers, texts and attachments. It is not the message as it was received. |
| test | partial |  | Read every part to its end. The CRC-32 of each page and block and the recorded sizes are compared. The format has no checksum of a whole message. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | An Outlook password does not encrypt the file, so ArcForge does not ask for it and says that the file has one. The two encodings of the format need no key and are read. S/MIME messages are listed as stored. A file that Windows Information Protection encrypts is refused by name. |
| header_encryption | unsupported |  | The lists have no encryption of their own. |
| solid_streams | unsupported |  | Each part is read on its own. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the names of folders and parts and the data. The date of a message can be restored as the time of its files. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Blocks without encoding, and with the two encodings of the format. |
| LZFu | partial | unsupported |  | The RTF of a message, with its recorded size and CRC-32. |

### Outlook PST (ANSI) (`pst-ansi`)

Epic #6 row: PST/OST. Provider: `outlook-rs`. Also: outlook 97. Files of Outlook 97 to 2002. No file that Outlook wrote was found, so this layout was checked only with files that a script of this project wrote and libpff read. See [Outlook files](outlook.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The signature, the kind and the version in the header. The extension does not matter. |
| list | partial |  | As in the Unicode layout. The names of folders have no recorded encoding: ArcForge takes the one that most messages name, and the user can choose another. |
| metadata | partial |  | Sender, recipients, subject, times and class of an item, type and Content-ID of an attachment, and the layout, encoding and password of the file. The user can choose how text without a recorded encoding is read. |
| read_stream | partial |  | Decode the blocks of a text or an attachment while reading. Nothing is rendered or fetched, and links are text. |
| raw_extract | partial |  | Write HTML and attachments as stored, RTF unpacked, text as UTF-8, and the properties of contacts, meetings and drafts as a text file. HTML or text that the store has only inside the RTF is taken out of it. |
| transformed_export | partial |  | Build an EML file of a message from its headers, texts and attachments. It is not the message as it was received. |
| test | partial |  | Read every part to its end. The CRC-32 of each page and block and the recorded sizes are compared. The format has no checksum of a whole message. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | An Outlook password does not encrypt the file, so ArcForge does not ask for it and says that the file has one. The two encodings of the format need no key and are read. S/MIME messages are listed as stored. A file that Windows Information Protection encrypts is refused by name. |
| header_encryption | unsupported |  | The lists have no encryption of their own. |
| solid_streams | unsupported |  | Each part is read on its own. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the names of folders and parts and the data. The date of a message can be restored as the time of its files. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Blocks without encoding, and with the two encodings of the format. |
| LZFu | partial | unsupported |  | The RTF of a message, with its recorded size and CRC-32. |

### Outlook OST (`ost`)

Epic #6 row: PST/OST. Provider: `outlook-rs`. Also: offline outlook. Files of Outlook 2003 to 2010. Compared with libpff on one file that Outlook wrote. A file with the layout of Outlook 97 to 2002 is refused by name, because no sample is known. ArcForge registers no file type. See [Outlook files](outlook.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The signature, the kind and the version in the header. The extension does not matter. |
| list | partial |  | As in a PST file, from the top folder of the mailbox. The file holds what Outlook had copied from the server, so a message can be there without its attachments. |
| metadata | partial |  | Sender, recipients, subject, times and class of an item, type and Content-ID of an attachment, and the layout, encoding and password of the file. The user can choose how text without a recorded encoding is read. |
| read_stream | partial |  | Decode the blocks of a text or an attachment while reading. Nothing is rendered or fetched, and links are text. |
| raw_extract | partial |  | Write HTML and attachments as stored, RTF unpacked, text as UTF-8, and the properties of contacts, meetings and drafts as a text file. HTML or text that the store has only inside the RTF is taken out of it. |
| transformed_export | partial |  | Build an EML file of a message from its headers, texts and attachments. It is not the message as it was received. |
| test | partial |  | Read every part to its end. The CRC-32 of each page and block and the recorded sizes are compared. The format has no checksum of a whole message. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | An Outlook password does not encrypt the file, so ArcForge does not ask for it and says that the file has one. The two encodings of the format need no key and are read. S/MIME messages are listed as stored. A file that Windows Information Protection encrypts is refused by name. |
| header_encryption | unsupported |  | The lists have no encryption of their own. |
| solid_streams | unsupported |  | Each part is read on its own. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the names of folders and parts and the data. The date of a message can be restored as the time of its files. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Blocks without encoding, and with the two encodings of the format. |
| LZFu | partial | unsupported |  | The RTF of a message, with its recorded size and CRC-32. |

### Outlook OST (2013) (`ost-2013`)

Epic #6 row: PST/OST. Provider: `outlook-rs`. Also: ost 4k. Files of Outlook 2013 and later, with pages of 4 KiB. Microsoft does not document this layout. Compared with libpff on three files that Outlook wrote. A file that Windows Information Protection encrypts is refused by name. See [Outlook files](outlook.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The signature, the kind and the version in the header. The extension does not matter. |
| list | partial |  | As in a PST file, from the top folder of the mailbox. The file holds what Outlook had copied from the server, so a message can be there without its attachments. |
| metadata | partial |  | Sender, recipients, subject, times and class of an item, type and Content-ID of an attachment, and the layout, encoding and password of the file. The user can choose how text without a recorded encoding is read. |
| read_stream | partial |  | Decode the blocks of a text or an attachment while reading. Nothing is rendered or fetched, and links are text. |
| raw_extract | partial |  | Write HTML and attachments as stored, RTF unpacked, text as UTF-8, and the properties of contacts, meetings and drafts as a text file. HTML or text that the store has only inside the RTF is taken out of it. |
| transformed_export | partial |  | Build an EML file of a message from its headers, texts and attachments. It is not the message as it was received. |
| test | partial |  | Read every part to its end. The CRC-32 of each page and block and the recorded sizes are compared. The format has no checksum of a whole message. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | An Outlook password does not encrypt the file, so ArcForge does not ask for it and says that the file has one. The two encodings of the format need no key and are read. S/MIME messages are listed as stored. A file that Windows Information Protection encrypts is refused by name. |
| header_encryption | unsupported |  | The lists have no encryption of their own. |
| solid_streams | unsupported |  | Each part is read on its own. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the names of folders and parts and the data. The date of a message can be restored as the time of its files. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Blocks without encoding, and with the two encodings of the format. |
| zlib | partial | unsupported |  | Packed blocks. One that does not unpack to its recorded size is refused. |
| LZFu | partial | unsupported |  | The RTF of a message, with its recorded size and CRC-32. |

### The Bat! message base (`tbb`)

Epic #6 row: TBB/TNEF-winmail.dat. Provider: `mail-rs`. Also: the bat, messages.tbb. Messages as they were received, deleted ones too, without the index of the base. Compared with TheBat::Read_TBB on a generated base and two that The Bat! wrote. An encrypted base is refused, because no description of one is public. ArcForge registers no file type. See [Mail](mail.md#message-bases-of-the-bat-1044).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | A header block with a field only mail has, a mailbox From line followed by a header, or the signature of a TNEF stream or a message base of The Bat!. A .eml, .mht or .mbox name opens a file whose first line is a header field. |
| list | partial |  | Every part of every message, numbered as IMAP numbers them. An attached message and each message of a mailbox are a raw .eml beside a folder of their parts. Names come from the part, or from the type when it has none, and are numbered when they repeat. |
| metadata | partial |  | Content type, charset, transfer encoding, disposition, stored name, Content-ID, Content-Location and positions; sender, recipients, date, subject and Message-ID of each message. No signature is checked. |
| read_stream | partial |  | Decode base64, quoted-printable and x-uuencode while reading. Nothing is rendered or fetched. |
| raw_extract | partial |  | Write each part's decoded bytes and each attached message as stored. |
| transformed_export | unsupported |  | Parts are exported as their transfer encoding decodes them; no other conversion. |
| test | partial |  | Read every part to its end. TNEF attribute checksums are checked on open; MIME has no checksums. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | S/MIME and PGP parts are listed as stored; nothing is decrypted. |
| header_encryption | unsupported |  | Mail has no header password. |
| solid_streams | unsupported |  | Each part is read on its own. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the part names and data. The date of the message can be restored as the time of the files. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | 7bit, 8bit and binary parts, and attached messages, as stored. |
| base64 | partial | unsupported |  | Characters outside the alphabet are skipped, as RFC 2045 says. |
| quoted-printable | partial | unsupported |  | Codes, soft line breaks and trailing blanks as RFC 2045 decodes them; line breaks stay as stored. |
| x-uuencode | partial | unsupported |  | The lines between begin and end, as Python's email package reads them. |

### TNEF winmail.dat (`tnef`)

Epic #6 row: TBB/TNEF-winmail.dat. Provider: `mail-rs`. Also: winmail.dat, ms-tnef. Message and attachment attributes with their checksums. Read the plain text and RTF bodies separately and use attachment properties for names, types and IDs. See [Mail](mail.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | A header block with a field only mail has, a mailbox From line followed by a header, or the signature of a TNEF stream or a message base of The Bat!. A .eml, .mht or .mbox name opens a file whose first line is a header field. |
| list | partial |  | Every part of every message, numbered as IMAP numbers them. An attached message and each message of a mailbox are a raw .eml beside a folder of their parts. Names come from the part, or from the type when it has none, and are numbered when they repeat. |
| metadata | partial |  | Content type, charset, transfer encoding, disposition, stored name, Content-ID, Content-Location and positions; sender, recipients, date, subject and Message-ID of each message. No signature is checked. |
| read_stream | partial |  | Decode base64, quoted-printable and x-uuencode while reading. Nothing is rendered or fetched. |
| raw_extract | partial |  | Write each part's decoded bytes and each attached message as stored. |
| transformed_export | unsupported |  | Parts are exported as their transfer encoding decodes them; no other conversion. |
| test | partial |  | Read every part to its end. TNEF attribute checksums are checked on open; MIME has no checksums. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | S/MIME and PGP parts are listed as stored; nothing is decrypted. |
| header_encryption | unsupported |  | Mail has no header password. |
| solid_streams | unsupported |  | Each part is read on its own. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the part names and data. The date of the message can be restored as the time of the files. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Attachments, attached Outlook messages as TNEF streams, plain text and stored RTF bodies. |
| LZFu | partial | unsupported |  | Compressed RTF message bodies with checked lengths, end reference and CRC. |

### PDF contents (`pdf`)

Epic #6 row: PDF attachments/annotations/scripts/metadata/images/media. Provider: `object-views-rs`. Choose --open-as pdf, or Look Inside in the window. Scripts are data and never run, and no address or outside file is opened. Encryption for certificates, inline images and forms in XFA are not read. See [PDF contents](pdf.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | unsupported |  | Choose pdf explicitly. A PDF opens as a document otherwise. |
| list | partial |  | Attachments from the list of attachments, page notes and associated files, scripts, XMP metadata, images, sounds and 3D models. All updates of the document count. |
| metadata | partial |  | Names, dates, descriptions, sizes and MD5 values of attachments, facts about images, and the addresses and outside files that the document names. |
| read_stream | partial |  | Decode one file as it is read, with Cancel inside it. |
| raw_extract | partial |  | Attachments, metadata and models as they were added. JPEG and JPEG 2000 images are files at once. Other images and sounds are bare samples or data without a file header. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Decode every file and compare the size and MD5 that the document gives for an attachment and the Adler-32 of Flate data. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | partial |  | The standard encryption with a password: RC4 with 40 to 128 bits, AES-128 and AES-256. Both passwords open a document. When only the attachments are encrypted, the list opens and a file asks for the password. |
| header_encryption | partial |  | The names are encrypted too, so the list needs the password. A document that only limits what a reader may do needs none. |
| solid_streams | unsupported |  | Each file is packed alone. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extracted files get names and data. The dates of attachments can be restored. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Data without a filter, and image data as it is. |
| deflate | partial | unsupported |  | Flate with PNG and TIFF predictors. |
| lzw | partial | unsupported |  | LZW with both code changes and the predictors. |
| run-length | partial | unsupported |  | RunLength. |
| ascii85 | partial | unsupported |  | ASCII85. |
| ascii-hex | partial | unsupported |  | ASCIIHex. |

### Egosoft X catalog (`egosoft-cat`)

Epic #6 row: Egosoft CAT/PCK/PBD/PBB; FreeSpace VP; Relic BIG/SGA. Provider: `game-archives-rs`. Also: cat. The catalogs of X2, X3, X Rebirth and X4, each on its own: ArcForge does not lay several over each other as the games do. See [Game archives](game-archives.md#egosoft-x-catalogs).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The format has no signature. A file that ends in .cat is one when every line of it fits, for X2 and X3 after its mask is removed. |
| list | partial |  | The files with their paths. A file whose data is not all in the data file is marked. Names have no recorded encoding, so the user can choose one. |
| metadata | partial |  | Sizes and places. X Rebirth and X4 have dates in UTC and MD5, too. |
| read_stream | partial |  | Files as they are, one at a time. A packed file or an archive among them opens in place. |
| raw_extract | partial |  | Copy the files through the shared placement and collision policy. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Compare each selected file of X Rebirth and X4 with its MD5. The catalogs of X2 and X3 have no checksum, and the result says so. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The data of X2 and X3 is masked with a constant, which is no encryption. |
| header_encryption | unsupported |  | The list of X2 and X3 is masked with a constant, which is no encryption. |
| solid_streams | unsupported |  | Each file is stored on its own. |
| volumes | partial |  | The files are in a .dat file with the name of the catalog. It is found beside the catalog, and the user can give it when it is elsewhere. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Dates can be restored. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Files as they are, for X2 and X3 after the mask is removed. |

### Egosoft packed file (`egosoft-pck`)

Epic #6 row: Egosoft CAT/PCK/PBD/PBB; FreeSpace VP; Relic BIG/SGA. Provider: `game-archives-rs`. Also: pbd, pbb. Masked files of X2 and X3. Without a mask they are gzip files and open as such. See [Game archives](game-archives.md#egosoft-packed-files).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The start of a gzip stream after the mask of the first byte is removed. The name does not matter. |
| list | partial |  | The one file, with the name that the games look for: .xml, .txt or .dds for a .pck by its contents, .bod for a .pbd and .bob for a .pbb. |
| metadata | partial |  | The size, the date in UTC, CRC-32 and the mask. |
| read_stream | partial |  | The unpacked file. |
| raw_extract | partial |  | Unpack the file through the shared placement and collision policy. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Compare the file with its size and CRC-32. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The file is masked with a byte that it starts with, which is no encryption. |
| header_encryption | unsupported |  | The format has no encrypted header. |
| solid_streams | unsupported |  | A packed file holds one file. |
| volumes | unsupported |  | A packed file is one file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | The date can be restored. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| deflate | partial | unsupported |  | The gzip stream after the mask is removed. |

### FreeSpace VP (`freespace-vp`)

Epic #6 row: Egosoft CAT/PCK/PBD/PBB; FreeSpace VP; Relic BIG/SGA. Provider: `game-archives-rs`. Also: vp. Version 2. Other versions are refused by name. Files that FreeSpace Open compressed are named and not read, because no free description of that form was found. See [Game archives](game-archives.md#freespace-vp).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The name VPVP and a version at the start of the file. |
| list | partial |  | The files and folders with their dates. When a row of the list is damaged, the files before it are shown. Names have no recorded encoding, so the user can choose one. |
| metadata | partial |  | Sizes, places and dates in UTC. |
| read_stream | partial |  | Files as they are, one at a time. An archive among them opens in place. |
| raw_extract | partial |  | Copy the files through the shared placement and collision policy. A file that FreeSpace Open compressed is left out, and the report says why. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Read each selected file and compare its size. The format has no checksum, and the result says so. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | No encryption is known in this format. |
| header_encryption | unsupported |  | The list is not encrypted. |
| solid_streams | unsupported |  | Each file is stored on its own. |
| volumes | unsupported |  | An archive is one file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Dates can be restored. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Files as they are. |

### Homeworld BIG (`homeworld-big`)

Epic #6 row: Egosoft CAT/PCK/PBD/PBB; FreeSpace VP; Relic BIG/SGA. Provider: `game-archives-rs`. Also: big. The archives of Homeworld and Cataclysm. The archives of Homeworld Classic have the same signature and another list, and they are refused by name. See [Game archives](game-archives.md#homeworld-big).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The name RBF1.23 at the start of the file. |
| list | partial |  | The files with their paths and dates. A file whose row does not fit the archive gets a number as its name. Names have no recorded encoding, so the user can choose one. |
| metadata | partial |  | Sizes, places, dates in UTC and the method. |
| read_stream | partial |  | Stored files as they are, and packed files unpacked, one at a time. An archive among them opens in place. |
| raw_extract | partial |  | Copy or unpack the files through the shared placement and collision policy. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Read each selected file and compare its size. The format has checksums of the names and none of the data, and the result says so. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Names are masked with a constant, and the data is not. |
| header_encryption | unsupported |  | The list is not encrypted. |
| solid_streams | unsupported |  | Each file is packed on its own. |
| volumes | unsupported |  | An archive is one file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Dates can be restored. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Files as they are. |
| lzss | partial | unsupported |  | The packing of the game, with a window of 4 KiB. |

### Relic SGA (`relic-sga`)

Epic #6 row: Egosoft CAT/PCK/PBD/PBB; FreeSpace VP; Relic BIG/SGA. Provider: `game-archives-rs`. Also: sga. Version 2 of Homeworld 2 and Dawn of War. Later versions are refused by name. See [Game archives](game-archives.md#relic-sga).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The name _ARCHIVE at the start of the file. |
| list | partial |  | The files and folders. The drives of an archive are folders when it has more than one. When a part of the table is damaged, the files before it are shown. |
| metadata | partial |  | The title, sizes, places, dates in UTC, CRC-32 and the method. |
| read_stream | partial |  | Stored files as they are, and zlib files unpacked, one at a time. An archive among them opens in place. |
| raw_extract | partial |  | Copy or unpack the files through the shared placement and collision policy. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Compare each selected file with its CRC-32. A test of the whole archive compares the MD5 of the table and the data, too. A file without a CRC-32 is named as not verified. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | No encryption is known in version 2. |
| header_encryption | unsupported |  | The table is not encrypted. |
| solid_streams | unsupported |  | Each file is packed on its own. |
| volumes | unsupported |  | An archive is one file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Dates can be restored. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Files as they are. |
| zlib | partial | unsupported |  | Files packed with zlib. |

### Valve VPK (`vpk`)

Epic #6 row: Valve VPK/GCF/WAD/XZP/PAK/BSP/VBSP. Provider: `game-archives-rs`. Versions 1 and 2. Other versions are refused by name. The signature of version 2 and hashes that are not MD5 are named and not compared. See [Game archives](game-archives.md#valve-vpk).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The VPK signature at the start of the file with the list. |
| list | partial |  | The files in their folders, also when a numbered file is missing. A list that is damaged is shown up to the damage. Names have no recorded encoding, so the user can choose one. |
| metadata | partial |  | Sizes, the CRC-32 and the place of each file. The version, and which checksums of version 2 are compared. |
| read_stream | partial |  | Files from the list, from the data after it and from the numbered files, one at a time. An archive among them opens in place. |
| raw_extract | partial |  | Copy the files through the shared placement and collision policy. A file whose numbered file is missing is left out, and the report names what is missing. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Read each selected file and compare its CRC-32. A test of the whole archive compares the MD5 of the blocks of data and of the file with the list, too. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | No encryption is known in this format. |
| header_encryption | unsupported |  | The list is not encrypted. |
| solid_streams | unsupported |  | Each file is stored on its own. |
| volumes | partial |  | The numbered files are found by the name of the file with the list, in a folder or inside another archive. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | The format records no times or attributes, so files get the defaults of the file system. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Files as they are. |

### PAK and WAD of Quake and Doom (`quake-pak`)

Epic #6 row: Valve VPK/GCF/WAD/XZP/PAK/BSP/VBSP. Provider: `object-views-rs`. Also: wad, wad2, wad3, iwad, pwad. Read-only Quake PAK and WAD2, GoldSrc WAD3 and Doom IWAD and PWAD. No compressed lumps or texture conversion. See [game engine archives](research/game-archives.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Quake PACK directories and WAD2, WAD3, IWAD or PWAD headers. A .pak filename alone is ambiguous. |
| list | partial |  | Stored PAK files and uncompressed WAD lumps with separate entry IDs. |
| metadata | partial |  | Directory order, byte offsets and WAD lump types. |
| read_stream | partial |  | Preview and hash the stored member. |
| raw_extract | partial |  | Export the stored bytes. Repeated names keep separate entry IDs and share the output collision rules. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Check structure and lengths and read the payloads. There is no per-member integrity claim. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Opaque bytes only. |
| header_encryption | unsupported |  | No header password. |
| solid_streams | unsupported |  | Independent file ranges. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Stored files and lumps. |

### Quake and Source maps (`bsp`)

Epic #6 row: Valve VPK/GCF/WAD/XZP/PAK/BSP/VBSP. Provider: `game-archives-rs`. Also: vbsp. Versions 29 and 30 of Quake and GoldSrc, and the maps of the Source engine. The table of Left 4 Dead 2 is refused by name, and so is a lump with an unknown mark. Geometry and textures are not converted. See [Game archives](game-archives.md#maps-of-quake-goldsrc-and-source).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The name VBSP of a Source map. A Quake or GoldSrc map has only a small number there, so its whole table of lumps must fit, too. |
| list | partial |  | The lumps that have data, under their numbers and what they hold. A number that means different things in different engines has no name. Lumps that newer map compilers add behind a Quake map are listed under their own names. |
| metadata | partial |  | Sizes and places. The version of the map and of its lumps, and the revision of a Source map. |
| read_stream | partial |  | Lumps as they are, or unpacked when the map compiler packed them with LZMA. The ZIP inside a Source map opens in place. |
| raw_extract | partial |  | Copy the lumps through the shared placement and collision policy. A lump with an unknown mark is left out, and the report says why. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Read each selected lump and compare its size. The format has no checksum, and the result says so. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | No encryption is known in this format. |
| header_encryption | unsupported |  | The table is not encrypted. |
| solid_streams | unsupported |  | Each lump is stored or packed on its own. |
| volumes | unsupported |  | A map is one file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | The format records no times or attributes, so files get the defaults of the file system. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Lumps as they are. |
| lzma | partial | unsupported |  | Lumps of a compressed Source map. |

### MPQ archive (`mpq`)

Epic #6 row: MPQ/MoPaQ/relevant SC2 variants. Provider: `engines-rs`. Also: mopaq, sc2replay, sc2map, s2ma, w3x, w3m. Versions 1 to 4 with the hash table and the block table or with only HET and BET, StarCraft II replays and maps, and Warcraft III maps. An encrypted file is read when its name is in the list of the archive, because the key is made from the name. Patches of World of Warcraft are refused by name. CASC is another format. ArcForge registers no file type. See [Game engine archives](game-engines.md#mpq).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The signature at the start of the file, or after the 512 bytes of a Warcraft III map. |
| list | partial |  | The files in their folders, with the names from the list in the archive. A file without a name gets a number. |
| metadata | partial |  | Sizes, the language of a file, and the version and the sector size of the archive. |
| read_stream | partial |  | Decoded files. An archive among them opens from a decoded copy. |
| raw_extract | partial |  | Copy the files as they are stored through the shared placement and collision policy. |
| transformed_export | unsupported |  | Textures, sounds and models keep the form that the engine uses. |
| test | partial |  | Decode each file and compare the CRC-32 and MD5 of (attributes), the checksums of the sectors and the MD5 of the stored data, as far as the archive has them. A file with none is reported as not checked. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no password. The key of an encrypted file is made from its name, and the file is read if the archive has the name. |
| header_encryption | unsupported |  | The tables are encrypted with a constant of the format, and they are read. |
| solid_streams | unsupported |  | Each file is compressed on its own. |
| volumes | unsupported |  | The format has no volumes. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data, which is all that the format has. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Files that are not compressed. |
| mpq | partial | unsupported |  | zlib, bzip2, PKWARE, sparse, Huffman and ADPCM, alone or together, and LZMA, chosen for each sector. |
| pkware | partial | unsupported |  | Files of old archives that have only this method. |

### Ren'Py archive (`renpy`)

Epic #6 row: Ren'Py RPA/RGSS/Zanzarah PAK/Godot PCK/WolfRPG/Unity. Provider: `engines-rs`. Also: rpa, rpi. Versions 1.0, 2.0 and 3.0. The index is a Python pickle: ArcForge reads the plain data in it, refuses anything else and runs nothing. Versions that other programs made up, such as 3.2 and 4.0, are refused by name. ArcForge registers no file type. See [Game engine archives](game-engines.md#renpy).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The signature at the start of the file. The index of version 1.0 has none, so it needs the extension .rpi and an index that fits its data. |
| list | partial |  | The files in their folders, from the index. |
| metadata | partial |  | Sizes, and the version of the archive. For version 1.0, the name of the file with the data. |
| read_stream | partial |  | Files as they are stored. An archive among them opens in place. |
| raw_extract | partial |  | Copy the files as they are stored through the shared placement and collision policy. |
| transformed_export | unsupported |  | Textures, sounds and models keep the form that the engine uses. |
| test | partial |  | Read each file and compare its length. The format has no checksum, so a file is reported as not checked. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. The key in the header of version 3.0 only hides the index. |
| header_encryption | unsupported |  | The key in the header of version 3.0 is used. It is no password. |
| solid_streams | unsupported |  | Each file is stored on its own. |
| volumes | unsupported |  | The format has no volumes. An archive of version 1.0 has its index in an .rpi file and its data in an .rpa file beside it. Open the .rpi file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data, which is all that the format has. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Files as they are. |

### RPG Maker archive (`rpg-maker`)

Epic #6 row: Ren'Py RPA/RGSS/Zanzarah PAK/Godot PCK/WolfRPG/Unity. Provider: `engines-rs`. Also: rgssad, rgss2a, rgss3a. Version 1 of RPG Maker XP and VX, and version 3 of VX Ace. The keys are a constant of the format or in the file. Older names can be in Shift JIS: choose the filename encoding. ArcForge registers no file type. See [Game engine archives](game-engines.md#rpg-maker).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The signature at the start of the file. |
| list | partial |  | The files in their folders. Version 1 has no list, so ArcForge goes from file to file. |
| metadata | partial |  | Sizes, and the version of the archive. |
| read_stream | partial |  | Files with the mask of the format taken off. An archive among them opens from a decoded copy. |
| raw_extract | partial |  | Copy the files as they are stored through the shared placement and collision policy. |
| transformed_export | unsupported |  | Textures, sounds and models keep the form that the engine uses. |
| test | partial |  | Read each file and compare its length. The format has no checksum, so a file is reported as not checked. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no password. Its files are masked with a key that is in the file, and they are read. |
| header_encryption | unsupported |  | Names and sizes are masked with a constant or a key in the header, and they are read. |
| solid_streams | unsupported |  | Each file is stored on its own. |
| volumes | unsupported |  | The format has no volumes. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data, which is all that the format has. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Files under the mask of the format. |

### Godot PCK (`godot-pck`)

Epic #6 row: Ren'Py RPA/RGSS/Zanzarah PAK/Godot PCK/WolfRPG/Unity. Provider: `engines-rs`. Versions 1 to 4, alone or at the end of a program. Imported pictures and sounds keep the form that Godot uses. Encrypted files, sparse packages and the entries of a patch are named and not read. Egosoft's .pck is another format, and ArcForge registers no file type. See [Game engine archives](game-engines.md#godot-pck).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The signature at the start of the file. In a Windows or Linux program, the length and the signature at its end, or the section of a signed one. |
| list | partial |  | The files in their folders, from the list in the PCK. |
| metadata | partial |  | Sizes, the MD5 of each file, and the versions of the PCK and of Godot. |
| read_stream | partial |  | Files as they are stored. An archive among them opens in place. |
| raw_extract | partial |  | Copy the files as they are stored through the shared placement and collision policy. |
| transformed_export | unsupported |  | Textures, sounds and models keep the form that the engine uses. |
| test | partial |  | Read each file and compare its MD5. A file without one is reported as not checked. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | An encrypted file is listed and not read. Its key is in the game and not in the PCK, and ArcForge does not look for it. |
| header_encryption | unsupported |  | A PCK with an encrypted list of files is refused by name. |
| solid_streams | unsupported |  | Each file is stored on its own. |
| volumes | unsupported |  | A sparse PCK lists files that are beside it. They are named and not read. No sample of one was found. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data, which is all that the format has. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Files as they are. |

### Unity bundle (`unity`)

Epic #6 row: Ren'Py RPA/RGSS/Zanzarah PAK/Godot PCK/WolfRPG/Unity. Provider: `engines-rs`. Also: unity3d, assetbundle, unityraw, unityweb. UnityFS 6 to 9, UnityRaw and UnityWeb 1 to 3, and UnityWebData 1.0. The files are Unity's own: ArcForge does not list the objects in them and does not convert pictures, sounds and models. LZHAM blocks and the encryption of Unity China are refused by name. ArcForge registers no file type. See [Game engine archives](game-engines.md#unity).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The signature at the start of the file. |
| list | partial |  | The files that Unity put into the bundle, in the order of their data. |
| metadata | partial |  | Sizes, the versions of the bundle and of Unity, and the compression. |
| read_stream | partial |  | Unpacked files. An archive among them opens in place if the bundle is not compressed, and from an unpacked copy otherwise. |
| raw_extract | partial |  | Copy the files as they are stored through the shared placement and collision policy. |
| transformed_export | unsupported |  | Textures, sounds and models keep the form that the engine uses. |
| test | partial |  | Unpack each file and compare its length. The format has no checksum, so a file is reported as not checked. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | A bundle with the encryption of Unity China is refused by name. The key is not in the bundle. |
| header_encryption | unsupported |  | The list of the files is not encrypted. |
| solid_streams | partial |  | The files share blocks. For one file ArcForge unpacks the LZ4 blocks that have it, or an LZMA block from its start. Extract All unpacks an LZMA block once. |
| volumes | unsupported |  | The format has no volumes. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data, which is all that the format has. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Blocks as they are. |
| lz4 | partial | unsupported |  | Blocks of LZ4 and LZ4HC, 128 KiB each in the files of Unity. |
| lzma | partial | unsupported |  | One block for all files in the bundles of Unity. |
| zstd | partial | unsupported |  | Blocks of Zstandard, in test files of the newest Unity. |

### Zanzarah PAK (`zanzarah`)

Epic #6 row: Ren'Py RPA/RGSS/Zanzarah PAK/Godot PCK/WolfRPG/Unity. Provider: `game-archives-rs`. Also: pak. The archives of Zanzarah: The Hidden Portal. See [Game archives](game-archives.md#zanzarah-pak).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The format has no signature. A file is one when its whole list fits it and the first file starts as the files of this format do. |
| list | partial |  | The files with their paths, without the step to the folder above that each path starts with. Names have no recorded encoding, so the user can choose one. |
| metadata | partial |  | Sizes and places. The format has no dates or attributes. |
| read_stream | partial |  | Files as they are, one at a time. An archive among them opens in place. |
| raw_extract | partial |  | Copy the files through the shared placement and collision policy. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Read each selected file and compare its size. The format has no checksum, and the result says so. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | No encryption is known in this format. |
| header_encryption | unsupported |  | The list is not encrypted. |
| solid_streams | unsupported |  | Each file is stored on its own. |
| volumes | unsupported |  | An archive is one file. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | The format has no dates or attributes. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Files as they are. |

### ASAR (`asar`)

Epic #6 row: AR/DEB/CPIO/CPGZ/RPM/XAR. Provider: `asar-rs`. Also: electron. The archives of Electron apps. ArcForge registers no file type. See [ASAR archives](asar.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The format has no signature. A file is one when the four lengths at its start fit each other and a JSON object follows. |
| list | partial |  | Files, folders and links in the order of the list. A file that lies beside the archive and is missing there says so. |
| metadata | partial |  | Sizes, the SHA-256 of each file, which files are programs, and where the data is. The format has no dates. |
| read_stream | partial |  | Files as they are stored, in the archive or in the folder beside it. Each is compared with its size and with the SHA-256 of the whole and of its blocks. |
| raw_extract | partial |  | Files, folders and links through the shared placement and collision policy. A link that leads out of the destination is left out and reported. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Read each selected file and compare its size and SHA-256. A file without one is reported as not checked. |
| create | unsupported |  | ArcForge does not make new ASAR archives. |
| rewrite | partial |  | Deletes, renames, moves, adds and replaces files and makes folders. The data of the other files, the order of the list and fields that ArcForge does not know are kept, and new files get the SHA-256 of all of it and of its blocks. A file beside the archive is not changed. An app can compare the archive with a checksum or signature that ArcForge cannot update, so the first save warns. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | The format has no encryption. |
| header_encryption | unsupported |  | The format has no encryption. |
| solid_streams | unsupported |  | Each file is stored on its own. Files with the same contents can share their data. |
| volumes | unsupported |  | The format has no volumes. Files that are not in the archive are read from the folder with its name and .unpacked beside it. |
| comments | unsupported |  | The format has no comments. |
| metadata_preservation | partial |  | Paths, links and which files are programs, which is all that the format has. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | partial |  | Files as they are. |

### BinHex (`binhex`)

Epic #6 row: SIT/SITX/HQX/MacBinary/AppleDouble/resource forks. Provider: `mac-files-rs`. Also: binhex4. BinHex 4.0 in one file, with or without a message before the text. The parts of a file that was posted in several messages are not joined. See [Classic Mac files](mac-files.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The BinHex line, the signature of AppleSingle and AppleDouble, or the header checksum of MacBinary II and III. MacBinary I has neither, so its header must follow every rule and both forks must fit the file. A .hqx name opens BinHex text without its line. |
| list | partial |  | The one file under its stored name, and a ._name item with its resource fork and Finder information when it has any. |
| metadata | partial |  | Type, creator, Finder flags, dates, comment, and the locked and protected marks, as far as the format keeps them. |
| read_stream | partial |  | Read the forks where they are. Decode BinHex while reading. |
| raw_extract | partial |  | Write the data fork. The resource fork and the Finder information follow the choice for macOS metadata. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Read both forks to their end. BinHex has a CRC for each; the other formats have no checksum for the forks. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | These formats have no encryption. |
| header_encryption | unsupported |  | These formats have no encryption. |
| solid_streams | unsupported |  | One file. BinHex decodes past the data fork to read the resource fork. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | A Finder comment is shown in the inspector. It cannot be edited, and it is not written to the extracted file. |
| metadata_preservation | partial |  | On macOS, extraction gives the file its resource fork and Finder information. Elsewhere they can be kept as a ._name file. Modification times can be restored, and those without a time zone are taken for the local time of this computer. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| BinHex | partial | unsupported |  | Six bits for each character and runs of one byte. The text of both forks is one stream. |

### MacBinary (`macbinary`)

Epic #6 row: SIT/SITX/HQX/MacBinary/AppleDouble/resource forks. Provider: `mac-files-rs`. Also: x-macbinary. Versions I, II and III, under any name; most are called .bin. See [Classic Mac files](mac-files.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The BinHex line, the signature of AppleSingle and AppleDouble, or the header checksum of MacBinary II and III. MacBinary I has neither, so its header must follow every rule and both forks must fit the file. A .hqx name opens BinHex text without its line. |
| list | partial |  | The one file under its stored name, and a ._name item with its resource fork and Finder information when it has any. |
| metadata | partial |  | Type, creator, Finder flags, dates, comment, and the locked and protected marks, as far as the format keeps them. |
| read_stream | partial |  | Read the forks where they are. Decode BinHex while reading. |
| raw_extract | partial |  | Write the data fork. The resource fork and the Finder information follow the choice for macOS metadata. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Read both forks to their end. BinHex has a CRC for each; the other formats have no checksum for the forks. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | These formats have no encryption. |
| header_encryption | unsupported |  | These formats have no encryption. |
| solid_streams | unsupported |  | One file. BinHex decodes past the data fork to read the resource fork. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | A Finder comment is shown in the inspector. It cannot be edited, and it is not written to the extracted file. |
| metadata_preservation | partial |  | On macOS, extraction gives the file its resource fork and Finder information. Elsewhere they can be kept as a ._name file. Modification times can be restored, and those without a time zone are taken for the local time of this computer. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Both forks as stored. |

### AppleSingle (`applesingle`)

Epic #6 row: SIT/SITX/HQX/MacBinary/AppleDouble/resource forks. Provider: `mac-files-rs`. Versions 1 and 2, under any name. See [Classic Mac files](mac-files.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The BinHex line, the signature of AppleSingle and AppleDouble, or the header checksum of MacBinary II and III. MacBinary I has neither, so its header must follow every rule and both forks must fit the file. A .hqx name opens BinHex text without its line. |
| list | partial |  | The one file under its stored name, and a ._name item with its resource fork and Finder information when it has any. |
| metadata | partial |  | Type, creator, Finder flags, dates, comment, and the locked and protected marks, as far as the format keeps them. |
| read_stream | partial |  | Read the forks where they are. Decode BinHex while reading. |
| raw_extract | partial |  | Write the data fork. The resource fork and the Finder information follow the choice for macOS metadata. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Read both forks to their end. BinHex has a CRC for each; the other formats have no checksum for the forks. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | These formats have no encryption. |
| header_encryption | unsupported |  | These formats have no encryption. |
| solid_streams | unsupported |  | One file. BinHex decodes past the data fork to read the resource fork. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | A Finder comment is shown in the inspector. It cannot be edited, and it is not written to the extracted file. |
| metadata_preservation | partial |  | On macOS, extraction gives the file its resource fork and Finder information. Elsewhere they can be kept as a ._name file. Modification times can be restored, and those without a time zone are taken for the local time of this computer. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Both forks as stored. |

### AppleDouble (`appledouble`)

Epic #6 row: SIT/SITX/HQX/MacBinary/AppleDouble/resource forks. Provider: `mac-files-rs`. A `._name` file opened on its own. It holds no data fork, so only the metadata is listed. Inside an archive such an item is [macOS metadata](apple-double.md). See [Classic Mac files](mac-files.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | The BinHex line, the signature of AppleSingle and AppleDouble, or the header checksum of MacBinary II and III. MacBinary I has neither, so its header must follow every rule and both forks must fit the file. A .hqx name opens BinHex text without its line. |
| list | partial |  | The one file under its stored name, and a ._name item with its resource fork and Finder information when it has any. |
| metadata | partial |  | Type, creator, Finder flags, dates, comment, and the locked and protected marks, as far as the format keeps them. |
| read_stream | partial |  | Read the forks where they are. Decode BinHex while reading. |
| raw_extract | partial |  | Write the data fork. The resource fork and the Finder information follow the choice for macOS metadata. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Read both forks to their end. BinHex has a CRC for each; the other formats have no checksum for the forks. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | These formats have no encryption. |
| header_encryption | unsupported |  | These formats have no encryption. |
| solid_streams | unsupported |  | One file. BinHex decodes past the data fork to read the resource fork. |
| volumes | unsupported |  | A single file. |
| comments | unsupported |  | A Finder comment is shown in the inspector. It cannot be edited, and it is not written to the extracted file. |
| metadata_preservation | partial |  | On macOS, extraction gives the file its resource fork and Finder information. Elsewhere they can be kept as a ._name file. Modification times can be restored, and those without a time zone are taken for the local time of this computer. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | The metadata as stored. |

### StuffIt archive (`stuffit`)

Epic #6 row: SIT/SITX/HQX/MacBinary/AppleDouble/resource forks. Provider: `stuffit-rs`. StuffIt 1.5 to 4.5 and StuffIt 5 to 7, on their own, in an envelope such as BinHex, or in another archive. Methods 5, 6 and 8, passwords, segments and self-extracting programs for Windows are not read. See [StuffIt archives](stuffit.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | Both signatures of StuffIt 1.5 to 4.5, or the text at the start of StuffIt 5 to 7. A self-extracting `.sea` file starts with them too. A program for Windows is not searched. |
| list | partial |  | Files and folders, and a ._name item for a resource fork or Finder information. Where a header is damaged, the items before it are listed with a warning. |
| metadata | partial |  | Type, creator, Finder flags, dates, the method and CRC-16 of the data fork, and the comment of a file in StuffIt 5. |
| read_stream | partial |  | Read each fork on its own. A fork that is encrypted or in another method is named with the reason, and the others stay readable. |
| raw_extract | partial |  | Write the data forks. The resource forks and the Finder information follow the choice for macOS metadata. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Read both forks of every file and check their CRC-16, or the CRC-32 that Arsenic has in its data. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | unsupported |  | Encrypted forks are listed and named as encrypted. ArcForge does not take a password for them. |
| header_encryption | unsupported |  | StuffIt does not encrypt its headers. |
| solid_streams | unsupported |  | Each fork is compressed on its own. |
| volumes | unsupported |  | The segments of StuffIt are not joined. |
| comments | unsupported |  | The comment of a file is shown in the inspector. It cannot be edited. Where an archive comment would be is not known. |
| metadata_preservation | partial |  | On macOS, extraction gives a file its resource fork and Finder information. Elsewhere they can be kept as a ._name file. Modification times can be restored, and those without a time zone are taken for the local time of this computer. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Method 0. |
| RLE90 | partial | unsupported |  | Method 1. Not checked with a file that StuffIt wrote. |
| LZW | partial | unsupported |  | Method 2. Not checked with a file that StuffIt wrote. |
| Huffman | partial | unsupported |  | Method 3. Not checked with a file that StuffIt wrote. |
| LZ+Huffman | partial | unsupported |  | Method 13. |
| Deflate | partial | unsupported |  | Method 14. Not checked with a file that StuffIt wrote. |
| Arsenic | partial | unsupported |  | Method 15, in blocks of up to 16 MiB. |

### ACE (`ace`)

Epic #6 row: ACE/classic ARC/HA. Provider: `ace-rs`. Archives of ACE 1 and 2 in one file, in volumes or after a program. ArcForge does not register .ace with the system, as a train simulator uses it for pictures. See [ACE archives](ace.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | A main header with its signature and a CRC that is right, at the start of the file or after the program of a self-extracting archive. |
| list | partial |  | Files and folders from their headers, each compared with its CRC. Names have no recorded encoding, so the user can choose one. A list that ends at damage says so. |
| metadata | partial |  | Sizes, methods, CRC-32, times, DOS attributes, the host system, the version of ACE, the volumes and the comments. Windows access rights and recovery records are named and not used. |
| read_stream | partial |  | Files of ACE 1 and 2, each compared with its size and CRC-32. The dictionary is at most 4 MiB. A file of a solid archive decodes the ones before it. |
| raw_extract | partial |  | Files and folders through the shared placement and collision policy. A name with a drive, a leading separator or `..` is refused. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Read each selected file and compare its size and CRC-32. An archive cut off or damaged after its last listed file is reported as damaged. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Recovery records are named and not used. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | partial |  | A file with a password is read with the one given once for the session. ACE has no value to check a password with, so a wrong one shows as a file that does not match its CRC-32. |
| header_encryption | unsupported |  | ACE headers are never encrypted. |
| solid_streams | partial |  | Read. When a file in front is damaged, the later ones are still tried, and the CRC-32 of each says whether it is right. |
| volumes | partial |  | Sets named .ace, .c00 to .c99, then .100, opened from any volume. A volume that is missing or of another set is named, and the files that do not need it are read. Volumes are not written. |
| comments | unsupported |  | The comments of the archive and of its files are shown, as text when they are ASCII or UTF-8 and as bytes otherwise. They cannot be edited. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Times can be restored. They have no time zone and are taken for the local time of this computer. DOS attributes are shown. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Method 0. |
| ace1 | partial | unsupported |  | Method 1, matches with Huffman codes. |
| ace2 | partial | unsupported |  | Method 2, which adds blocks for differences, programs, sound and pictures. |

### ARC (`arc`)

Epic #6 row: ACE/classic ARC/HA. Provider: `arc-rs`. Archives of ARC, PKARC, PKPAK and PAK. Not FreeArc, and not the variants Spark and ArcMac. Methods 10 and 11 are named and not read. ArcForge does not register .arc with the system, as other programs use it too. See [ARC archives](arc.md).

| Operation | Status | Evidence or issue | Note |
| --- | --- | --- | --- |
| detect | partial |  | A header at the start of the file, and the start of another one, or the end of the file, where its data ends. In a file named .arc, .ark or .pak the first header is enough. The archive can be after the program of a self-extracting one. FreeArc uses .arc as well and is not taken for ARC. |
| list | partial |  | Files from their headers, which have no checksum. Names have no recorded encoding, so the user can choose one. The folders of PAK and of ARC 6 are read. A list that ends at damage says so. |
| metadata | partial |  | Sizes, methods, CRC-16, times and the comments of PKPAK and PAK. The records that ARC 6 and later add are counted and not read. |
| read_stream | partial |  | Methods 1 to 9, one file at a time, each compared with its size and CRC-16. Methods 10 and 11 of PAK are named and not read. |
| raw_extract | partial |  | Files and folders through the shared placement and collision policy. A file that is not read is left out and reported. |
| transformed_export | unsupported |  | Files are exported with their original bytes; there is no converted representation to offer. |
| test | partial |  | Read each selected file and compare its size and CRC-16. An archive cut off or damaged after its last listed file is reported as damaged. |
| create | unsupported |  | Read only. |
| rewrite | unsupported |  | Read only. |
| repair | unsupported |  | Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered. |

| Feature | Status | Issue | Note |
| --- | --- | --- | --- |
| content_encryption | partial |  | The archive does not say which files have a password. A file that does not match its CRC-16 is reported as damaged or with a password, and the password can be given then or when the archive opens. |
| header_encryption | unsupported |  | ARC headers are never encrypted. |
| solid_streams | unsupported |  | Each file is compressed on its own. |
| volumes | unsupported |  | An ARC archive is one file. |
| comments | unsupported |  | The comments that PKPAK and PAK add are shown, as text when they are ASCII or UTF-8 and as bytes otherwise. They cannot be edited. |
| metadata_preservation | partial |  | Extraction keeps the paths and the data. Times can be restored. They have no time zone and are taken for the local time of this computer. The format has no attributes. |

| Codec | Decode | Encode | Issue | Note |
| --- | --- | --- | --- | --- |
| stored | partial | unsupported |  | Methods 1 and 2. |
| packed | partial | unsupported |  | Method 3, runs of one byte. |
| squeezed | partial | unsupported |  | Method 4, runs and Huffman codes. |
| crunched | partial | unsupported |  | Methods 5 to 8, LZW; all but method 5 with runs. Methods 5, 6 and 7 were checked with archives that ArcForge's own script made and arc 5.21 read. |
| squashed | partial | unsupported |  | Method 9, LZW with codes of up to 13 bits. |

## Pending formats

Each row is planned for every operation; the linked issues own the work and the boundary says what a future provider must not assume.

| Format | Epic #6 row | Aliases | Issues | Boundary |
| --- | --- | --- | --- | --- |
| Microsoft Help 2 (`hxs`) | LHA/LZH/ARJ/CHM/HXS |  | #6 | No sample with a clear license was found, so nothing was read. See [old archives and classic Mac files](research/legacy-archives.md). |
| Setup Factory installer (`setup-factory`) | Wise/Setup Factory/CreateInstall/Gentee/VISE |  | #6 | Versions 8 to 10 share a layout that was read from one installer, which is not enough evidence. Versions 3.1 to 7 have no sample. See [installers](research/installers.md). |
| Installer VISE (`vise`) | Wise/Setup Factory/CreateInstall/Gentee/VISE |  | #6 | Two open programs agree on two Mac installers; ArcForge has no reader yet. Installers for Windows have no sample. See [installers](research/installers.md). |
| Xen virtual appliance (`xva`) | Raw/VDI/VMDK/VHD-VHDX/QCOW-QCOW2/XVA | xva | #6 | The TAR members are readable separately. Combining chunk sequences into verified virtual disks remains pending. |
| Program database (`pdb`) | PDB/MSF/MSFZ | msf | #6 | MSF 7.00 and 2.00 were read in a prototype; the 2.00 evidence is a converted file. A source path and its checksum are not the source file. See [PDF, PDB, SWF and FLV](research/documents-debug-media.md). |
| Portable program database (`portable-pdb`) | PDB/MSF/MSFZ |  | #6 | .NET metadata, not MSF. Read in a prototype, alone and out of a program. See [PDF, PDB, SWF and FLV](research/documents-debug-media.md). |
| Compressed program database (`msfz`) | PDB/MSF/MSFZ |  | #6 | MSFZ 0 is experimental by its own specification, and no file written by a Microsoft tool was found. See [PDF, PDB, SWF and FLV](research/documents-debug-media.md). |
| Flash movie (`swf`) | SWF/compressed SWF/FLV |  | #6 | Unpacking the movie is not an export of its resources. ActionScript is data and never runs. See [PDF, PDB, SWF and FLV](research/documents-debug-media.md). |
| Flash video (`flv`) | SWF/compressed SWF/FLV |  | #6 | Listing tags, saving a track and decoding it are separate. Encrypted tags have no sample. See [PDF, PDB, SWF and FLV](research/documents-debug-media.md). |
| Steam GCF, NCF and Xbox XZP (`steam-cache`) | Valve VPK/GCF/WAD/XZP/PAK/BSP/VBSP | gcf, ncf, xzp | #6 | No permissive description and no legal sample was found. See [game engine archives](research/game-archives.md). |
| Wolf RPG archive (`wolfrpg`) | Ren'Py RPA/RGSS/Zanzarah PAK/Godot PCK/WolfRPG/Unity | wolf | #6 | The key is in the game's engine, and no free sample was found. See [game engine archives](research/game-archives.md). |
| StuffIt X (`stuffit-x`) | SIT/SITX/HQX/MacBinary/AppleDouble/resource forks | sitx | #6 | No open program that was tried reads the archives made on a Mac. See [old archives and classic Mac files](research/legacy-archives.md). |
| HA (`ha`) | ACE/classic ARC/HA |  | #6 | Needs a reader written from a description, because the original is GPL. See [old archives and classic Mac files](research/legacy-archives.md). |
| IMP, AIN, UC2, RK, LIMIT and old JAR (`legacy-archives`) | IMP/AIN/UC2/RK/Limit-LIM/old JAR .j | imp, ain, uc2, rk, lim, j | #6 | The known decoders have terms or origins that ArcForge cannot take, or none was found. An old .j archive is not a Java JAR. See [old archives and classic Mac files](research/legacy-archives.md). |
| Plugin formats and WCX compatibility (`helper-formats`) | User helper formats/Windows WCX/Observer compatibility | wcx, observer | #114 | A portable protocol is distinct from the Windows plugin ABI; host isolation is required. |

132 records cover 47 matrix rows; aliases and extensions are not counted as formats.

## Other extensions

Files with these extensions often hold one of the formats above. ArcForge's own Files list shows them, and what a file holds decides whether it opens. The system offers ArcForge for some of them, and never makes it their default. File Explorer's preview pane and Quick Look show those too. On Linux, XAPK, APKS and APKM files have no type of their own, so ArcForge is offered as for the ZIP files that they are.

| Format | Extensions | Offered by the system |
| --- | --- | --- |
| `zip` | apk, xapk, apks, apkm | yes |
| `zip` | aab, aar, jar, war, ear, ipa, cbz | no |
| `rar` | cbr | no |
| `7z` | cb7 | no |
| `tar-ustar` | cbt | no |
| `lzop` | lzo, tzo | no |
| `arc` | arc, ark | no |
| `ace` | ace | no |
| `stuffit` | sea | no |
| `vpk` | vpk | no |
| `bsp` | bsp | no |
| `freespace-vp` | vp | no |
| `relic-sga` | sga | no |
| `quake-pak` | wad | no |
| `mpq` | mpq | no |
| `mpq` | w3x, w3m, sc2map, sc2replay | no |
| `renpy` | rpa | no |
| `rpg-maker` | rgssad, rgss2a, rgss3a | no |
| `godot-pck` | pck | no |
| `unity` | unity3d, assetbundle | no |
| `asar` | asar | no |
| `pst` | pst | no |
| `ost` | ost | no |
| `tbb` | tbb | no |

## Native preview hosts

Extensions of the system file browser that show an archive's hierarchy in its preview surface (#13). The [native preview hosts decision](decisions/native-preview-hosts.md) records their sources, budgets and isolation. [What has been checked](verification/native-previews.md) names the systems and formats that ran. A host lists only the formats named here; payload previews and navigating into an archive as a folder (#644) are separate capabilities.

| Host | Status | Source | Targets | Formats | Issues | Boundary |
| --- | --- | --- | --- | --- | --- | --- |
| Quick Look extension (`quicklook`) | partial | path | x86_64-apple-darwin, aarch64-apple-darwin | zip, 7z, tar-ustar, gzip, zlib, bzip2, xz, lzma-alone, zstd, brotli, lzip, lz4, compress, rar, cpio, xar, deb, rpm, pkg, cab, wim, lha, arj, chm, binhex, stuffit |  | Read only, in the extension's sandbox: the previewed file alone is readable, so the other volumes of a multi-volume archive are not. |
| Explorer preview handler (`explorer-preview`) | partial | stream | x86_64-pc-windows-msvc, aarch64-pc-windows-msvc | zip, 7z, tar-ustar, gzip, zlib, bzip2, xz, lzma-alone, zstd, brotli, lzip, lz4, compress, rar, ar, cpio, aar, xar, deb, rpm, pkg, cab, wim, lha, arj, chm, msi, iso9660, cue, nrg, mds, isz, raw-disk, vdi, vhd, vhdx, vmdk, qcow, qcow2, dmg, fat, ntfs, ext2, ext3, ext4, hfs, hfsplus, hfsx, apfs, cramfs, squashfs, exfat, ihex, uefi, ole-cfb, eml, mht, mbox, tnef, binhex, macbinary, stuffit |  | Read only, at low integrity: ZIP is read in place; other formats are copied privately up to 256 MiB, and a larger stream shows the limit. |
