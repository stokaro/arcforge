# Size and work limits

This page lists the fixed byte, count and time thresholds that work a user starts can meet: open, read, preview, extract, add or replace, create and save, metadata review and export, checksums and tests, in the desktop, `arcforge-cli` and Midnight Commander. It covers the format providers (ZIP, TAR, 7z, RAR through rars, single-file streams), their helpers and the final checks. Each entry names the code that owns it, what it bounds and in which units, what the user sees and why it stays. Buffer sizes and report intervals that never refuse anything are left out.

The rule ([#543](https://github.com/stokaro/arcforge/issues/543)): work the user starts has no default size, count, read or time limit. It streams, keeps a bounded working set, moves large state to private temporary files, shows progress and can be stopped. Work that runs on its own, such as the automatic preview of the selected file or a sidebar scan, keeps a short budget and offers an explicit action to go on. A limit that the user or a script chooses stays and is named in the message it causes. Real failures (free space, an unsupported feature, I/O, a decoder's real memory need) are reported as such, and the source and the outputs already written stay as they are. [#544](https://github.com/stokaro/arcforge/issues/544) researches progress and Cancel for the work that still lacks them; [#545](https://github.com/stokaro/arcforge/issues/545) owns previews beyond the limits below.

Dispositions:

- **Explicit user policy**: a limit the user or a script chose.
- **Format requirement**: the file format or the operating system cannot hold more.
- **Structural validation**: a bound that tells a damaged or crafted file from a real one, set above anything a real writer produces.
- **Resource constraint**: memory or disk the work really needs, reported as such.
- **Background budget**: work the user did not start; an explicit action goes past it.
- **Display bound**: how much is shown at once; nothing is lost.
- **Arbitrary product restriction**: none of the above. The ones that remain are listed at the end with the reason they were not changed here.

Paths below are relative to the repository root.

## Removed in #543

| Former limit | Owner (source) | Who met it | Now | Reproduction |
| --- | --- | --- | --- | --- |
| `hash --check` lists of at most 64 MiB and 100,000 lines (`MAX_LIST_BYTES`, `MAX_LIST_LINES`) | [`checksums.rs`](../../crates/core/src/archive/checksums.rs) | `arcforge-cli hash --check` with a long list | The list is read a line at a time, three times; memory holds one line and a 16-byte fingerprint per listed path. A list that changes between readings is refused with the line where that was seen. A pipe is copied to a private file first. Every line read, blank ones included, counts toward the checks for Cancel. | `a_list_past_the_former_size_and_line_limits_is_checked` (>64 MiB, 100,003 lines), `a_list_that_changes_while_it_is_checked_is_refused` and `reading_a_list_of_blank_lines_stops_when_canceled` in [`provider_tests/integrity.rs`](../../crates/core/src/archive/provider_tests/integrity.rs); `a_list_of_more_than_100000_lines_is_checked` and `a_list_from_a_pipe_is_checked` in [`tests/archive/integrity.rs`](../../apps/arcforge-cli/tests/archive/integrity.rs) |
| Test and Compute SHA-256 read at most 4 × the archive's length + 8 GiB (`test_limits`) | [`integrity.rs`](../../crates/core/src/archive/integrity.rs) | Test, Compute SHA-256, `test`, `hash`, `hash --check` of archives whose entries share data: each hard link to a TAR member reads the member again, and a solid archive decodes earlier data again | No read limit of its own; a script's `--max-read-bytes` and `--time-limit-seconds` still apply. The CLI shows a progress line on a terminal. | `a_test_of_many_hard_links_to_one_large_file_has_no_read_limit` in [`tar/tests/large.rs`](../../crates/core/src/archive/tar/tests/large.rs): 14 links to a 1 GiB sparse member stop incomplete under the old allowance and read 14 GiB now |
| RAR archive comment over 1 MiB not decoded, editing off; file comment over 1 MiB refused by a save (`COMMENT_LIMIT`, `COMMENT_DICTIONARY_LIMIT`) | [`rar/mod.rs`](../../crates/core/src/archive/rar/mod.rs), [`rar/rewrite.rs`](../../crates/core/src/archive/rar/rewrite.rs) | Opening, editing and saving RAR archives with long comments | A comment up to 128 MiB, the resource bound below, opens and is kept byte for byte by a save; a background open keeps its smaller metadata budget. The decoder window has the 4 GiB limit of any RAR read. | `a_comment_longer_than_rar_writes_opens_whole_and_keeps_editing_on` in [`rar/tests.rs`](../../crates/core/src/archive/rar/tests.rs), `a_save_keeps_archive_and_file_comments_over_one_mib` in [`rar/rewrite_tests.rs`](../../crates/core/src/archive/rar/rewrite_tests.rs) |
| A 7z inside another archive got the 2 MiB header allowance of a background open | [`source/budget.rs`](../../crates/core/src/archive/source/budget.rs) (`remaining`), [`sevenz.rs`](../../crates/core/src/archive/sevenz.rs) (`header_memory_kib`) | `--inner` and nested opens: the outer archive's metadata, charged to an unlimited traversal, left a large but finite allowance, which the 7z provider took for a background budget | An unlimited traversal stays unlimited, so the inner 7z gets the 128 MiB of an open the user starts | `a_7z_with_a_header_over_the_background_allowance_is_created_and_reopened` in [`tests/archive/sevenz.rs`](../../apps/arcforge-cli/tests/archive/sevenz.rs) |
| Midnight Commander views of at most 100,000 paths and 32 MiB of names (`MAX_RECORDS`, `MAX_TREE_BYTES`) | [`mc_tree.rs`](../../crates/core/src/archive/mc_tree.rs) | Entering a large archive in Midnight Commander | No limit; the view grows with the listing the open holds | `mc_extfs_lists_an_archive_of_more_than_100000_paths` in [`tests/archive/mc_extfs.rs`](../../apps/arcforge-cli/tests/archive/mc_extfs.rs) |
| Only the first 1 MiB after a raw TAR's end marker was read; a longer tail counted as data and turned editing off (`TRAILING_SCAN`) | [`tar/mod.rs`](../../crates/core/src/archive/tar/mod.rs) (`zeros_to_end`) | Editing tape or disk images padded past 1 MiB | The whole tail is read in 1 MiB pieces, under the open's read budget, Cancel and progress. A background open whose budget the tail passes now fails with that limit, as any other read past it does, where it used to open with editing off. | `a_long_tail_of_zeros_after_the_end_marker_keeps_editing_on` in [`tar/tests/write.rs`](../../crates/core/src/archive/tar/tests/write.rs) (8 MiB sparse tail), `checking_a_long_tail_of_zeros_reports_progress_and_stops_when_canceled` in [`tar/tests/large.rs`](../../crates/core/src/archive/tar/tests/large.rs) |
| Linux mount table read whole and refused past 4 MiB | [`extraction.rs`](../../crates/core/src/archive/extraction.rs) (`linux_mount_table_inherits_group`) | Extraction on a Linux host with many mounts, when the stage must find the destination's group policy | Read a line at a time | `linux_mount_group_policy_reads_a_long_mount_table_a_line_at_a_time` in [`extraction_tests/placement.rs`](../../crates/core/src/archive/extraction_tests/placement.rs) (6 MiB table) |
| The final open of a new single-file stream used the background budget (256 MiB of reads, 15 s) | [`stream/encode.rs`](../../crates/core/src/archive/stream/encode.rs) (`open_created`) | Creating a `.gz`, `.xz` and other streams | The open the user waits for has no limit. It reads a few KiB, so the old budget was not met in practice; no reproduction exists. | None |

## Explicit user policy

| Limit | Owner (source) | Scope | What the user sees |
| --- | --- | --- | --- |
| ZIP write profiles: No Limits (default), Standard (100,000 entries, 1 GiB per entry, 4 GiB in total, 8 GiB of reads, 5 minutes), Large Archives (16 GiB per entry, 64 GiB in total, 160 GiB of reads, 30 minutes) | [`settings.rs`](../../crates/core/src/settings.rs) (`ZipWriteProfile`) | ZIP create, add, replace and save, and their read-back; desktop ZIP Write Limits…, CLI `--zip-write-limits` | "… Review ZIP Write Limits… or reduce the size of the operation." An unknown stored value is read as Standard. |
| `--max-entries`, `--max-entry-bytes`, `--max-total-bytes`, `--max-read-bytes`, `--time-limit-seconds` | [`main.rs`](../../apps/arcforge-cli/src/main.rs) | One budget for a CLI command, the open included | Exit 4, `limit_exceeded` naming the limit |
| `--max-spool-bytes` | [`main.rs`](../../apps/arcforge-cli/src/main.rs), [`source.rs`](../../crates/core/src/archive/source.rs) | The private copy of one `--inner` entry | "a private copy of N bytes is larger than the L-byte spool limit" |
| `preview --max-bytes` (default 256 KiB, at most 1 MiB) | [`main.rs`](../../apps/arcforge-cli/src/main.rs) | CLI preview of one entry | See previews below |
| ZIP without ZIP64 (Classic mode) | [`inputs.rs`](../../crates/core/src/archive/inputs.rs) (`MAX_CLASSIC_FILE_BYTES`), [`provider/create.rs`](../../crates/core/src/archive/provider/create.rs) | A user who chose Classic: files under 4 GiB, fewer than 65,535 entries | "archive would require ZIP64"; the desktop offers Automatic |
| RAR volume size | [`rar/create.rs`](../../crates/core/src/archive/rar/create.rs) | New RAR volume sets | The size the user chose; too small a volume is refused |

## Format requirements

| Limit | Owner (source) | What the user sees |
| --- | --- | --- |
| Archive comment of 65,535 bytes for ZIP (the end record's 16-bit length) | [`editing.rs`](../../crates/core/src/archive/editing.rs) (`MAX_ARCHIVE_COMMENT_BYTES`), [`comment.rs`](../../crates/ui-egui/src/comment.rs) | "N bytes; an archive comment holds at most 65535." and Save off; `comment --text-file` refuses a longer file. RAR uses the same rule; see the open items. |
| ZIP name, extra field and comment fields of 65,535 bytes | [`provider/representation.rs`](../../crates/core/src/archive/provider/representation.rs), [`provider/rewrite.rs`](../../crates/core/src/archive/provider/rewrite.rs), [`source/split_zip.rs`](../../crates/core/src/archive/source/split_zip.rs) | The name or field is refused before writing |
| RAR 1.5 to 4 names of at most 16,383 bytes | [`rar/rewrite.rs`](../../crates/core/src/archive/rar/rewrite.rs) | "the name is too long for a RAR 1.5 to 4 header" |
| USTAR names of 255 bytes, files under 8 GiB, times from 1970 to 2242 when a TAR is written as USTAR | [`docs/tar.md`](../tar.md) | Refused before a file is chosen |
| RAR 5 recovery volumes: at most 65,535 | [`rar/recovery.rs`](../../crates/core/src/archive/rar/recovery.rs) (`REV5_MAX_VOLUMES`) | "… can have at most N recovery volumes; choose fewer, or larger volumes" |
| MS-DOS times have 2-second steps and no time zone | [`placement.rs`](../../crates/core/src/archive/placement.rs) | Keep Newer keeps the archive's copy when the times are too close to compare |
| Windows paths of 32,767 UTF-16 units; names of 255 units on NTFS | [`platform-windows`](../../crates/platform-windows/src) | Open Archive by Path refuses a longer path; a longer name is refused |
| Windows Credential Manager keeps at most 2,560 bytes | [`platform-windows/src/credentials.rs`](../../crates/platform-windows/src/credentials.rs) | The password is used but not remembered |
| Linux default ACL of at most 64 KiB (`XATTR_SIZE_MAX`) | [`extraction.rs`](../../crates/core/src/archive/extraction.rs) | "the destination ACL exceeds the metadata limit" |

## Structural validation

| Limit | Owner (source) | Scope | What the user sees |
| --- | --- | --- | --- |
| Paths of at most 64 folders deep, 4,096 bytes, 255 bytes per name | [`extraction.rs`](../../crates/core/src/archive/extraction.rs) (`ExtractionLimits`) | Extract, export, temporary copies, add (inputs are skipped), rename, move, copy, new folder, cleanup | "unsafe entry path: … path nesting exceeds the extraction limit" or "… overlong component". Linux PATH_MAX is 4,096 bytes and no supported file system takes a longer name. A user-chosen override is not offered. |
| Link targets of at most 4,096 bytes | [`extraction_links.rs`](../../crates/core/src/archive/extraction_links.rs) | Extracting links | The link is skipped with a warning |
| A kept TAR PAX value or GNU long name of 16 MiB; a PAX key of 64 KiB | [`tar/parse.rs`](../../crates/core/src/archive/tar/parse.rs) (`MAX_EXTENSION_BYTES`), [`tar/pax.rs`](../../crates/core/src/archive/tar/pax.rs) (`MAX_KEY`) | Every TAR open. Other PAX records, such as extended attributes, are streamed through a digest without a limit. | "a TAR PAX path record of N bytes is larger than the limit …" |
| A RAR 1.5 to 4 link target of 64 KiB | [`rar/rewrite.rs`](../../crates/core/src/archive/rar/rewrite.rs) (`LINK_TARGET_LIMIT`) | Editing; rars decodes link targets into memory | Editing off: "… is a link whose target is larger than 64 KiB" |
| A ZIP64 extensible data sector of 64 KiB | [`provider/headers.rs`](../../crates/core/src/archive/provider/headers.rs), [`source/split_zip.rs`](../../crates/core/src/archive/source/split_zip.rs) (`MAX_ZIP64_EXTENSION`) | Every ZIP open; only PKWARE strong encryption fills it | "ZIP64 extensible data sector exceeds 64 KiB" |
| 16 end-record candidates and the last 64 KiB of a ZIP | [`source/detect.rs`](../../crates/core/src/archive/source/detect.rs) | Detecting a ZIP after other content | The ZIP is not found |
| A self-extracting RAR found in the first 8 MiB, at most 32 candidate starts | [`rar/mod.rs`](../../crates/core/src/archive/rar/mod.rs) (`PROGRAM_CANDIDATES`), rars `SFX_SCAN_LIMIT` | Opening a program with a RAR after it; RAR's own scan has the same limit | "no RAR archive follows the program in its first 8 MiB" |
| XZ streams and lzip members walked from the end: 4,096, an XZ index of 1 MiB | [`stream/decode.rs`](../../crates/core/src/archive/stream/decode.rs) (`MAX_TRAILERS`, `MAX_XZ_INDEX`) | Opening a stream | The uncompressed size is shown as unknown; decoding reads every stream |
| A download mark of 64 KiB | [`provider/file_metadata.rs`](../../crates/core/src/archive/provider/file_metadata.rs) | Carrying the mark to a saved or extracted file | "the download mark exceeds the metadata limit" |
| A `hash --check` line of 256 MiB | [`checksums.rs`](../../crates/core/src/archive/checksums.rs) (`MAX_LINE_BYTES`) | Reading a checksum list. The longest path an archive ArcForge opens can hold is a 7z name within its 128 MiB header, at most 192 MiB in UTF-8; a TAR name is at most 16 MiB and a ZIP name 64 KiB. A longer line cannot name an entry, and the bound keeps a file without line feeds from being read into memory whole. | "line N: the line is longer than 256 MiB, longer than any path in an archive" (`a_line_longer_than_any_archive_path_is_refused`) |
| A settings file of 64 KiB | [`settings.rs`](../../crates/core/src/settings.rs) (`MAX_SETTINGS_BYTES`) | Startup | "the settings file is larger than 64 KiB" |
| Midnight Commander: a view descriptor of 2 MiB, a qualification report of 1 MiB, a qualified executable of 512 MiB, terminal replies of 4,096 bytes | [`midnight_commander`](../../apps/arcforge-cli/src/midnight_commander) | Preparing and opening an MC view | "the prepared view exceeds 2 MiB" and similar |
| Interprocess answers on Linux of 64 KiB (password dialog, Open Archive by Path draft) | [`alert_process.rs`](../../crates/ui-egui/src/alert_process.rs), [`gtk_alert.rs`](../../crates/ui-egui/src/gtk_alert.rs) | Dialog helpers | "the dialog printed more than an answer" |

## Resource constraints

| Limit | Owner (source) | Scope | What the user sees |
| --- | --- | --- | --- |
| Free-space reserve: 256 MiB, or a twentieth of a volume under 5 GiB | [`free_space.rs`](../../crates/core/src/archive/free_space.rs) (`FREE_SPACE_RESERVE`) | Extraction, export, every writer, joins, recovery, private copies and spills, the copy of a piped checksum list | "the destination has N free, and writing M would leave less than the R ArcForge keeps free; nothing was written" |
| Stream decoder window or dictionary of 256 MiB | [`stream.rs`](../../crates/core/src/archive/stream.rs) (`MAX_DECODER_MEMORY`) | XZ, lzip, LZMA and Zstandard, alone or under a TAR | `limit_exceeded` "decoder memory". The window must stay in memory while it decodes; streaming cannot lower it. Files made with `xz --lzma2=dict=1536MiB` or `zstd --long=31` are refused. See the open items. |
| 7z dictionary of 128 MiB | [`sevenz.rs`](../../crates/core/src/archive/sevenz.rs) (`DICTIONARY_BYTES`) | Reading 7z blocks | "7z decoder dictionary". 7-Zip's `-md=192m` and larger are refused. |
| 7z header of 128 MiB decoded (2 MiB for background work), and the same estimate for a new 7z | [`sevenz.rs`](../../crates/core/src/archive/sevenz.rs) (`USER_HEADER_MEMORY_KIB`), [`sevenz/create.rs`](../../crates/core/src/archive/sevenz/create.rs) | The vendored sevenz-rust2 parses the whole header in memory | "7z header memory" or "7z creation metadata or entry size", roughly past 500,000 entries. Lifting it needs a streaming header parser. |
| RAR 5 and 7 dictionary of 4 GiB | [`rar/mod.rs`](../../crates/core/src/archive/rar/mod.rs) (`DICTIONARY_LIMIT`) | Every RAR read | "the entry needs a N dictionary; ArcForge reads up to 4 GiB, as RAR does by default". RAR lets the user raise it with `-md`; ArcForge offers no such choice yet. |
| RAR comments held in memory: 128 MiB for the archive comment, and 128 MiB for all file comments together | [`rar/mod.rs`](../../crates/core/src/archive/rar/mod.rs) (`COMMENT_MEMORY`), [`rar/rewrite.rs`](../../crates/core/src/archive/rar/rewrite.rs) (`recorded_file_comment_bytes`) | rars decodes each archive or file comment into one buffer, a save decodes every file comment at once, and its writer takes them back the same way, so a comment cannot be streamed; without a bound a few header bytes could make an open decode gigabytes into memory. A save adds up the sizes the file comments record and checks the sum first, then decodes each one under the same bound, as rars has no limit shared by all of them. | Open: "The archive comment is larger than 128 MiB and is not shown." and editing off. Save: "the file comments in this archive come to N, more than the 128 MiB of comments ArcForge holds in memory", or "a file comment in this archive is larger than 128 MiB …" for one that records no size. RAR writes at most 256 KB per comment. Tested at 2 MiB and 1.5 MiB (`a_save_keeps_archive_and_file_comments_over_one_mib`) and by the sum of recorded sizes (`a_save_adds_up_the_recorded_sizes_of_the_file_comments`); the 128 MiB bound itself is not exercised by a test, as a fixture past it takes minutes to build in a debug test. |
| Traversal memory of 64 MiB | [`source/budget.rs`](../../crates/core/src/archive/source/budget.rs) (`TraversalLimits`) | Buffers held at once while detecting and opening layers | "traversal memory"; the buffers are a few MiB, so it is not met in practice |
| Undo history of 64 MiB | [`edits.rs`](../../crates/ui-egui/src/edits.rs) (`MAX_HISTORY_BYTES`) | Staged edits | The oldest steps are dropped; a larger step stays as the only one. Edits are never refused. |
| `.DS_Store` and `._` files over 4 MiB are not inspected | [`portable_cleanup.rs`](../../crates/core/src/archive/portable_cleanup.rs) (`MAX_INSPECTION_BYTES`) | Portable Cleanup review | The file stays in the archive with the reason "Exceeds the metadata inspection limit". Parsing needs the whole file in memory. |
| Passwords of 1,024 bytes in the CLI | [`password.rs`](../../apps/arcforge-cli/src/password.rs) (`MAX_PASSWORD_BYTES`) | `--password-stdin`, `--ask-password` | Standard input: "the password on standard input is longer than 1024 bytes". The buffer is reserved once so no copy of the password is left behind; RAR uses at most 127 characters. At the prompt, keys past the limit are ignored. |
| Temporary copies over 512 MiB are not hashed | [`temporary.rs`](../../crates/core/src/archive/temporary.rs) (`HASH_LIMIT`) | Open in Default App and Open With | Not a refusal: a change is found from the size, time and file identity |

## Previews ([#545](https://github.com/stokaro/arcforge/issues/545))

A preview holds the whole verified entry in memory so the Text, Hex, Image and PDF views can share it. Its limits bound that memory; they are display limits of the preview, not of the work. #545 owns a preview beyond them (paged or disk-backed reading, a range view in the CLI). Until then the whole file is available without a size limit through Extract, Open in Default App, Open With, `arcforge-cli extract` and `arcforge-cli export-entry`.

| Limit | Owner (source) | What the user sees |
| --- | --- | --- |
| Automatic preview: 25 MiB of output, 26 MiB of compressed input, the background open budget | [`jobs.rs`](../../crates/ui-egui/src/jobs.rs) (`DESKTOP_PREVIEW_BYTES`) | "Load this large file on demand." with Load Full Preview, or "Previewing this file reads more of the archive than an automatic preview." with Load Preview |
| On-demand preview: 64 MiB of output, 65 MiB of compressed input, no open budget | [`jobs.rs`](../../crates/ui-egui/src/jobs.rs) (`EXTENDED_PREVIEW_BYTES`) | "This file is too large to preview." with the file size and the limit, and no button. An entry of unknown size, as some streams have, shows the same text. |
| A file in a solid 7z block counts the members before it toward the preview output | [`sevenz/stream.rs`](../../crates/core/src/archive/sevenz/stream.rs) | "archive limit exceeded" for a small file after more than 64 MiB of the block |
| CLI preview: 256 KiB by default, `--max-bytes` up to 1 MiB, 16 MiB of compressed input | [`main.rs`](../../apps/arcforge-cli/src/main.rs), [`mod.rs`](../../crates/core/src/archive/mod.rs) (`ArchiveLimits`) | "entry needs N bytes; whole-entry preview limit is M bytes", exit 4 |
| Hex copy of a whole preview over 25 MiB | [`lib.rs`](../../crates/ui-egui/src/lib.rs) | "Select a smaller range to copy large Hex previews." Text copy has no limit. |
| Images: 16,384 pixels a side, 24 megapixels, 96 MiB decoded | [`preview_image.rs`](../../crates/ui-egui/src/preview_image.rs) | "Image exceeds the preview source dimensions or decoder memory budget."; Hex and Text stay |
| PDF: 3 s to open, 15 s a page, 10,000 pages, rendering limits | [`preview_pdf.rs`](../../crates/ui-egui/src/preview_pdf.rs), `MAX_PREVIEW_PAGE_COUNT` in [`hayro-syntax`](../../vendor/pdfcraft-renderer/hayro-syntax/src/page.rs) | "Opening the PDF exceeded its time limit.", "This PDF page took too long to render.", "This PDF has too many pages to preview." |
| Syntax colors for the first 64 KiB, lines of 2,048 bytes, 1,024 lines | [`preview_syntax.rs`](../../crates/ui-egui/src/preview_syntax.rs) | The rest is plain text |

## Background budgets

These bound work the user did not start and is not waiting for. Each has a user-started counterpart without the limit.

| Budget | Owner (source) | Explicit way past it |
| --- | --- | --- |
| `ArchiveLimits::default()`: 100,000 entries, 32 MiB of directory and metadata, 256 MiB of reads, 15 s | [`mod.rs`](../../crates/core/src/archive/mod.rs) | Opening a file the user chose uses `ArchiveLimits::user_started()`; Load Preview for previews |
| `FilenameDecisionLimits`, `ListingLimits` and `StreamLimits` defaults | [`filename_decisions.rs`](../../crates/core/src/archive/filename_decisions.rs), [`listing.rs`](../../crates/core/src/archive/listing.rs), [`mod.rs`](../../crates/core/src/archive/mod.rs) | Each has `user_started()`, which the desktop and the CLI use |
| Sidebar folder scans: 512 entries (up to 4,096 with more shown), 1 MiB of metadata, 500 ms | [`filesystem.rs`](../../crates/ui-egui/src/filesystem.rs) | File > Open has no limit; the sidebar offers to scan again |
| Startup scan of temporary folders: 64 sessions, 4,096 entries, 10 s | [`temporary/scan.rs`](../../crates/core/src/archive/temporary/scan.rs) | The rest is checked at the next start |
| Open With lists, icons, system fonts, a dropped file's type detection | [`open_with.rs`](../../crates/ui-egui/src/open_with.rs), [`disk_drop.rs`](../../crates/ui-egui/src/disk_drop.rs), [`typography.rs`](../../crates/ui-egui/src/typography.rs), `platform-linux` | Other… in Open With; a dropped file that is not detected is added as it is |

## Display bounds

Names and values over 1,024 characters are shortened in rows and the inspector; 20 diagnostics are shown and the rest are in the CLI's JSON; the macOS path bar shows 64 folders; review pages show 256 rows at a time; previews page through 262,144 rows; long text lines wrap at 200 characters. Nothing is lost: the full value is in the CLI's output or on the next page.

## Arbitrary restrictions that remain

None of these refuses the main work on large input; each was left for a separate change, with the reason.

| Limit | Owner (source) | Effect | Why it is not changed here |
| --- | --- | --- | --- |
| A gzip file name or comment is kept to 1,024 bytes, and a gzip header longer than about 70 KB is not read | [`stream/decode.rs`](../../crates/core/src/archive/stream/decode.rs) (`MAX_HEADER_TEXT`) | A `.tar.gz` save shortens the name or comment, or drops the header fields, and says so in the save review | Keeping longer fields needs a streamed header copy in the TAR recompression; the review already names the loss |
| A `.tar.xz` or `.tar.lz` save uses at most an 8 MiB dictionary | [`stream/encode.rs`](../../crates/core/src/archive/stream/encode.rs) (`MAX_KEPT_DICTIONARY`) | The review says the dictionary changes | A writer choice shown before the save, not a refusal |
| A RAR comment edit is held to the ZIP 65,535 bytes | [`rar/rewrite.rs`](../../crates/core/src/archive/rar/rewrite.rs) (`check_comment`) | A longer new comment is refused; an existing longer one is kept | RAR writes at most 256 KB, and rars sets no limit; the owner should choose the RAR rule |
| Keep Both and copy names stop at 9,999 | [`placement.rs`](../../crates/core/src/archive/placement.rs) (`MAX_KEEP_BOTH`), [`editing.rs`](../../crates/core/src/archive/editing.rs) (`MAX_COPY_NUMBER`) | "no free name to keep both copies of …" | Met only with 9,999 copies of one name in one folder |
| Filename profiles keep 4,096 overrides, 2 MiB, 64 archives | [`filename_profiles.rs`](../../crates/core/src/archive/filename_profiles.rs) | Decisions for more entries cannot be remembered or exported | A settings-like store read at startup; a disk-backed store is a design change of its own |
| Midnight Commander: 4,096 marked archives and a 1 MiB selection packet for the F2 action; 1 MiB of MC configuration | [`midnight_commander.rs`](../../apps/arcforge-cli/src/midnight_commander.rs), [`installer/storage.rs`](../../apps/arcforge-cli/src/midnight_commander/installer/storage.rs) | "Midnight Commander selection is too large" | Interprocess input from the menu; it bounds what is parsed before any work starts |
| The inline rename field takes 255 characters | [`rename.rs`](../../crates/ui-egui/src/rename.rs) | Typing stops at 255 characters | Counts characters, not the 255 bytes a file system takes; it belongs with the rename design |
| A listing filter or folder text of 64 KiB | [`listing.rs`](../../crates/core/src/archive/listing.rs) | "listing filter or folder text" | Typed text, far above any real filter |
| 32 Favorites | [`settings.rs`](../../crates/core/src/settings.rs) (`MAX_FAVORITE_PLACES`) | "Files has reached its 32-location limit." | Each favorite is watched; not archive work |
| Stream decoder window 256 MiB, 7z dictionary 128 MiB | See resource constraints | Valid files made with larger windows are refused | The memory is real, but the value is a choice; raising it, or asking before using more, is the owner's decision |

## Limits inside rars

ArcForge does not change the rars crate (pinned in `Cargo.lock`; see [rars](rars.md)). These limits and allocation patterns live there:

- `Archive::comment` and `member_comments` decode each comment into one buffer, and `member_comments` decodes every file comment of an archive at once, each under its own output limit; there is no limit shared by all of them. The writer takes each comment as one buffer. A save of an archive with comments therefore holds all of them in memory while it writes, which is why ArcForge bounds the archive comment, and the file comments together by the sizes they record, at 128 MiB each (`COMMENT_MEMORY`). A streaming comment API in rars, or a copy of the packed comment as it is, would lift that.
- Link targets of RAR 1.5 to 4 are decoded into memory (`LEGACY_TARGET_LIMIT`, 64 KiB), which is why editing stays off past 64 KiB.
- `SFX_SCAN_LIMIT`, 8 MiB: where a self-extractor's archive is looked for.
- RAR 5 recovery: `MAX_REBUILD_PARITY_BYTES` (256 MiB), `REPAIR_WORKSPACE_FLOOR_BYTES` (256 MiB) with `REPAIR_WORKSPACE_INPUT_FACTOR` (4), and `STRIPE_BUDGET_CAP` (64 MiB) bound the memory of rebuilding and repairing; past them rars reports a resource limit.
- The encoder's workspace budget (`DEFAULT_WRITER_MEMORY_LIMIT`, 256 MiB at one thread, and `DEFAULT_WRITER_MEMORY_PER_THREAD`, 160 MiB) bounds the memory of compression. The encoder is being changed separately.
