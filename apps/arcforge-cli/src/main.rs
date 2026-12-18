mod conversion;
mod create;
mod discovery;
mod envelope;
mod filter;
mod interrupt;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod midnight_commander;
mod open_progress;
mod password;
mod portable_cleanup;
mod post_actions;
mod preset;
mod quicklook;
mod recovery;
mod rewrite_review;
mod split_join;
mod work_progress;

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::time::{Duration, Instant};

use arcforge_core::archive::post_action::{PostActionOperation, PreparedPostActions};
use arcforge_core::archive::preset::{Destination, ExtractPreset, ExtractRequest, PasswordPolicy};
use arcforge_core::archive::{
    AppleDoubleChoice, ArchiveCapability, ArchiveEdits, ArchiveError, ArchiveLimits,
    ArchiveSnapshot, CancellationToken, ChecksumCheckError, ChecksumList, ChecksumListFile,
    CommentChoice, ConflictChoice, DecoderMemory, EntryId, ExtractionLimits, ExtractionOptions,
    ExtractionPreview, ExtractionReport, ExtractionSelection, ExtractionStatus, FilenameChoice,
    FilenameEncoding, FilenamePolicy, InputAction, InputFilter, InputLimits, InputPlan,
    InputRequest, IntegrityMode, InventoryError, ListingFormat, ListingLimits, ListingRequest,
    ListingScope, MAX_ARCHIVE_COMMENT_BYTES, MemoryLimit, MetadataAction, MetadataPolicy,
    MetadataScope, NameCandidateId, NameState, NewFolders, OpenRequest, OutputAction,
    PasswordChange, PasswordStatus, Placement, PlanSummary, Publication, RenameTarget,
    RewriteMetadataPreview, SaveTarget, SidecarPolicy, SidecarReference, StagedFiles, StreamLimits,
    TraversalBudget, TraversalLimits, UpdateMode, archive_properties, builtin_registry,
    check_apple_double, container_listing, diagnose_open, entry_properties, escape_display,
    export_entry, export_listing_with_progress, extract_archive_with, plan_copy, plan_inputs,
    plan_move, plan_new_folder, plan_rename, preview_archive_rewrite, preview_entry,
    preview_extraction_with_progress, scan_entries_with_progress, supports_zip_removal,
    write_archive_inventory,
};
use arcforge_core::settings::ZipWriteProfile;
use arcforge_core::{ArchiveOperation, Command, CommandError, CommandResult, diagnostics, execute};
use envelope::{Document, error_output, json_output, tagged_json};
use password::{NewPassword, PasswordSource};

const HELP: &str = "ArcForge command-line interface

Usage: arcforge-cli <command> [arguments]

  version                    Show application version
  editor-saved FILE SHA256   Signal a completed save of an ArcForge editor copy
  commands                   List commands and implementation status
  doctor                     Report compiled capabilities (no system probes)
  formats [--markdown]       Report each tracked format's operations, providers and issues
  list ARCHIVE [--csv]       List every entry
  list ARCHIVE --container --json  List entries in the provider-neutral model, with
                             parents, synthetic folders and unknown values as null
  inventory ARCHIVE          Write a versioned archive inventory as JSON
{mc_commands}{quicklook_commands}  export-entry ARCHIVE --entry ID --view-revision SHA256 --output FILE
                             Write one verified entry to a new file
  info ARCHIVE               Inspect archive metadata and filename diagnostics; with
                             --entry, read the selected AppleDouble files and say
                             what each describes and holds
  export-listing ARCHIVE --output FILE [--format csv|text] [--entry ID]
  preview ARCHIVE --entry ID Read a small entry and verify it
  filename-preview ZIP [--entry ID]   Review a filename policy without applying edits
  filename-profile ZIP --output FILE  Export an explicit metadata-bound filename profile
  convert-filenames ZIP (--output ZIP | --in-place) [--entry ID]   Save explicit UTF-8 names
  convert ARCHIVE --to zip|7z|tar --output FILE [--dry-run]
                             Convert to a verified new archive, or review the changes
  convert-filenames ZIP --dry-run [--entry ID]      Review the complete filename plan
  create [PATH...] (--output ZIP | --separate-into DIR) [--compression stored|deflate]
         [--level 1-9] [--ask-password | --password-stdin]
                             Create one ZIP or a ZIP for each selected input, every
                             file encrypted with AES-256 when a password is given
  create FILE --output FILE --format FORMAT [--level N]
                             Compress one file into a gzip, zlib, bzip2, XZ, Zstandard,
                             Brotli or lzip stream
  create FILE... --separate-into DIR --format FORMAT [--level N]
                             Compress each selected file into a stream of its own
  create [PATH...] --output 7Z --format 7z [--level N] [--solid]
         [--ask-password | --password-stdin] [--encrypt-names]
                             Create a 7z archive, LZMA2 or stored, with solid blocks of
                             up to 256 MiB when asked, and encrypted with AES-256 when a
                             password is given
  create [PATH...] --output EXE --format 7z --self-extracting [--level N] [--solid]
                             On Windows, create a self-extracting 7z: a program that
                             extracts the archive after it into a new folder beside it
  create [PATH...] --output TAR --format tar|tar.gz|tar.xz|... [--tar-format ustar|pax|gnu]
         [--level N]         Create a TAR (PAX by default), raw or compressed
  create [PATH...] --output RAR --format rar|rar4 [--level N|smallest] [--solid]
         [--volume-size SIZE] [--ask-password | --password-stdin] [--encrypt-names]
         [--recovery-record PERCENT] [--recovery-volumes COUNT|PERCENT%]
                             Create a RAR 5 or RAR 4 archive, encrypted with a password
                             (AES-256 in RAR 5, AES-128 in RAR 4) when one is given, or
                             a volume set (RAR 5: NAME.part01.rar on; RAR 4: NAME.rar,
                             NAME.r00 on). A recovery record (1% to 100%, RAR's -rr)
                             repairs damage of about that size; recovery volumes
                             (RAR's -rv, RAR 5 sets only) rebuild as many missing or
                             damaged volumes
  check-volumes VOLUME       Check the RAR volume set VOLUME belongs to against its
                             recovery volumes (.rev files), as RAR's rc does
  rebuild-volumes VOLUME [--output DIR]
                             Rebuild the set's missing and damaged volumes from its
                             recovery volumes, into the set's folder by default; a
                             damaged volume needs another folder, as no file is replaced
  repair RAR --output FILE [--ask-password | --password-stdin]
                             Repair a RAR archive or volume from its recovery record
                             into a new FILE, as RAR's r does, and check the copy
  split FILE --part-size SIZE [--output BASE]
                             Split a file into BASE.001, BASE.002 and on (BASE is FILE
                             by default), checking every part's length and the SHA-256
  join PART --output FILE [--sidecar NAME=PATH]...
                             Join the numbered parts PART belongs to into a new FILE,
                             checking their lengths and the SHA-256 of the result
  portable-cleanup ZIP --dry-run [--output ZIP | --in-place]
  portable-cleanup ZIP (--output ZIP | --in-place) --expect-plan ID
                             Remove only the reviewed portable metadata artifacts
  extract ARCHIVE --output DIR  Extract all entries into a new directory
  extract ARCHIVE --into DIR [--if-exists ACTION] [--folders ACTION] [--choice PATH=ACTION]...
                             Extract into an existing directory
  delete ARCHIVE --entry ID (--output PATH | --in-place)
                             Save the archive without the selected records
  rename ARCHIVE (--entry ID | --folder PATH) --name BASENAME (--output PATH | --in-place)
  move ARCHIVE (--entry ID | --folder PATH)... --to FOLDER (--output PATH | --in-place)
  copy ZIP (--entry ID | --folder PATH)... --to FOLDER (--output ZIP | --in-place)
                             Copy files and folders inside the archive
  edits with --dry-run       Preview archive fields and filesystem metadata for the chosen destination
  new-folder ARCHIVE --name NAME [--parent FOLDER] (--output PATH | --in-place)
  comment ARCHIVE (--text TEXT | --text-file FILE | --clear) (--output PATH | --in-place)
  password ARCHIVE (--ask-new-password | --new-password-stdin | --remove-password)
         [--encrypt-names | --no-encrypt-names]
         [--ask-password | --password-stdin] (--output PATH | --in-place)
                             Encrypt every file with AES-256 under a new password, or
                             remove the password
  update ARCHIVE PATH... [--to FOLDER] [--mode MODE] (--output PATH | --in-place | --dry-run)
                             Add or replace files and folders from disk, or synchronize
  test ARCHIVE [--entry ID]...  Read all or selected entries and report each one
  hash ARCHIVE [--entry ID]...  Print a sha256sum list of all or selected files' contents
  hash ARCHIVE --check FILE  Check a sha256sum list against the archive's files
  preset list | show NAME    Show the presets the desktop and --preset use
  preset import FILE [--keep-names]
                             Add every preset of a file, or none; one whose name is in
                             use gets a number, or with --keep-names the import fails
  preset export [NAME]... [--output FILE]
                             Write all or the named presets as JSON, to a new FILE. It
                             has folders and program arguments in it, and no password
  preset rename NAME NEW-NAME | duplicate NAME [NEW-NAME] | remove NAME...
  preset default [NAME | --clear create|extract]
                             Show, choose or clear the preset the desktop offers first

Options:
  -h, --help                 Show this help
  -V, --version              Show application version
  --json                     One JSON document per result on stdout, and every failure
                             as one on a line of stderr; each has schema_version 1
  --csv                      Stream a UTF-8 CSV listing to stdout (list and --list-affected)
  --container                Provider-neutral entries (list --json only)
  --filename-encoding NAME   {filename_encodings}
  --filename-encoding-mode MODE  fallback (default) or force (explicit recovery)
  --filename-profile FILE    Load only this explicit profile; cannot combine with policy flags
  --entry-encoding ID=NAME   Override an entry's fallback; requires --metadata-revision
  --recover-entry ID=NAME    Override an entry's declarations; requires --metadata-revision
  --entry-name ID=CANDIDATE  Select a listed name representation; requires --metadata-revision
  --metadata-revision SHA256  Require the metadata revision reported by list/info
  --view-revision SHA256     Require the inventory revision for export-entry
  --entry ID                 Select a record; repeat for info, export-listing,
                             filename-preview, convert-filenames, extract, delete, test or hash
  --include PATTERN          Instead of --entry, choose by rules (list, test, hash, extract,
                             delete) or take only these files from disk (create, update).
                             The pattern is a glob with *, ?, [a-z] and {a,b}, for the
                             name, or for the whole path when it has a slash, where **
                             is any folders. A slash at the end means folders only. A
                             folder brings what it contains. Repeat for any of several
  --exclude PATTERN          Leave these out of what the other filter options choose;
                             repeatable
  --kind KIND                file, folder, empty-folder, link or special; repeatable
  --larger-than SIZE         Only files larger than SIZE (k, m, g; KiB, MiB, GiB)
  --smaller-than SIZE        Only files smaller than SIZE
  --older-than AGE|DATE      Only files changed before that: 12h, 30d, 2w or 2026-01-31
  --newer-than AGE|DATE      Only files changed since then. A file without a date is
                             neither older nor newer and is left out
  --match-case               Tell capital from small letters in --include and --exclude
  --filter FILE              Choose by the rules in this JSON file, instead of the filter
                             options above
  --list-affected            Print the exact entries the filter chooses, with their IDs,
                             and stop; with --json or --csv for scripts. Create and
                             update show what is left out with --dry-run
  --gitignore                Leave out .git and what .gitignore files name (create, update).
                             What you select yourself goes in all the same
  --expect SHA256            Verify the expected digest (hash of one entry)
  --check FILE               sha256sum list to check against the archive (hash)
  --folder PATH              Rename, move or copy this folder and all its descendants;
                             repeat for move and copy
  --name BASENAME            New file or folder name within its current parent,
                             or the name of the folder new-folder adds
  --to FOLDER                Existing destination folder for move and copy, or the folder
                             update adds into (created if missing); / is the archive root
  --mode MODE                update: add (default) adds and replaces; update also adds but
                             replaces only older copies; freshen only replaces older copies;
                             sync makes FOLDER match one disk folder, deleting what it lacks
  --skip-problems            Create or update using the inputs without problems
  --size classic|auto        create: require classic ZIP or allow ZIP64 (default: auto)
  --max-entries N            Maximum entries opened, and processed by the work after it
  --max-entry-bytes N        Maximum uncompressed bytes per entry (create, edit, extract,
                             export-entry)
  --max-total-bytes N        Maximum uncompressed bytes in total (create, edit, extract, export-entry)
  --max-read-bytes N         Maximum physical archive read bytes of the whole command
  --time-limit-seconds N     Cooperative deadline of the whole command
  --max-memory-bytes N       Most memory one decoder may take (an XZ, LZMA, lzip or
                             Zstandard window, a 7z or RAR dictionary or a 7z
                             header), whatever is available; without it a decoder
                             takes what the data needs while that much memory is
                             available, or up to 256 MiB where that cannot be
                             measured, and a RAR dictionary up to 4 GiB
                             Without these options a command has no entry, size, read
                             or time limit, every create and save included; test and
                             hash read at most four times the archive plus 8 GiB.
                             Ctrl+C stops a command. A ZIP, RAR, TAR or 7z create or
                             save honors the options given; a RAR, TAR or 7z write
                             counts the archive bytes it reads from its source and
                             from the archive it writes, read back to check it. Every
                             command that opens an archive accepts --max-entries,
                             --max-read-bytes, --time-limit-seconds and
                             --max-memory-bytes; a read or time
                             limit is one budget for the open, with every --inner
                             layer, and the work after it
  --preset NAME              Use the settings of this preset (create, extract). Every
                             option given beside it wins over it, and what neither says
                             comes from the settings of the desktop, then from the
                             defaults here. --dry-run shows each value and its origin
  --preset-file FILE         Use a preset from an exported file instead, without saving
                             it; add --preset NAME when the file has several
  --allow-programs           Run the programs of the preset, which nobody approved on
                             this computer, once
  --zip-write-limits NAME    Limits of a ZIP create or save only (create, edit commands,
                             portable-cleanup): no-limits (default), standard (100,000
                             entries, 1 GiB per entry, 4 GiB in total, 8 GiB of reads,
                             five minutes) or large-archives (any number of entries,
                             16 GiB per entry, 64 GiB in total, 160 GiB of reads, 30
                             minutes); a --max-* option changes one of its values.
                             Another format's create or edit accepts no-limits and
                             refuses standard and large-archives, whose limits it
                             would not apply
  --parent FOLDER            Existing folder that new-folder adds to (default: the root)
  --text TEXT                New archive comment, saved as UTF-8 (comment); a RAR 1.5
                             to 4 comment takes ASCII only
  --text-file FILE           Read the new archive comment from a UTF-8 text file
  --clear                    Remove the archive comment
  --format FORMAT            Listing format: csv (default) or text (escaped TSV);
                             create: zip (default), cab, 7z, rar (RAR 5), rar4, tar, tar.gz
                             (tgz), tar.bz2, tar.xz, tar.zst, tar.lz, tar.br, tar.zz,
                             gzip, zlib, bzip2, xz, zstd, brotli or lzip
  --tar-format NAME          create: ustar, pax (default) or gnu
  --level N                  create: Deflate 1-9 (default 6); for a stream or a
                             compressed TAR, the format's range: gzip, zlib, bzip2
                             1-9; xz, lzip 0-6; zstd 1; brotli 0-11; RAR 0 (store)
                             to 5 (default 3); RAR 5 also smallest, smaller than 5
                             and several times slower
  --solid                    create: compress RAR files as one stream, or 7z files in
                             solid blocks
  --self-extracting          create: put the 7z after ArcForge's program for Windows,
                             in a .exe; no password
  --volume-size SIZE         create: write a RAR volume set whose volumes hold at
                             most SIZE bytes (k, m, g as rar -v; KiB, MiB, GiB)
  --comment-encoding NAME    Explicit entry-comment codec for UTF-8 conversion
  --comment-recovery        Override comment declarations using --comment-encoding
  --dry-run                  Preview creation, extraction or archive edits without writing
  --output PATH              Output path; parent must exist
  --into DIR                 Existing extraction directory (extract)
  --if-exists ACTION         For files that exist: stop (default), skip, replace,
                             keep-both or keep-newer (extract)
  --folders ACTION           For folders that exist: merge (default), skip, keep-both or stop
  --choice PATH=ACTION       Action for one output path from --dry-run; repeatable
  --flat                     Extract files without their folders (extract)
  --skip-empty-folders       Leave out folders that would stay empty (extract)
  --preserve-metadata        Restore supported UTC times and safe permissions (extract)
  --leave-out-download-mark  Do not set the downloaded-from-the-internet mark of the
                             archive on what is extracted, so the system does not
                             check these files before they run (extract)
  --apple-double CHOICE      AppleDouble files in any archive (._name beside name, or
                             __MACOSX/folder/._name, the macOS metadata of name):
                             apply sets it on the extracted item and writes no ._
                             file (macOS only; the default there), keep writes each
                             as an ordinary file with its bytes, skip writes and
                             applies nothing (the default on Windows and Linux).
                             Only a ._ file that holds nothing but metadata and
                             names exactly one item counts; with apply, a selected
                             file or folder brings its own (extract)
  --overwrite                With --output, replace that archive atomically if it exists,
                             or create it, for ordinary edit commands
  --expect-rewrite ID        Require the rewrite review ID from the targeted dry run
  --in-place                 Atomically replace the source archive instead of writing --output
  --max-bytes BYTES          Preview limit: 1..1048576 (default 262144)
  --scan-entries             Read entries from their local headers when the ZIP's end or
                             directory is missing or damaged (list, info, preview, extract,
                             test, hash)
  --ask-password             Ask at the terminal, without showing what is typed, for the
                             password of an encrypted archive when it is needed; a wrong
                             one is asked again, 3 tries in all. Each --inner archive
                             that needs another password asks for its own. create: ask
                             for a new password twice
  --password-stdin           Read the password from the first line of standard input,
                             which must be a pipe or a file; every --inner archive is
                             tried with it too
  --ask-new-password         Ask at the terminal twice for the new password (password)
  --new-password-stdin       Read the new password from standard input: the first line,
                             or the second one when --password-stdin takes the first
                             for the password the archive has now (password)
  --remove-password          Write every file without encryption (password)
  --encrypt-names            Encrypt the entry names (create RAR or 7z, password 7z)
  --no-encrypt-names         Keep 7z entry names readable when setting a password
  --open-as INTERPRETATION   Read the file as this interpretation: an ID such as zip@4096
                             from info or an error, a format such as gzip, or a format
                             family such as tar for tar-pax@0. For a file named as a
                             split's part, split reads the parts joined, and any other
                             choice the file alone. For a known headerless stream use
                             deflate-raw or lzma2-raw (8 MiB dictionary), both unchecked
  --inner ID[=INTERPRETATION]  Open entry ID as an archive, read-only, and run the command
                             on it, read as INTERPRETATION as with --open-as; repeat to
                             go one archive deeper each time
  --max-spool-bytes N        The most the private copy of one --inner entry may hold
  --max-inner-depth N        The most --inner levels the command may open
  --max-inner-decoded-bytes N  Cap decoding when copying --inner entries from ZIP or 7z
  --max-inner-temp-bytes N   The most private spool bytes the traversal may hold at once
                             (default: no limit; the copy stops while its volume keeps
                             256 MiB, or 5% of a volume under 5 GiB, free)
  --sidecar NAME=PATH        Use the file at PATH for the file the archive needs under
                             NAME, such as a volume of a set that is in another folder or
                             has another name; repeat for each. On Linux NAME may be
                             any bytes, as a file name there may be
  --after-trash-sources      After create, extract or update: move the sources to the
                             Trash (Windows: the Recycle Bin), never deleting them for
                             good. The sources are the files and folders put into the
                             archive, or with extract the archive with every volume
  --after-move-sources DIR   The same, into the existing folder DIR; nothing in it is
                             replaced, and to another volume a source is copied,
                             compared and then removed
  --after-run PROGRAM        After create, extract or a save: run PROGRAM, a path that is
                             not looked up in PATH, without a shell. It gets a JSON
                             document about the operation on standard input. The sources
                             go only after it ended with exit code 0
  --after-run-argument TEXT  One argument of PROGRAM; repeat in order. {archive}, {result}
                             and {operation} as a whole argument stand for that value
  --after-run-limit SECONDS  End PROGRAM and everything it started after this time
                             (default 600)
  --after-reveal             Show the result in the file manager
  --after-notify             Show a notification (macOS and Linux)
  --after-plan FILE          Read all of this from a JSON plan instead, which can also run
                             several programs
  --                         End options; use before an option-like archive path

Format conversion:
   --dry-run reviews names and changes without creating the output. Use
   --allow-comment-loss or --allow-encryption-loss to approve the corresponding
   loss before writing. Conversion always writes a new file and keeps the source.

A preset is used only when it is named; no default preset applies here. Without one, no
settings are read. They are in settings.json in ArcForge's folder of your configuration,
or in the folder that ARCFORGE_PORTABLE_HOME names. A preset has no password in it: it
says to ask for one, or where the system's credential store has one. Without a terminal
such a create needs --password-stdin. A preset that cannot work here, such as one with a
folder that is gone, exits with 2 and names each setting; a preset command that fails
exits with 4 and changes nothing.

Filter names are compared without regard to case or Unicode form. An entry whose name,
size or date is missing where a rule needs it is never chosen, and is reported. A test,
hash or extract whose filter chooses nothing fails with exit code 4; a delete changes
nothing and succeeds.
Entry IDs are listing ordinals (a ZIP's central-directory order) scoped to a snapshot,
never filenames; two entries with the same name keep IDs of their own.
Metadata revisions bind retained central/local metadata; they are not whole-file hashes.
Use list --json to inspect original header evidence and selectable name candidates.
--entry-name selects a validated representation; --recover-entry decodes raw bytes.
filename-preview starts from Automatic; --entry scopes its common choice to those IDs.
Explicit profile loading supplies the proposed policy without consulting GUI history.
Selected UTF-8 conversion requires --metadata-revision. Use --dry-run to inspect its
full name/comment effects, then the same options with --output to publish a new copy.
Unmarked non-ASCII names use a visible provisional CP437 fallback. Filename choices
do not change file contents or the archive. Preview is complete and CRC-checked;
oversized entries, encrypted content without its password and compression methods
that formats does not list are rejected. A password is never taken from the command
line or the environment; give it with --ask-password or --password-stdin. One
password is used for the whole archive and tried once per entry.
Extraction streams files and checks each one's CRC32 or, for AES without one, its
authentication code. Names must be
resolved; unsafe paths, collisions, symlinks and special files are rejected.
--output must not exist. --into checks every output first and writes nothing
while one is blocked; links in it are never followed. Replace writes a complete
copy before it takes the old name. Keep newer compares modification times and
skips when the archive time zone is unknown. Failure retains created files and
reports the incomplete entry. Delete uses exact entry IDs, including for directory records,
and checks each retained payload before publishing the new archive. formats lists the
formats each command reads and saves; an edit of another fails with exit code 4 before
anything is written. A RAR 1.5 to 5 archive that is not locked or split into volumes
is written again whole, and the result is read back and compared with the source
before it is published. An encrypted one is saved with the password from
--ask-password or --password-stdin, which must open every file it keeps, and stays
encrypted.
An encrypted ZIP is saved with its password too. Files that stay keep their
encryption byte for byte, and files added to it are encrypted with AES-256 and the
same password. create and password write AES-256 only, never the weak ZipCrypto,
which is read. The names in a ZIP are never encrypted.
A 7z save copies blocks whose entries all stay. A block that loses or replaces
a file is decoded, checked and encoded again. An encrypted 7z stays encrypted
and uses the archive's password for new files.
Test reads every selected entry to its end and checks its size and CRC32; it goes on
past damaged entries. hash digests uncompressed file contents, not the ZIP file; use
sha256sum on the ZIP itself for that. A digest identifies bytes, not who made them.
test and hash print their report to stdout whatever the outcome, except that a
digest that differs from --expect exits 4 with a hash_mismatch error.
A file is read by the signature at its start. A program with exactly one checked ZIP
or RAR archive after it opens that archive; another file with an archive inside, or
one with more than one, needs --open-as. An archive after a program, other than a
self-extracting RAR, and every --inner archive are read-only. --inner decodes only
the chosen entry, into a private temporary copy that is removed when the command
ends, also on Ctrl+C or SIGTERM; it fails if the enclosing file changes. Opening
an --inner entry has no size, time or depth limit, apart from the free-space
reserve and an entry that repeats an archive it is inside.

Ctrl+C or SIGTERM (on Windows Ctrl+C or Ctrl+Break) stops a command at its next
check; it then reports what it kept and removes its private copies, however long
that takes. A second one ends it at once, reporting nothing. After SIGHUP, or when
the console closes, a command that has not stopped within two seconds is ended so.

Exit codes: 0 success, 1 output error, 2 invalid usage (also a --volume-size too
small for a volume's headers), 3 operation not implemented, 4 archive operation
failed, 130 stopped by Ctrl+C, 143 by SIGTERM and 129 by SIGHUP, when the terminal
closes (on Unix the process ends by the signal, which a shell reports as that
status; on Windows Ctrl+C, Ctrl+Break and closing the console exit with 130; JSON
exit_code is the same). A reader that closes standard output early, such as head,
does not change the status.
A file that does not open exits with
5 empty, 6 not an archive, 7 a format this build does not read, 8 incomplete
(--scan-entries may list it) or 9 damaged (--scan-entries may list it). 13:
the program the format needs is not available, such as libarchive's bsdtar for
LHA (ARCFORGE_BSDTAR names another). 14: the password is wrong; in a format without a password check, such as
RAR 4, the decrypted data failed its checksum, which damage would also cause. 15:
the archive or an entry needs a password and none was given. 16: the file can be
read in more than one way; choose one with --open-as, or with --inner ID=. 17: a file
the archive needs beside it, such as its next volume, is missing; name it with
--sidecar NAME=PATH. 18: a file the archive refers to was refused: outside its folder,
a device, a link or a cycle.
19: the archive work succeeded, but an --after-* action was not done; the output says
which, and what was kept.
check-volumes exits with 10 when a volume is missing or damaged.
test and hash exit with 10 when an entry is damaged or a listed digest differs, 11 when
nothing is damaged but some entries could not be checked (encrypted, unsupported,
missing from the archive, or a listing from --scan-entries, which no directory
confirms) or hash had to leave a path out of its list, and 12 when a limit
stopped them first. An entry the password does not decrypt is reported as
Wrong password, apart from Encrypted (no password given) and Damaged.
No --after-* action runs unless the archive work succeeded, and none is on by default.
They are shown before the work, and with --dry-run. A source is moved only after the new
archive was read back and compared with it, or after everything in the archive was
extracted: an --entry selection or a skipped file keeps the archive. One that changed or
was replaced meanwhile stays. Never put a password into an argument or a plan.
No interactive prompts or stdin reads, except for the password that --ask-password
or --password-stdin asks for.
";

fn filename_encoding_names(allow_auto: bool) -> String {
    allow_auto
        .then_some("auto")
        .into_iter()
        .chain(
            FilenameEncoding::ALL
                .iter()
                .map(|encoding| encoding.as_str()),
        )
        .collect::<Vec<_>>()
        .join(", ")
}

fn help() -> String {
    // Keep the selector list identical to GUI choices and parser diagnostics.
    let names = filename_encoding_names(true);
    let mut wrapped = String::new();
    let mut width = 28;
    for (index, name) in names.split(", ").enumerate() {
        if index != 0 {
            wrapped.push(',');
            if width + 2 + name.len() > 85 {
                wrapped.push_str("\n                            ");
                width = 28;
            } else {
                wrapped.push(' ');
                width += 2;
            }
        }
        wrapped.push_str(name);
        width += name.len();
    }
    let mc = if cfg!(any(target_os = "linux", target_os = "macos")) {
        "  mc plan|install|uninstall  Manage ArcForge's Midnight Commander F2 action\n"
    } else {
        ""
    };
    let quicklook = if cfg!(target_os = "macos") {
        "  quicklook status           Report where ArcForge's Quick Look extension stands\n"
    } else {
        ""
    };
    HELP.replace("{filename_encodings}", &wrapped)
        .replace("{mc_commands}", mc)
        .replace("{quicklook_commands}", quicklook)
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    // The Midnight Commander commands handle Ctrl+C themselves, as a
    // cancellation that keeps what was already extracted.
    let midnight_commander = args
        .first()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == "mc" || name.starts_with("__mc-"));
    envelope::note_request(&args);
    if !midnight_commander {
        interrupt::install(!envelope::json_requested());
    }
    let mut stdout = io::stdout().lock();
    let output = run(&args, &mut stdout);
    interrupt::finish();
    // With a failed action after it, the archive work still has its result.
    let result = if matches!(output.code, 0 | post_actions::EXIT_CODE) {
        stdout.write_all(output.text.as_bytes())
    } else {
        io::stderr().lock().write_all(output.text.as_bytes())
    };
    // A signal that stopped the command ends the process as it would have
    // ended it, so nothing buffered may be left.
    let _ = stdout.flush();
    interrupt::end_if_interrupted();
    if let Err(error) = result {
        if error.kind() == io::ErrorKind::BrokenPipe {
            return ExitCode::from(output.code);
        }
        let failure = envelope::as_json(Output {
            code: 1,
            text: format!("arcforge-cli: output failed: {error}\n"),
        });
        let _ = io::stderr().lock().write_all(failure.text.as_bytes());
        return ExitCode::FAILURE;
    }
    ExitCode::from(output.code)
}

struct Output {
    code: u8,
    text: String,
}

/// Run the command `args` names. With JSON requested, a failure is an
/// error document whichever part of the command reported it.
fn run(args: &[OsString], stdout: &mut dyn Write) -> Output {
    envelope::note_request(args);
    envelope::as_json(dispatch(args, stdout))
}

fn dispatch(args: &[OsString], stdout: &mut dyn Write) -> Output {
    let Some(first) = args.first() else {
        return Output {
            code: 0,
            text: help(),
        };
    };
    let Some(name) = first.to_str() else {
        return usage_error("the command name must be valid UTF-8");
    };
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    if name == "__mc-extract" {
        return midnight_commander::run(&args[1..]);
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    if name == "mc" {
        return match args.get(1).and_then(|argument| argument.to_str()) {
            Some("prepare-view") => midnight_commander::extfs::prepare(&args[2..]),
            Some("open-view") => midnight_commander::extfs::open_view(&args[2..]),
            Some("prune-views") => midnight_commander::extfs::prune(&args[2..]),
            _ => midnight_commander::installer::run(&args[1..]),
        };
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    if name == "__mc-extfs" {
        return midnight_commander::extfs::callback(&args[1..], stdout);
    }
    if matches!(name, "help" | "--help" | "-h") {
        return if args.len() == 1 {
            Output {
                code: 0,
                text: help(),
            }
        } else {
            usage_error("help does not accept arguments")
        };
    }
    let name = if matches!(name, "--version" | "-V") {
        "version"
    } else {
        name
    };
    if name == "quicklook" {
        return quicklook::run(&args[1..]);
    }
    if matches!(name, "split" | "join") {
        return split_join::run(name, &args[1..]);
    }
    if name == "preset" {
        return preset::run(&args[1..]);
    }
    if matches!(name, "check-volumes" | "rebuild-volumes" | "repair") {
        return recovery::run(name, &args[1..], stdout);
    }
    if name == "editor-saved" {
        let [file, digest] = &args[1..] else {
            return usage_error("editor-saved expects a file path and its saved SHA-256");
        };
        if file.is_empty() {
            return usage_error("editor-saved expects a nonempty file path");
        }
        let Some(digest) = editor_digest(digest) else {
            return usage_error("editor-saved expects a 64-digit hexadecimal SHA-256");
        };
        return match arcforge_core::archive::temporary::record_editor_save(
            Path::new(file),
            digest,
            &interrupt::cancellation(),
        ) {
            Ok(_) => Output {
                code: 0,
                text: String::new(),
            },
            Err(error) => archive_error(error, false),
        };
    }
    let command = match Command::parse(name) {
        Ok(command) => command,
        Err(error) => return usage_error(&error.to_string()),
    };
    if command == Command::Archive(ArchiveOperation::Create) {
        return create::run(&args[1..]);
    }
    if command == Command::Archive(ArchiveOperation::PortableCleanup) {
        return portable_cleanup::run(&args[1..]);
    }
    if let Command::Archive(operation) = command
        && operation.capability().is_some()
    {
        let options = match archive_options(operation, &args[1..]) {
            Ok(options) => options,
            Err(error) => return usage_error(&error),
        };
        if let Some(plan) = &options.preset
            && !options.dry_run
            && !options.json
        {
            plan.show();
        }
        let after = options.after.clone();
        if let Err(refused) = options.prepare_post_actions(operation) {
            return refused;
        }
        let output = archive_operation(operation, options, stdout);
        return match after {
            Some(after) => after.finish(output),
            None => output,
        };
    }
    // Planned commands reject before interpreting or opening any input paths.
    let result = match execute(command) {
        Ok(result) => result,
        Err(error) => {
            let json = args[1..]
                .iter()
                .take_while(|argument| *argument != "--")
                .any(|argument| argument == "--json");
            return command_error(error, json);
        }
    };
    if command == Command::Formats
        && let [option] = &args[1..]
        && option == "--markdown"
    {
        return Output {
            code: 0,
            text: arcforge_core::archive::support::render_markdown(),
        };
    }
    let json = match &args[1..] {
        [] => false,
        [option] if option == "--json" => true,
        _ if command == Command::Formats => {
            return usage_error("formats accepts only --json or --markdown");
        }
        _ => return usage_error("this command accepts only the optional --json flag"),
    };
    if command == Command::Commands {
        return discovery::output(json);
    }
    if json {
        match serde_json::to_value(&result) {
            Ok(document) => json_output(document),
            Err(error) => Output {
                code: 1,
                text: format!("arcforge-cli: serialization failed: {error}\n"),
            },
        }
    } else {
        Output {
            code: 0,
            text: format!("{}\n", render_text(result)),
        }
    }
}

const STREAM_LIMIT_OPTIONS: [&str; 6] = [
    "--max-entries",
    "--max-entry-bytes",
    "--max-total-bytes",
    "--max-read-bytes",
    "--time-limit-seconds",
    MAX_MEMORY_BYTES,
];

/// The limit options that bound opening the archive, which every command
/// that opens one accepts. A read or time limit is one budget for the whole
/// command: what the open used is gone for the operation that follows.
const OPEN_LIMIT_OPTIONS: [&str; 4] = [
    "--max-entries",
    "--max-read-bytes",
    "--time-limit-seconds",
    MAX_MEMORY_BYTES,
];

/// The option that sets the most memory one decoder may take, in place of
/// the memory available when it starts.
pub(crate) const MAX_MEMORY_BYTES: &str = "--max-memory-bytes";

/// The read and time limits a script set, as one budget for the command.
#[derive(Clone, Copy, Debug)]
struct ScriptBudget {
    started: Instant,
    time: Option<Duration>,
    read_bytes: Option<u64>,
    /// The `--max-memory-bytes` value, which every decoder of the command
    /// keeps to.
    memory: Option<u64>,
}

/// What is left of a [`ScriptBudget`] once the archive is open.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Remaining {
    pub time: Option<Duration>,
    pub read_bytes: Option<u64>,
    pub memory: Option<u64>,
}

impl Remaining {
    /// `limits` held to what is left: the smaller of each, and the memory
    /// the script set.
    pub(crate) fn bound(self, mut limits: StreamLimits) -> StreamLimits {
        if let Some(time) = self.time {
            limits.operation_timeout = limits.operation_timeout.min(time);
        }
        if let Some(bytes) = self.read_bytes {
            limits.max_read_bytes = limits.max_read_bytes.min(bytes);
        }
        if let Some(bytes) = self.memory {
            limits.decoder_memory = DecoderMemory::Allowed(bytes);
        }
        limits
    }
}

impl ScriptBudget {
    /// The traversal budget of everything the command opens: the selected
    /// file, each detection, and the copy and open of each --inner entry,
    /// password retries included. The script's read and time limits share
    /// this budget with its explicit nested limits.
    fn traversal(
        &self,
        limits: &ArchiveLimits,
        mut traversal: TraversalLimits,
        cancel: &CancellationToken,
    ) -> TraversalBudget {
        if let Some(read_bytes) = self.read_bytes {
            traversal.max_read_bytes = read_bytes;
        }
        if let Some(time) = self.time {
            traversal.time_limit = time.saturating_sub(self.started.elapsed());
        }
        traversal.max_metadata_bytes = limits.max_metadata_bytes;
        TraversalBudget::new(traversal, cancel)
    }

    /// What is left after an open of `snapshot`: the snapshot counts what
    /// its whole open read, with every archive it is inside. A provider
    /// that does not count what its open read is taken to have read the
    /// whole file once.
    fn after_open(&self, snapshot: &ArchiveSnapshot) -> Remaining {
        Remaining {
            memory: self.memory,
            time: self
                .time
                .map(|time| time.saturating_sub(self.started.elapsed())),
            read_bytes: self.read_bytes.map(|bytes| {
                let opened = snapshot.bytes_read_opening().unwrap_or_else(|| {
                    std::fs::metadata(snapshot.path()).map_or(bytes, |metadata| metadata.len())
                });
                bytes.saturating_sub(opened)
            }),
        }
    }
}

/// The option that chooses the ZIP write profile of create and of a ZIP
/// save, as ZIP Write Limits does in the desktop.
pub(crate) const ZIP_WRITE_LIMITS: &str = "--zip-write-limits";

/// The profile a `--zip-write-limits` value names.
pub(crate) fn zip_write_profile(value: &OsStr) -> Result<ZipWriteProfile, String> {
    match value.to_str() {
        Some("no-limits") => Ok(ZipWriteProfile::NoLimits),
        Some("standard") => Ok(ZipWriteProfile::Standard),
        Some("large-archives") => Ok(ZipWriteProfile::LargeArchives),
        _ => Err(format!(
            "{ZIP_WRITE_LIMITS} must be no-limits, standard or large-archives"
        )),
    }
}

/// Whether a `--zip-write-limits` profile sets limits. Standard and
/// large-archives do. No-limits, the default, asks for none, so a write of
/// another format, which never applies a profile, accepts it and refuses the
/// other two rather than ignore what they promise.
pub(crate) fn sets_zip_limits(profile: Option<ZipWriteProfile>) -> bool {
    profile.is_some_and(|profile| profile != ZipWriteProfile::NoLimits)
}

fn set_stream_limit(limits: &mut StreamLimits, flag: &str, value: &OsStr) -> Result<(), String> {
    let number = value
        .to_str()
        .and_then(|text| text.parse::<u64>().ok())
        .filter(|&number| number > 0)
        .ok_or_else(|| format!("{flag} must be a positive integer"))?;
    match flag {
        "--max-entries" => limits.max_entries = number,
        "--max-entry-bytes" => limits.max_entry_bytes = number,
        "--max-total-bytes" => limits.max_total_bytes = number,
        "--max-read-bytes" => limits.max_read_bytes = number,
        "--time-limit-seconds" => limits.operation_timeout = Duration::from_secs(number),
        MAX_MEMORY_BYTES => limits.decoder_memory = DecoderMemory::Allowed(number),
        _ => unreachable!("checked stream limit option"),
    }
    Ok(())
}

struct ArchiveOptions {
    path: PathBuf,
    json: bool,
    csv: bool,
    /// List the provider-neutral container model instead of ZIP records.
    container: bool,
    policy: FilenamePolicy,
    entries: Vec<u64>,
    folders: Vec<String>,
    name: Option<String>,
    /// The destination folder of `move` or the parent of `new-folder`;
    /// empty is the archive root.
    destination: Option<String>,
    output: Option<PathBuf>,
    metadata_revision: Option<String>,
    view_revision: Option<String>,
    expected_rewrite: Option<String>,
    limits: ArchiveLimits,
    stream_limits: StreamLimits,
    /// The ZIP write profile `--zip-write-limits` chose, the base of
    /// `stream_limits`; it applies to a ZIP save only.
    zip_profile: Option<ZipWriteProfile>,
    /// The read and time limits a script set for the whole command.
    budget: ScriptBudget,
    /// What is left of `budget` once the archive is open.
    remaining: Remaining,
    format: ListingFormat,
    expected_sha256: Option<String>,
    /// The sha256sum list `hash --check` verifies, read before the archive
    /// opens.
    checksums: Option<PathBuf>,
    filename_profile: Option<PathBuf>,
    comment_choice: CommentChoice,
    conversion: Option<(conversion::Format, conversion::Consent)>,
    dry_run: bool,
    publication: Publication,
    /// The replacement archive comment for `comment`; empty removes it.
    archive_comment: Option<String>,
    /// What `password` does to the archive's password.
    new_password: Option<NewPassword>,
    encrypt_names: Option<bool>,
    /// Placement, layout and conflict choices of `extract`.
    extraction: ExtractionOptions,
    /// Files and folders on disk for `update`.
    sources: Vec<PathBuf>,
    mode: UpdateMode,
    skip_problems: bool,
    /// Read the entries from their local headers (Scan for Entries).
    scan_entries: bool,
    /// Where the password of an encrypted archive comes from.
    password: PasswordSource,
    /// How to read the selected file (`--open-as`), when not by default.
    open_as: Option<String>,
    /// Entries to open as archives, one inside the other (`--inner`).
    inner: Vec<InnerLayer>,
    /// The most one private copy of an `--inner` entry may hold.
    max_spool_bytes: Option<u64>,
    /// Limits shared across all `--inner` levels, independent of each entry's size.
    traversal_limits: TraversalLimits,
    /// Files chosen for names the archive needs beside it (`--sidecar`),
    /// such as the volumes of a set, by the name as the file system has
    /// it.
    sidecars: Vec<(OsString, PathBuf)>,
    /// The entries to work on by rules instead of IDs, or for `update` the
    /// files to take.
    filter: filter::Filter,
    /// The plan the preset of an extraction gave.
    preset: Option<preset::Plan>,
    /// What follows a successful extraction or save (`--after-*`).
    after: Option<Rc<post_actions::Actions>>,
}

/// One `--inner ID[=INTERPRETATION]`: an entry of the archive before it,
/// opened as an archive.
#[derive(Clone, Debug, Eq, PartialEq)]
struct InnerLayer {
    entry: EntryId,
    open_as: Option<String>,
}

fn archive_options(
    operation: ArchiveOperation,
    args: &[OsString],
) -> Result<ArchiveOptions, String> {
    let started = Instant::now();
    let mut path = None;
    let mut json = matches!(
        operation,
        ArchiveOperation::Inventory | ArchiveOperation::ExportEntry
    );
    let mut csv = false;
    let mut container = false;
    let mut policy = FilenamePolicy::default();
    let mut entries = Vec::new();
    let mut folders = Vec::new();
    let mut name = None;
    let mut destination = None;
    let mut selected_ids = BTreeSet::new();
    let mut output = None;
    let mut metadata_revision = None;
    let mut view_revision = None;
    let mut expected_rewrite = None;
    // The user started the command and can stop it, so opening the archive
    // has no entry, metadata, read or time limit unless a flag sets one.
    let mut limits = ArchiveLimits::user_started();
    // Extraction, entry export and a ZIP save are started and watched by the
    // user, so they have no entry, size, read or time limit unless a flag
    // sets one or --zip-write-limits chooses a profile for the save.
    let user_started = matches!(
        operation,
        ArchiveOperation::Extract | ArchiveOperation::ExportEntry | ArchiveOperation::Convert
    );
    let mut stream_limits = StreamLimits::user_started();
    let mut zip_profile = None;
    let mut limit_values = Vec::new();
    let mut format = ListingFormat::default();
    let mut expected_sha256 = None;
    let mut filename_profile = None;
    let mut policy_supplied = false;
    let mut comment_choice = CommentChoice::default();
    let mut conversion_consent = conversion::Consent::default();
    let mut dry_run = false;
    let mut archive_comment = None;
    let mut new_password = None;
    let mut encrypt_names = None;
    let mut comment_file = None;
    let mut checksum_file = None;
    let mut in_place = false;
    let mut overwrite = false;
    let mut extraction = ExtractionOptions::default();
    let mut sources = Vec::new();
    let mut mode = UpdateMode::AddReplace;
    let mut skip_problems = false;
    let mut scan_entries = false;
    let mut password = PasswordSource::None;
    let mut open_as = None;
    let mut inner = Vec::new();
    let mut max_spool_bytes = None;
    let mut traversal_limits = None;
    let mut sidecars: Vec<(OsString, PathBuf)> = Vec::new();
    let mut filter = filter::FilterArguments::default();
    let mut preset = preset::PresetArguments::default();
    let mut after = post_actions::Options::default();
    let mut seen = BTreeSet::new();
    let mut positional = false;
    let mut args = args.iter();
    while let Some(argument) = args.next() {
        if !positional && argument == "--" {
            positional = true;
            continue;
        }
        let option = argument.to_str();
        if !positional && option.is_some_and(|value| value.starts_with('-')) {
            let option = option.expect("checked UTF-8 option");
            if after.take(option, &mut args)? {
                continue;
            }
            if !matches!(
                option,
                "--entry-encoding"
                    | "--recover-entry"
                    | "--entry-name"
                    | "--entry"
                    | "--folder"
                    | "--choice"
                    | "--inner"
                    | "--sidecar"
            ) && !filter::FilterArguments::REPEATABLE.contains(&option)
                && !seen.insert(option)
            {
                return Err(format!("{option} may be supplied only once"));
            }
            if let Some(takes_value) = filter::FilterArguments::takes_value(option) {
                let value = match takes_value {
                    true => args
                        .next()
                        .ok_or_else(|| format!("{option} requires a value"))?
                        .as_os_str(),
                    false => OsStr::new(""),
                };
                filter.set(option, value)?;
                continue;
            }
            if let Some(takes_value) = preset::PresetArguments::takes_value(option) {
                let value = match takes_value {
                    true => args
                        .next()
                        .ok_or_else(|| format!("{option} requires a value"))?
                        .as_os_str(),
                    false => OsStr::new(""),
                };
                preset.set(option, value)?;
                continue;
            }
            if option == "--json" {
                json = true;
                continue;
            }
            if option == "--csv" {
                csv = true;
                continue;
            }
            if option == "--container" {
                container = true;
                continue;
            }
            if option == "--comment-recovery" {
                comment_choice.recovery = true;
                continue;
            }
            if matches!(option, "--allow-comment-loss" | "--allow-encryption-loss") {
                if operation != ArchiveOperation::Convert {
                    return Err(format!("{option} is a convert option"));
                }
                if option == "--allow-comment-loss" {
                    conversion_consent.allow_comment_loss = true;
                } else {
                    conversion_consent.allow_encryption_loss = true;
                }
                continue;
            }
            if option == "--dry-run" {
                dry_run = true;
                continue;
            }
            if option == "--clear" {
                archive_comment = Some(String::new());
                continue;
            }
            if option == "--in-place" {
                in_place = true;
                continue;
            }
            if option == "--overwrite" {
                overwrite = true;
                continue;
            }
            if option == "--skip-problems" {
                skip_problems = true;
                continue;
            }
            if option == "--scan-entries" {
                scan_entries = true;
                continue;
            }
            if let Some(source) = PasswordSource::from_flag(option) {
                password.choose(source)?;
                continue;
            }
            if matches!(option, "--encrypt-names" | "--no-encrypt-names") {
                if encrypt_names.replace(option == "--encrypt-names").is_some() {
                    return Err("choose either --encrypt-names or --no-encrypt-names".into());
                }
                continue;
            }
            if let Some(change) = NewPassword::from_flag(option) {
                if new_password.replace(change).is_some() {
                    return Err(
                        "choose one of --ask-new-password, --new-password-stdin and --remove-password"
                            .into(),
                    );
                }
                continue;
            }
            if option == "--flat" {
                extraction.flatten = true;
                continue;
            }
            if option == "--skip-empty-folders" {
                extraction.skip_empty_folders = true;
                continue;
            }
            if option == "--preserve-metadata" {
                extraction.preserve_metadata = true;
                continue;
            }
            if option == "--leave-out-download-mark" {
                extraction.leave_out_download_mark = true;
                continue;
            }
            if matches!(
                option,
                "--filename-encoding"
                    | "--filename-encoding-mode"
                    | "--entry-encoding"
                    | "--recover-entry"
                    | "--entry-name"
            ) {
                policy_supplied = true;
            }
            if STREAM_LIMIT_OPTIONS.contains(&option) {
                let value = args
                    .next()
                    .ok_or_else(|| format!("{option} requires a value"))?;
                limit_values.push((option, value));
                continue;
            }
            if option == ZIP_WRITE_LIMITS {
                let value = args
                    .next()
                    .ok_or_else(|| format!("{option} requires a value"))?;
                zip_profile = Some(zip_write_profile(value)?);
                continue;
            }
            if !matches!(
                option,
                "--filename-encoding"
                    | "--filename-encoding-mode"
                    | "--entry-encoding"
                    | "--recover-entry"
                    | "--entry-name"
                    | "--entry"
                    | "--folder"
                    | "--name"
                    | "--to"
                    | "--parent"
                    | "--output"
                    | "--metadata-revision"
                    | "--view-revision"
                    | "--expect-rewrite"
                    | "--max-bytes"
                    | "--format"
                    | "--expect"
                    | "--filename-profile"
                    | "--comment-encoding"
                    | "--text"
                    | "--text-file"
                    | "--check"
                    | "--into"
                    | "--if-exists"
                    | "--folders"
                    | "--choice"
                    | "--apple-double"
                    | "--mode"
                    | "--open-as"
                    | "--inner"
                    | "--max-spool-bytes"
                    | "--max-inner-depth"
                    | "--max-inner-decoded-bytes"
                    | "--max-inner-temp-bytes"
                    | "--sidecar"
            ) {
                return Err(format!(
                    "unrecognized argument {option:?}; use -- before an option-like archive path"
                ));
            }
            let value = args
                .next()
                .ok_or_else(|| format!("{option} requires a value"))?;
            if option == "--text-file" {
                if value.is_empty() {
                    return Err("--text-file path must not be empty".into());
                }
                // Read after every argument is validated, so a misplaced
                // option never waits on a terminal or a pipe.
                comment_file = Some(PathBuf::from(value));
                continue;
            }
            if option == "--sidecar" {
                let (name, path) = split_sidecar(value).ok_or(
                    "--sidecar takes NAME=PATH: the name the archive needs, then the file to use",
                )?;
                if sidecars.iter().any(|(given, _)| *given == name) {
                    return Err(format!("--sidecar names {name:?} twice"));
                }
                sidecars.push((name, path));
                continue;
            }
            if option == "--check" {
                if value.is_empty() {
                    return Err("--check path must not be empty".into());
                }
                checksum_file = Some(PathBuf::from(value));
                continue;
            }
            if matches!(option, "--output" | "--filename-profile" | "--into") {
                if matches!(option, "--output" | "--into")
                    && value.as_encoded_bytes().starts_with(b"-")
                {
                    return Err(format!(
                        "{option} requires a path. Prefix an option-like name with './'."
                    ));
                }
                if value.is_empty() {
                    return Err(format!("{option} path must not be empty"));
                }
                if option == "--filename-profile" {
                    filename_profile = Some(PathBuf::from(value));
                } else if output.replace(PathBuf::from(value)).is_some() {
                    return Err("choose either --output or --into".into());
                }
                if option == "--into" {
                    extraction.placement = Placement::ExistingDirectory;
                }
                continue;
            }
            let value = value
                .to_str()
                .ok_or_else(|| format!("{option} requires a UTF-8 value"))?;
            match option {
                "--filename-encoding" => policy.archive.encoding = encoding(value, true)?,
                "--comment-encoding" => comment_choice.encoding = encoding(value, false)?,
                "--filename-encoding-mode" => {
                    policy.archive.recovery = match value {
                        "fallback" => false,
                        "force" => true,
                        _ => return Err("filename encoding mode must be fallback or force".into()),
                    }
                }
                "--entry-encoding" | "--recover-entry" => {
                    let (id, label) = value
                        .split_once('=')
                        .ok_or("entry encoding must be ID=NAME")?;
                    let id = id
                        .parse::<u64>()
                        .map_err(|_| "entry ID must be an unsigned integer")?;
                    let recovery = option == "--recover-entry";
                    let choice = FilenameChoice {
                        encoding: encoding(label, !recovery)?,
                        recovery,
                        ..FilenameChoice::default()
                    };
                    if policy.entries.insert(id, choice).is_some() {
                        return Err(format!("entry {id} has more than one filename override"));
                    }
                }
                "--entry-name" => {
                    let (id, candidate) = value
                        .split_once('=')
                        .ok_or("entry name must be ID=CANDIDATE")?;
                    let id = id
                        .parse::<u64>()
                        .map_err(|_| "entry ID must be an unsigned integer")?;
                    let representation = NameCandidateId::parse(candidate)
                        .ok_or("unknown filename candidate; use a token from list --json")?;
                    let choice = FilenameChoice {
                        representation: Some(representation),
                        ..FilenameChoice::default()
                    };
                    if policy.entries.insert(id, choice).is_some() {
                        return Err(format!("entry {id} has more than one filename override"));
                    }
                }
                "--entry" => {
                    let id = value
                        .parse::<u64>()
                        .map_err(|_| "entry ID must be an unsigned integer")?;
                    if !selected_ids.insert(id) {
                        return Err(format!("entry {id} was selected more than once"));
                    }
                    entries.push(id);
                }
                "--format" => {
                    format = match value {
                        "csv" => ListingFormat::Csv,
                        "text" => ListingFormat::Text,
                        _ => return Err("listing format must be csv or text".into()),
                    };
                }
                "--folder" => {
                    if folders.iter().any(|folder| folder == value) {
                        return Err(format!("folder {value:?} was selected more than once"));
                    }
                    folders.push(value.to_owned());
                }
                "--to" | "--parent" => {
                    if destination.is_some() {
                        return Err("--to and --parent cannot be combined".into());
                    }
                    let value = if operation == ArchiveOperation::Convert {
                        value
                    } else {
                        value.trim_start_matches('/')
                    };
                    destination = Some(value.to_owned());
                }
                "--if-exists" => {
                    extraction.files = conflict_choice(value)?;
                    if !extraction.files.applies_to_files() {
                        return Err(
                            "--if-exists must be stop, skip, replace, keep-both or keep-newer"
                                .into(),
                        );
                    }
                }
                "--apple-double" => extraction.apple_double = apple_double_choice(value)?,
                "--folders" => {
                    extraction.folders = conflict_choice(value)?;
                    if !extraction.folders.applies_to_folders() {
                        return Err("--folders must be merge, skip, keep-both or stop".into());
                    }
                }
                "--choice" => {
                    let (path, action) = value
                        .rsplit_once('=')
                        .ok_or("--choice must be PATH=ACTION")?;
                    let path = path.trim_end_matches('/');
                    if path.is_empty() {
                        return Err("--choice needs an output path before =".into());
                    }
                    let choice = conflict_choice(action)?;
                    if extraction.choices.insert(path.to_owned(), choice).is_some() {
                        return Err(format!("--choice was given more than once for {path:?}"));
                    }
                }
                "--mode" => {
                    mode = UpdateMode::from_name(value)
                        .ok_or("--mode must be add, update, freshen or sync")?;
                }
                "--text" => archive_comment = Some(value.to_owned()),
                "--name" => name = Some(value.to_owned()),
                "--metadata-revision" => {
                    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                        return Err("metadata revision must be the 64-character hexadecimal token reported by list/info".into());
                    }
                    metadata_revision = Some(value.to_ascii_lowercase());
                }
                "--view-revision" => {
                    if value.len() != 64
                        || !value
                            .bytes()
                            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
                    {
                        return Err("--view-revision requires the 64 lowercase hexadecimal characters reported by inventory".into());
                    }
                    view_revision = Some(value.to_owned());
                }
                "--expect-rewrite" => expected_rewrite = Some(rewrite_review::parse_id(value)?),
                "--expect" => {
                    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                        return Err(
                            "--expect requires a 64-character hexadecimal SHA-256 digest".into(),
                        );
                    }
                    expected_sha256 = Some(value.to_ascii_lowercase());
                }
                "--max-bytes" => {
                    let maximum = value
                        .parse::<u64>()
                        .map_err(|_| "preview limit must be an unsigned integer")?;
                    if !(1..=1024 * 1024).contains(&maximum) {
                        return Err("preview limit must be between 1 and 1048576 bytes".into());
                    }
                    limits.max_preview_bytes = maximum;
                }
                "--open-as" => {
                    if value.is_empty() {
                        return Err("--open-as requires an interpretation, such as zip@4096".into());
                    }
                    open_as = Some(value.to_owned());
                }
                "--inner" => {
                    let (id, choice) = match value.split_once('=') {
                        Some((id, choice)) => (id, Some(choice)),
                        None => (value, None),
                    };
                    let entry = id.parse::<EntryId>().map_err(
                        |_| "--inner takes an entry ID, optionally followed by =INTERPRETATION",
                    )?;
                    if choice == Some("") {
                        return Err("--inner ID= requires an interpretation after =".into());
                    }
                    inner.push(InnerLayer {
                        entry,
                        open_as: choice.map(str::to_owned),
                    });
                }
                "--max-spool-bytes" => {
                    let maximum = value
                        .parse::<u64>()
                        .ok()
                        .filter(|maximum| *maximum > 0)
                        .ok_or("--max-spool-bytes must be a positive integer")?;
                    max_spool_bytes = Some(maximum);
                }
                "--max-inner-depth" | "--max-inner-decoded-bytes" | "--max-inner-temp-bytes" => {
                    let maximum = value
                        .parse::<u64>()
                        .ok()
                        .filter(|maximum| *maximum > 0)
                        .ok_or_else(|| format!("{option} must be a positive integer"))?;
                    let limits = traversal_limits.get_or_insert_with(TraversalLimits::default);
                    match option {
                        "--max-inner-depth" => {
                            limits.max_depth = u32::try_from(maximum).map_err(|_| {
                                format!("--max-inner-depth must be at most {}", u32::MAX)
                            })?;
                        }
                        "--max-inner-decoded-bytes" => limits.max_decoded_bytes = maximum,
                        "--max-inner-temp-bytes" => limits.max_temp_bytes = maximum,
                        _ => unreachable!("validated inner limit"),
                    }
                }
                _ => unreachable!("validated option"),
            }
        } else if path.is_none() {
            path = Some(PathBuf::from(argument));
        } else if operation == ArchiveOperation::Update {
            if argument.is_empty() {
                return Err("a path to add must not be empty".into());
            }
            sources.push(PathBuf::from(argument));
        } else {
            return Err("expected exactly one archive path".into());
        }
    }
    let path = path
        .filter(|path| !path.as_os_str().is_empty())
        .ok_or("an archive path is required")?;
    let mut plan = None;
    if preset.is_used() {
        if operation != ArchiveOperation::Extract {
            return Err(
                "--preset, --preset-file and --allow-programs are create and extract options"
                    .into(),
            );
        }
        let given = |option: &str| seen.contains(option);
        let (resolved, shown) = preset.load()?.extract(
            ExtractRequest {
                explicit: ExtractPreset {
                    placement: output.as_ref().map(|_| extraction.placement),
                    existing_files: given("--if-exists").then_some(extraction.files),
                    existing_folders: given("--folders").then_some(extraction.folders),
                    flat: given("--flat").then_some(true),
                    skip_empty_folders: given("--skip-empty-folders").then_some(true),
                    preserve_metadata: given("--preserve-metadata").then_some(true),
                    apple_double: given("--apple-double").then_some(extraction.apple_double),
                    leave_out_download_mark: given("--leave-out-download-mark").then_some(true),
                    filter: filter.chosen_rules()?,
                    after: std::mem::take(&mut after).into_plan()?,
                    ..ExtractPreset::default()
                },
                path: output.take(),
                password_given: password != PasswordSource::None,
                preset: None,
                archive: &path,
            },
            dry_run || filter.wants_list(),
        )?;
        output = match resolved.destination {
            Destination::Path(path) => Some(path),
            Destination::Ask if filter.wants_list() => None,
            Destination::Ask => {
                return Err(
                    "the preset asks for the destination: add --output with a new folder or --into with an existing one"
                        .into(),
                );
            }
        };
        extraction = ExtractionOptions {
            choices: extraction.choices,
            ..resolved.options
        };
        let gitignore = filter.wants_inputs();
        filter.resolve(resolved.filter, gitignore);
        after.resolve(resolved.after);
        // Without a terminal nothing is asked, and an archive that needs a
        // password says so. One that needs none is extracted.
        if resolved.password != PasswordPolicy::None
            && password == PasswordSource::None
            && password::terminal_available()
        {
            password = PasswordSource::Terminal;
        }
        plan = Some(shown);
    }
    let saves = matches!(
        operation,
        ArchiveOperation::Delete
            | ArchiveOperation::Rename
            | ArchiveOperation::Move
            | ArchiveOperation::Copy
            | ArchiveOperation::NewFolder
            | ArchiveOperation::Comment
            | ArchiveOperation::Password
            | ArchiveOperation::ConvertFilenames
            | ArchiveOperation::Update
    );
    if after.given() && !saves && operation != ArchiveOperation::Extract {
        return Err(post_actions::WRONG_COMMAND.into());
    }
    if zip_profile.is_some() && !saves {
        return Err(format!(
            "{ZIP_WRITE_LIMITS} is an option of create and of the commands that save a ZIP"
        ));
    }
    // The profile is the base; a limit flag changes one of its values.
    if let Some(profile) = zip_profile {
        stream_limits = profile.limits();
    }
    for (flag, value) in limit_values {
        set_stream_limit(&mut stream_limits, flag, value)?;
    }
    if !saves
        && !user_started
        && let Some(option) = STREAM_LIMIT_OPTIONS
            .iter()
            .find(|option| seen.contains(**option) && !OPEN_LIMIT_OPTIONS.contains(option))
    {
        return Err(format!(
            "{option} is an archive creation, editing, extraction or entry export option"
        ));
    }
    // A limit a script sets bounds opening the archive too, so a commit and
    // the archive it opened agree on the record count. The read and time
    // limits are one budget: the operation gets what the open left.
    let budget = ScriptBudget {
        started,
        time: seen
            .contains("--time-limit-seconds")
            .then_some(stream_limits.operation_timeout),
        read_bytes: seen
            .contains("--max-read-bytes")
            .then_some(stream_limits.max_read_bytes),
        memory: memory_option(seen.contains(MAX_MEMORY_BYTES), &stream_limits),
    };
    if seen.contains("--max-entries") {
        limits.max_entries = stream_limits.max_entries;
    }
    if seen.contains(MAX_MEMORY_BYTES) {
        limits.decoder_memory = stream_limits.decoder_memory;
    }
    if seen.contains("--max-read-bytes") {
        limits.max_read_bytes = stream_limits.max_read_bytes;
    }
    if seen.contains("--time-limit-seconds") {
        limits.operation_timeout = stream_limits.operation_timeout;
    }
    if (in_place || overwrite) && !saves {
        return Err(
            "--in-place and --overwrite are delete, rename, move, copy, new-folder, comment, password, convert-filenames and update options"
                .into(),
        );
    }
    let comment_sources = ["--text", "--text-file", "--clear"]
        .iter()
        .filter(|option| seen.contains(**option))
        .count();
    if comment_sources != 0 && operation != ArchiveOperation::Comment {
        return Err("--text, --text-file and --clear are comment options".into());
    }
    if new_password.is_some() && operation != ArchiveOperation::Password {
        return Err(
            "--ask-new-password, --new-password-stdin and --remove-password are options of the password command"
                .into(),
        );
    }
    if encrypt_names.is_some()
        && (operation != ArchiveOperation::Password
            || !matches!(
                new_password,
                Some(NewPassword::Terminal | NewPassword::Stdin)
            ))
    {
        return Err(
            "--encrypt-names and --no-encrypt-names require setting a new password with the password command".into()
        );
    }
    if in_place && (output.is_some() || overwrite) {
        return Err("--in-place replaces the source archive and cannot be combined with --output or --overwrite".into());
    }
    if overwrite && output.is_none() {
        return Err("--overwrite requires --output".into());
    }
    let publication = if in_place {
        Publication::ReplaceSource
    } else if overwrite {
        Publication::ReplaceExisting
    } else {
        Publication::NewFile
    };
    let save_target_given = output.is_some() || in_place;
    if expected_rewrite.is_some() && (!saves || dry_run || !save_target_given) {
        return Err("--expect-rewrite requires a ZIP edit with --output or --in-place and cannot be combined with --dry-run".into());
    }
    let filters_entries = matches!(
        operation,
        ArchiveOperation::List
            | ArchiveOperation::Test
            | ArchiveOperation::Hash
            | ArchiveOperation::Extract
            | ArchiveOperation::Delete
    );
    if filter.has_rules() && !filters_entries && operation != ArchiveOperation::Update {
        return Err(
            "a filter is an option of list, test, hash, extract, delete, create and update".into(),
        );
    }
    if filter.has_rules() && filters_entries && !entries.is_empty() {
        return Err("choose entries with --entry or with a filter, not with both".into());
    }
    if filter.has_rules() && (checksum_file.is_some() || expected_sha256.is_some()) {
        return Err("--check and --expect cannot be combined with a filter".into());
    }
    if filter.wants_inputs() && operation != ArchiveOperation::Update {
        return Err("--gitignore is a create and update option".into());
    }
    let list_affected = filter.wants_list();
    if list_affected && !filters_entries {
        return Err(
            "--list-affected is a list, test, hash, extract and delete option; for create and update use --dry-run"
                .into(),
        );
    }
    if operation == ArchiveOperation::Delete && filter.has_rules() && !filter.includes_something() {
        return Err(
            "delete needs a filter that says what to delete, such as --include; --exclude alone would delete everything else"
                .into(),
        );
    }
    if csv && (json || operation != ArchiveOperation::List && !list_affected) {
        return Err(
            "--csv is an option of list and of --list-affected, and cannot be combined with --json"
                .into(),
        );
    }
    if container && (!json || operation != ArchiveOperation::List || list_affected) {
        return Err("--container is a list option and requires --json".into());
    }
    if expected_sha256.is_some() && (operation != ArchiveOperation::Hash || entries.len() != 1) {
        return Err("--expect requires hash with exactly one --entry ID".into());
    }
    if checksum_file.is_some() && (operation != ArchiveOperation::Hash || !entries.is_empty()) {
        return Err("--check requires hash without --entry or --expect".into());
    }
    if view_revision.is_some() && operation != ArchiveOperation::ExportEntry {
        return Err("--view-revision is an export-entry option".into());
    }
    match operation {
        ArchiveOperation::ExportEntry
            if entries.len() != 1 || view_revision.is_none() || output.is_none() =>
        {
            return Err("export-entry requires exactly one --entry ID, --view-revision from inventory, and --output with a new file path".into());
        }
        ArchiveOperation::Preview if entries.len() != 1 => {
            return Err("preview requires exactly one --entry ID".into());
        }
        ArchiveOperation::Extract if output.is_none() && !list_affected => {
            return Err(
                "extract requires --output with a new directory path or --into with an existing directory"
                    .into(),
            );
        }
        ArchiveOperation::Delete
            if !list_affected
                && (!save_target_given || entries.is_empty() && !filter.has_rules()) =>
        {
            return Err(
                "delete requires at least one --entry ID or a filter, and --output with a new ZIP path, or --in-place".into(),
            );
        }
        ArchiveOperation::FilenameProfile if output.is_none() => {
            return Err("filename-profile requires --output with a new file path".into());
        }
        ArchiveOperation::Convert if output.is_none() || destination.is_none() => {
            return Err(
                "convert requires --to zip, 7z or tar and --output with a new archive path".into(),
            );
        }
        ArchiveOperation::ConvertFilenames if !save_target_given && !dry_run => {
            return Err(
                "convert-filenames requires --output with a new ZIP path, --in-place, or --dry-run"
                    .into(),
            );
        }
        ArchiveOperation::Comment if comment_sources != 1 || !save_target_given => {
            return Err(
                "comment requires one of --text TEXT, --text-file FILE or --clear, and --output with a new ZIP path or --in-place"
                    .into(),
            );
        }
        ArchiveOperation::Password if new_password.is_none() || !save_target_given => {
            return Err(
                "password requires one of --ask-new-password, --new-password-stdin or --remove-password, and --output with a new archive path or --in-place"
                    .into(),
            );
        }
        ArchiveOperation::List
        | ArchiveOperation::Inventory
        | ArchiveOperation::FilenameProfile
        | ArchiveOperation::Comment
        | ArchiveOperation::Password
        | ArchiveOperation::NewFolder
        | ArchiveOperation::Update
        | ArchiveOperation::Convert
            if !entries.is_empty() =>
        {
            return Err(
                "--entry is supported by info, export-listing, export-entry, preview, filename-preview, convert-filenames, extract, delete, rename, move, copy, test and hash"
                    .into(),
            );
        }
        ArchiveOperation::ExportListing if output.is_none() => {
            return Err("export-listing requires --output with a new file path".into());
        }
        ArchiveOperation::Rename => {
            let single_entry = entries.len() == 1 && folders.is_empty();
            let single_folder = entries.is_empty() && folders.len() == 1 && !folders[0].is_empty();
            if !(single_entry || single_folder)
                || !save_target_given
                || name.as_ref().is_none_or(String::is_empty)
            {
                return Err("rename requires one --entry ID or --folder PATH, --name BASENAME and --output ZIP or --in-place".into());
            }
        }
        ArchiveOperation::Move
            if (entries.is_empty() && folders.is_empty())
                || folders.iter().any(String::is_empty)
                || destination.is_none()
                || !save_target_given =>
        {
            return Err("move requires at least one --entry ID or --folder PATH, --to FOLDER and --output ZIP or --in-place".into());
        }
        ArchiveOperation::Copy
            if (entries.is_empty() && folders.is_empty())
                || folders.iter().any(String::is_empty)
                || destination.is_none()
                || !save_target_given =>
        {
            return Err("copy requires at least one --entry ID or --folder PATH, --to FOLDER and --output ZIP or --in-place".into());
        }
        ArchiveOperation::Update if sources.is_empty() || (!save_target_given && !dry_run) => {
            return Err(
                "update requires at least one PATH to add, and --output with a new ZIP path, --in-place or --dry-run"
                    .into(),
            );
        }
        ArchiveOperation::NewFolder
            if name.as_ref().is_none_or(String::is_empty) || !save_target_given =>
        {
            return Err(
                "new-folder requires --name NAME and --output with a new ZIP path or --in-place"
                    .into(),
            );
        }
        _ => {}
    }
    if output.is_some()
        && !matches!(
            operation,
            ArchiveOperation::Extract
                | ArchiveOperation::ExportEntry
                | ArchiveOperation::Delete
                | ArchiveOperation::Rename
                | ArchiveOperation::Move
                | ArchiveOperation::Copy
                | ArchiveOperation::NewFolder
                | ArchiveOperation::Comment
                | ArchiveOperation::Password
                | ArchiveOperation::ExportListing
                | ArchiveOperation::FilenameProfile
                | ArchiveOperation::ConvertFilenames
                | ArchiveOperation::Convert
                | ArchiveOperation::Update
        )
    {
        return Err("--output is an extract, export-entry, delete, rename, move, copy, new-folder, comment, password, export-listing, filename-profile, convert, convert-filenames or update option".into());
    }
    if name.is_some()
        && !matches!(
            operation,
            ArchiveOperation::Rename | ArchiveOperation::NewFolder
        )
    {
        return Err("--name is a rename and new-folder option".into());
    }
    if !folders.is_empty()
        && !matches!(
            operation,
            ArchiveOperation::Rename | ArchiveOperation::Move | ArchiveOperation::Copy
        )
    {
        return Err("--folder is a rename, move and copy option".into());
    }
    if seen.contains("--to")
        && !matches!(
            operation,
            ArchiveOperation::Move
                | ArchiveOperation::Copy
                | ArchiveOperation::Update
                | ArchiveOperation::Convert
        )
    {
        return Err("--to is a move, copy, update and convert option".into());
    }
    if (seen.contains("--mode") || skip_problems) && operation != ArchiveOperation::Update {
        return Err("--mode and --skip-problems are update options".into());
    }
    if scan_entries
        && !matches!(
            operation,
            ArchiveOperation::List
                | ArchiveOperation::Info
                | ArchiveOperation::Preview
                | ArchiveOperation::Extract
                | ArchiveOperation::Test
                | ArchiveOperation::Hash
        )
    {
        return Err(
            "--scan-entries is a list, info, preview, extract, test and hash option".into(),
        );
    }
    if seen.contains("--parent") && operation != ArchiveOperation::NewFolder {
        return Err("--parent is a new-folder option".into());
    }
    if seen.contains("--max-bytes") && operation != ArchiveOperation::Preview {
        return Err("--max-bytes is a preview option".into());
    }
    if seen.contains("--format") && operation != ArchiveOperation::ExportListing {
        return Err("--format is an export-listing option".into());
    }
    if filename_profile.is_some() && policy_supplied {
        return Err("--filename-profile cannot be combined with filename policy flags".into());
    }
    if dry_run
        && !saves
        && !matches!(
            operation,
            ArchiveOperation::Extract | ArchiveOperation::Convert
        )
    {
        return Err("--dry-run is an extraction, conversion or ZIP editing option".into());
    }
    let conversion = if operation == ArchiveOperation::Convert {
        let format = destination.as_deref().and_then(conversion::Format::parse);
        Some((
            format.ok_or("--to must be zip, 7z or tar")?,
            conversion_consent,
        ))
    } else {
        None
    };
    if (seen.contains("--comment-encoding") || comment_choice.recovery)
        && operation != ArchiveOperation::ConvertFilenames
    {
        return Err(
            "--comment-encoding and --comment-recovery are convert-filenames options".into(),
        );
    }
    let extraction_options = [
        "--into",
        "--if-exists",
        "--folders",
        "--choice",
        "--flat",
        "--skip-empty-folders",
        "--preserve-metadata",
        "--leave-out-download-mark",
        "--apple-double",
    ];
    if operation != ArchiveOperation::Extract
        && let Some(option) = extraction_options
            .iter()
            .find(|option| seen.contains(**option))
    {
        return Err(format!("{option} is an extract option"));
    }
    comment_choice
        .validate()
        .map_err(|error| error.to_string())?;
    if operation == ArchiveOperation::ConvertFilenames
        && !entries.is_empty()
        && metadata_revision.is_none()
    {
        return Err("selected UTF-8 conversion requires --metadata-revision from list/info".into());
    }
    if operation == ArchiveOperation::FilenamePreview
        && !entries.is_empty()
        && policy.entries.keys().any(|id| !selected_ids.contains(id))
    {
        return Err("filename-preview overrides must belong to the selected --entry scope".into());
    }
    policy.validate()?;
    if !policy.entries.is_empty() && metadata_revision.is_none() {
        return Err(
            "per-entry filename overrides require --metadata-revision from list/info".into(),
        );
    }
    if let Some(file) = comment_file {
        archive_comment = Some(read_comment_file(&file)?);
    }
    if scan_entries && password != PasswordSource::None {
        return Err("--scan-entries reads ZIP headers and takes no password".into());
    }
    if scan_entries && (open_as.is_some() || !inner.is_empty()) {
        return Err(
            "--scan-entries reads ZIP headers and cannot be combined with --open-as or --inner"
                .into(),
        );
    }
    if inner.is_empty() {
        if max_spool_bytes.is_some() {
            return Err("--max-spool-bytes is an --inner option".into());
        }
        if traversal_limits.is_some() {
            return Err("--max-inner-* limits require --inner".into());
        }
    }
    if scan_entries && !sidecars.is_empty() {
        return Err("--scan-entries reads one ZIP file and takes no --sidecar".into());
    }
    let checksums = checksum_file;
    let filter = filter.finish()?;
    let after = after.into_actions(json, dry_run)?;
    if operation == ArchiveOperation::Convert && after.is_some() {
        return Err("convert does not take --after options".into());
    }
    if mode == UpdateMode::Synchronize && after.as_ref().is_some_and(|after| after.moves_sources())
    {
        return Err(
            "with --mode sync the archive follows the folder, so the folder cannot be moved away after it"
                .into(),
        );
    }
    Ok(ArchiveOptions {
        path,
        json,
        csv,
        container,
        policy,
        entries,
        folders,
        name,
        destination,
        output,
        metadata_revision,
        view_revision,
        expected_rewrite,
        limits,
        stream_limits,
        zip_profile,
        budget,
        remaining: Remaining::default(),
        format,
        expected_sha256,
        checksums,
        filename_profile,
        comment_choice,
        conversion,
        dry_run,
        publication,
        archive_comment,
        new_password,
        encrypt_names,
        extraction,
        sources,
        mode,
        skip_problems,
        scan_entries,
        password,
        open_as,
        inner,
        max_spool_bytes,
        traversal_limits: traversal_limits.unwrap_or_default(),
        sidecars,
        filter,
        preset: plan,
        after,
    })
}

/// Split `--sidecar NAME=PATH` at its first `=`. Both are the platform's
/// own: a name the archive needs on Linux need not be UTF-8, and is given
/// as the bytes it has.
pub(crate) fn split_sidecar(value: &OsStr) -> Option<(OsString, PathBuf)> {
    #[cfg(unix)]
    let (name, path) = {
        use std::os::unix::ffi::OsStrExt as _;
        let bytes = value.as_bytes();
        let at = bytes.iter().position(|&byte| byte == b'=')?;
        (
            OsStr::from_bytes(&bytes[..at]).to_owned(),
            PathBuf::from(OsStr::from_bytes(&bytes[at + 1..])),
        )
    };
    #[cfg(windows)]
    let (name, path) = {
        use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
        let wide: Vec<u16> = value.encode_wide().collect();
        let at = wide.iter().position(|&unit| unit == u16::from(b'='))?;
        (
            OsString::from_wide(&wide[..at]),
            PathBuf::from(OsString::from_wide(&wide[at + 1..])),
        )
    };
    (!name.is_empty() && !path.as_os_str().is_empty()).then_some((name, path))
}

/// Plan the inputs of `update`, and save the plan unless it is a dry run.
/// Inputs that cannot be added stop the save unless --skip-problems is given.
fn update_archive(
    snapshot: &ArchiveSnapshot,
    options: &ArchiveOptions,
    filter: Option<&InputFilter>,
    cancel: &CancellationToken,
) -> Output {
    let no_removed = BTreeSet::new();
    let no_folders = NewFolders::new();
    let no_files = StagedFiles::new();
    let no_edits = ArchiveEdits {
        removed: &no_removed,
        renamed: &Default::default(),
        utf8: &Default::default(),
        archive_comment: None,
        new_folders: &no_folders,
        files: &no_files,
    };
    let request = InputRequest {
        sources: &options.sources,
        destination: options
            .destination
            .as_deref()
            .unwrap_or_default()
            .trim_end_matches('/'),
        mode: options.mode,
        filter,
    };
    let plan = match plan_inputs(
        snapshot,
        no_edits,
        &request,
        &InputLimits::from(&options.stream_limits),
        cancel,
    ) {
        Ok(plan) => plan,
        Err(error) => return archive_error(error, options.json),
    };
    let summary = plan.summary();
    let blocked = summary.problems > 0 && !options.skip_problems;
    if options.dry_run && (!options.has_save_target() || blocked || !plan.changes_archive()) {
        return update_plan_output(snapshot, &plan, &summary, None, options.json);
    }
    if blocked {
        if options.json {
            return error_output(
                4,
                serde_json::json!({
                    "error": {"kind": "input_problems", "count": summary.problems},
                    "plan": plan,
                    "summary": summary,
                }),
            );
        }
        let text = format!(
            "{}arcforge-cli: {} of the paths cannot be added as asked; nothing was saved.\n\
             Use --skip-problems to save the other changes, or --dry-run to review the plan.\n",
            plan_text(&plan, &summary, true),
            summary.problems,
        );
        return Output { code: 4, text };
    }
    if !plan.changes_archive() {
        if options.expected_rewrite.is_some() {
            return filename_commands::save_operation_error(
                snapshot,
                ArchiveError::RewriteReviewChanged {
                    stage_warnings: Vec::new(),
                },
                options.json,
            );
        }
        return if options.json {
            json_output(serde_json::json!({
                "kind": "update",
                "data": {"changed": false, "summary": summary},
            }))
        } else {
            Output {
                code: 0,
                text: format!(
                    "Nothing to change; no archive was written. {}\n",
                    summary_text(&summary)
                ),
            }
        };
    }
    if let Some(after) = &options.after
        && let Err(error) = after.add_inputs(&plan)
    {
        return archive_error(error, options.json);
    }
    let mut removed = BTreeSet::new();
    let mut files = StagedFiles::new();
    let mut new_folders = NewFolders::new();
    plan.stage(&mut removed, &mut files, &mut new_folders);
    let edits = ArchiveEdits {
        removed: &removed,
        new_folders: &new_folders,
        files: &files,
        ..no_edits
    };
    if options.dry_run {
        return match options.rewrite_preview(snapshot, edits, cancel) {
            Ok(rewrite) => {
                update_plan_output(snapshot, &plan, &summary, Some(rewrite), options.json)
            }
            Err(error) => filename_commands::save_operation_error(snapshot, error, options.json),
        };
    }
    match options.save_edits(snapshot, edits, cancel) {
        Ok(saved) if options.json => json_output(serde_json::json!({
            "kind": "update",
            "data": {"changed": true, "summary": summary, "report": saved.report},
        })),
        Ok(saved) => {
            let report = &saved.report;
            Output {
                code: 0,
                text: saved_text(
                    format!(
                        "Saved {} ({} added, {} replaced, {} deleted, {} folders added).",
                        escape_display(&report.destination),
                        report.files_added,
                        report.files_replaced,
                        report.entries_removed,
                        report.folders_added + report.folders_created,
                    ),
                    report,
                ),
            }
        }
        Err(error) => filename_commands::save_operation_error(snapshot, error, options.json),
    }
}

fn update_plan_output(
    snapshot: &ArchiveSnapshot,
    plan: &InputPlan,
    summary: &PlanSummary,
    rewrite: Option<RewriteMetadataPreview>,
    json: bool,
) -> Output {
    if json {
        return rewrite_review::plan_json(
            "update-plan",
            serde_json::json!({"plan": plan, "summary": summary}),
            rewrite,
        );
    }
    let mut text = plan_text(plan, summary, false);
    write_metadata_policy(&mut text, plan.metadata_policy);
    if let Some(rewrite) = rewrite {
        text.push_str(&rewrite_review::text(snapshot, &rewrite));
    }
    Output { code: 0, text }
}

/// One line per planned item, then the counts. With `problems_only`, only
/// the items that stop the save.
fn plan_text(plan: &InputPlan, summary: &PlanSummary, problems_only: bool) -> String {
    plan_rows(plan, summary, problems_only, true)
}

/// The plan's rows and summary; `zip_metadata` adds what each row's disk
/// metadata becomes in a ZIP record.
fn plan_rows(
    plan: &InputPlan,
    summary: &PlanSummary,
    problems_only: bool,
    zip_metadata: bool,
) -> String {
    use std::fmt::Write as _;

    let mut text = String::new();
    for item in &plan.items {
        let (verb, note) = match &item.action {
            InputAction::Skip { reason } if problems_only && !reason.is_problem() => continue,
            _ if problems_only && !matches!(item.action, InputAction::Skip { .. }) => continue,
            InputAction::Add => ("add", None),
            InputAction::Replace { .. } => ("replace", None),
            InputAction::Merge => ("merge", None),
            InputAction::Keep { reason } => ("keep", Some(reason.to_string())),
            InputAction::Delete { .. } => ("delete", None),
            InputAction::Skip { reason } => ("skip", Some(reason.to_string())),
        };
        text.push_str(&format!("{verb:<8} {}", escape_display(&item.path)));
        if let Some(note) = note {
            text.push_str(&format!(" ({})", escape_display(&note)));
        }
        if zip_metadata && let Some(metadata) = item.metadata_description() {
            let _ = write!(text, " · {metadata}");
        }
        text.push('\n');
    }
    if !problems_only {
        text.push_str(&summary_text(summary));
        text.push('\n');
    }
    text
}

fn rewrite_metadata_output(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    options: &ArchiveOptions,
    cancel: &CancellationToken,
) -> Output {
    match options.rewrite_preview(snapshot, edits, cancel) {
        Ok(preview) => rewrite_review::output(snapshot, &preview, options.json),
        Err(error) => filename_commands::save_operation_error(snapshot, error, options.json),
    }
}

fn write_metadata_policy(text: &mut String, policy: Option<MetadataPolicy>) {
    use std::fmt::Write as _;

    let Some(policy) = policy else {
        return;
    };
    let mut previous_scope = None;
    for group in policy.groups {
        let scope = match group.scope {
            MetadataScope::DiskInputs => "disk inputs",
            MetadataScope::RetainedEntries => "retained ZIP records",
            MetadataScope::ReplacedEntries => "replaced ZIP records",
            MetadataScope::ConvertedEntries => "converted ZIP records",
            MetadataScope::ExtractionOutputs => "extraction outputs",
        };
        if previous_scope != Some(group.scope) {
            let _ = writeln!(text, "Metadata for {scope}");
            previous_scope = Some(group.scope);
        }
        for rule in group.rules {
            let action = match rule.action {
                MetadataAction::Preserve => "Preserve",
                MetadataAction::Transform => "Transform",
                MetadataAction::Drop => "Drop",
                MetadataAction::Unsupported => "Unsupported",
            };
            let _ = writeln!(text, "  {action} · {}", rule.description);
        }
    }
}

fn summary_text(summary: &PlanSummary) -> String {
    let mut text = format!(
        "{} to add, {} to replace, {} to delete, {} kept, {} skipped",
        summary.added, summary.replaced, summary.deleted, summary.kept, summary.skipped
    );
    if summary.problems > 0 {
        text.push_str(&format!(" ({} cannot be added)", summary.problems));
    }
    text.push('.');
    text
}

/// `--apple-double`: apply, which only macOS can, keep or skip.
fn apple_double_choice(value: &str) -> Result<AppleDoubleChoice, String> {
    match AppleDoubleChoice::from_key(value) {
        Some(choice) if choice.is_available() => Ok(choice),
        Some(_) => Err(
            "--apple-double apply needs macOS, which stores this metadata; use keep or skip".into(),
        ),
        None => Err("--apple-double must be apply (macOS only), keep or skip".into()),
    }
}

fn conflict_choice(value: &str) -> Result<ConflictChoice, String> {
    ConflictChoice::parse(value).ok_or_else(|| {
        format!("unknown action {value:?}; use stop, skip, replace, keep-both, keep-newer or merge")
    })
}

/// Read and check the checksum list of `hash --check` before the archive
/// opens. The list is read a line at a time, so it can be of any length;
/// the file stays open, and the check reads it twice more.
fn read_checksum_file(
    path: &Path,
    cancel: &CancellationToken,
    json: bool,
) -> Result<ChecksumList<ChecksumListFile>, Output> {
    let file = std::fs::File::open(path)
        .map_err(|error| usage_error(&format!("could not read --check: {error}")))?;
    ChecksumList::from_file(file, cancel).map_err(|error| match error {
        ChecksumCheckError::List(error) => {
            usage_error(&format!("--check {}: {error}", path.display()))
        }
        ChecksumCheckError::Archive(error) => archive_error(error, json),
    })
}

/// Read a comment file without loading more than any archive's comment can
/// hold. The archive's own limit is checked when the comment is staged.
fn read_comment_file(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| {
            file.take(MAX_ARCHIVE_COMMENT_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|error| format!("could not read --text-file: {error}"))?;
    if bytes.len() > MAX_ARCHIVE_COMMENT_BYTES {
        return Err(format!(
            "--text-file is longer than the {MAX_ARCHIVE_COMMENT_BYTES} bytes any archive comment can hold"
        ));
    }
    String::from_utf8(bytes).map_err(|_| "--text-file must contain UTF-8 text".into())
}

fn encoding(label: &str, allow_auto: bool) -> Result<Option<FilenameEncoding>, String> {
    if allow_auto && label.eq_ignore_ascii_case("auto") {
        return Ok(None);
    }
    FilenameEncoding::parse(label).map(Some).ok_or_else(|| {
        format!(
            "unsupported filename encoding {label:?}; available choices: {}",
            filename_encoding_names(allow_auto)
        )
    })
}

fn archive_operation(
    operation: ArchiveOperation,
    mut options: ArchiveOptions,
    stdout: &mut dyn Write,
) -> Output {
    let cancel = interrupt::cancellation();
    let mut checksums = match options.checksums.take() {
        Some(path) => match read_checksum_file(&path, &cancel, options.json) {
            Ok(list) => Some((path, list)),
            Err(output) => return output,
        },
        None => None,
    };
    let automatic = FilenamePolicy::default();
    let opening_policy = if operation == ArchiveOperation::FilenamePreview {
        &automatic
    } else {
        &options.policy
    };
    let mut snapshot = if options.scan_entries {
        let progress = open_progress::TerminalProgress::new();
        let scanned = scan_entries_with_progress(
            &options.path,
            opening_policy,
            &options.limits,
            &cancel,
            progress.sink(),
        );
        progress.clear();
        match scanned {
            Ok(snapshot) => snapshot,
            Err(error) => return archive_error(error, options.json),
        }
    } else {
        match open_with_password(operation, &options, opening_policy, &cancel) {
            Ok(snapshot) => snapshot,
            Err(output) => return output,
        }
    };
    options.charge_open(&snapshot);
    if options
        .metadata_revision
        .as_ref()
        .is_some_and(|expected| expected != &snapshot.metadata_revision)
    {
        return archive_error(ArchiveError::SourceChanged, options.json);
    }
    if let Some(path) = options.filename_profile.as_deref() {
        let policy = match arcforge_core::archive::load_filename_profile(path, &snapshot, &cancel) {
            Ok(policy) => policy,
            Err(error) => return filename_commands::profile_error(error, options.json),
        };
        if operation == ArchiveOperation::FilenamePreview {
            options.policy = policy;
        } else {
            let progress = open_progress::TerminalProgress::new();
            let read = arcforge_core::archive::reinterpret_with_progress(
                &snapshot,
                &policy,
                &cancel,
                progress.sink(),
            );
            progress.clear();
            snapshot = match read {
                Ok(snapshot) => snapshot,
                Err(error) => return archive_error(error, options.json),
            };
        }
    }
    if let Some(capability) = operation.capability()
        && let Err(error) = snapshot.require(capability)
    {
        return archive_error(error, options.json);
    }
    let mut affected = None;
    if operation != ArchiveOperation::Update
        && let Some(program) = &options.filter.program
    {
        let found = match filter::Affected::find(program, &snapshot, &cancel) {
            Ok(found) => found,
            Err(error) => return archive_error(error, options.json),
        };
        if options.filter.list {
            return found.list(&snapshot, options.json, options.csv, stdout);
        }
        if let Some(note) = found.undecided_note() {
            envelope::note(&note);
        }
        if operation == ArchiveOperation::List {
            snapshot
                .entries
                .retain(|entry| found.entries.contains(&entry.id));
        } else if found.entries.is_empty() {
            return filter::nothing_taken(operation.name(), options.json);
        } else {
            options.entries = found.entries.iter().copied().collect();
        }
        affected = Some(found);
    }
    match operation {
        ArchiveOperation::FilenamePreview => {
            filename_commands::preview(snapshot, &options, &cancel)
        }
        ArchiveOperation::FilenameProfile => {
            filename_commands::export_profile(&snapshot, &options, &cancel)
        }
        ArchiveOperation::ConvertFilenames => {
            filename_commands::convert(&snapshot, &options, &cancel)
        }
        ArchiveOperation::Convert => conversion::run(&snapshot, &options, &cancel, stdout),
        ArchiveOperation::Inventory => {
            match write_archive_inventory(&snapshot, &options.limits, &cancel, stdout) {
                Ok(()) => Output {
                    code: 0,
                    text: String::new(),
                },
                Err(InventoryError::Archive(error)) => archive_error(error, true),
                Err(InventoryError::Output(error)) => Output {
                    code: 1,
                    text: format!(
                        "arcforge-cli: inventory output failed: {}\n",
                        escape_display(&error.to_string())
                    ),
                },
            }
        }
        ArchiveOperation::ExportEntry => {
            let view_revision = options
                .view_revision
                .as_deref()
                .expect("required for entry export");
            let destination = options
                .output
                .as_deref()
                .expect("required for entry export");
            let mut warnings = Vec::new();
            match export_entry(
                &snapshot,
                options.entries[0],
                view_revision,
                destination,
                &options.stream_limits,
                &cancel,
                &mut warnings,
            ) {
                Ok(entry) => Output {
                    code: 0,
                    text: envelope::json_line(
                        "entry_export",
                        serde_json::json!({
                            "entry_id":entry.entry_id,"view_revision":view_revision,
                            "bytes_written":entry.bytes_written,"crc32_verified":entry.crc32_verified,
                            "warnings":warnings
                        }),
                    ),
                },
                Err(error) => archive_error_with_warnings(error, true, &warnings),
            }
        }
        ArchiveOperation::List if options.csv => {
            listing_csv::output(listing_csv::write_listing(&snapshot, stdout))
        }
        ArchiveOperation::List if options.container => {
            tagged_json("container", container_listing(&snapshot))
        }
        ArchiveOperation::List if options.json => {
            let entries = std::mem::take(&mut snapshot.entries);
            let fields = match serde_json::to_value(&snapshot) {
                Ok(serde_json::Value::Object(fields)) => fields,
                _ => unreachable!("a snapshot serializes to an object"),
            };
            stream_json(
                &Document::new(
                    "list",
                    WithMember {
                        fields,
                        key: "entries",
                        value: &entries,
                    },
                ),
                stdout,
            )
        }
        ArchiveOperation::List => {
            // ZIP lists its method number; another provider, its codec.
            let zip = snapshot.capabilities().provider.starts_with("zip");
            let filter = affected
                .as_ref()
                .map(|affected| format!("Filter: {}\n", affected.summary()))
                .unwrap_or_default();
            let mut text = format!(
                "Snapshot: {}\nMetadata revision: {}\n{filter}ID\tSize\tPacked\tMethod\tName status\tName\n",
                snapshot.id, snapshot.metadata_revision
            );
            for entry in &snapshot.entries {
                use std::fmt::Write;
                let _ = writeln!(
                    text,
                    "{}\t{}\t{}\t{}\t{:?}\t{}",
                    entry.id,
                    entry
                        .recorded_size()
                        .map_or_else(|| "?".into(), |size| size.to_string()),
                    entry
                        .recorded_packed_size()
                        .map_or_else(|| "?".into(), |size| size.to_string()),
                    match entry.container.codec.as_deref() {
                        Some(codec) if !zip => codec.to_owned(),
                        _ => entry.compression_method.to_string(),
                    },
                    entry.name.state,
                    entry.name.shown()
                );
                if let Some(candidate) = entry.name.selected_candidate {
                    let _ = writeln!(text, "  Selected name evidence: {candidate}");
                }
                if matches!(entry.name.state, NameState::Conflict | NameState::Invalid) {
                    for candidate in &entry.name.candidates {
                        let _ = writeln!(
                            text,
                            "  Name candidate {}={}: {}",
                            entry.id,
                            candidate.id,
                            escape_display(&candidate.display)
                        );
                    }
                }
            }
            Output { code: 0, text }
        }
        ArchiveOperation::ExportListing => {
            let mut request = ListingRequest::all(&snapshot);
            if !options.entries.is_empty() {
                request.scope = ListingScope::Selection;
                request.entry_ids = options.entries;
            }
            // The user ran the command: the export has no entry, size or
            // time limit unless a script sets one, and then it gets what
            // the open left of the read and time limits.
            let limits = ListingLimits {
                max_entries: usize::try_from(options.limits.max_entries).unwrap_or(usize::MAX),
                max_read_bytes: options.limits.max_read_bytes,
                operation_timeout: options.limits.operation_timeout,
                ..ListingLimits::user_started()
            };
            let progress = work_progress::WorkLine::new("Exporting the listing");
            let exported = export_listing_with_progress(
                &snapshot,
                &request,
                options.format,
                options.output.as_deref().expect("validated listing path"),
                &limits,
                &cancel,
                progress.sink(),
            );
            progress.clear();
            match exported {
                Ok(report) if options.json => {
                    json_output(serde_json::json!({"kind":"export_listing","data":report}))
                }
                Ok(report) => Output {
                    code: 0,
                    text: format!(
                        "Exported {} records ({} bytes; {} scope). Payload integrity was not tested.\n",
                        report.records,
                        report.bytes_written,
                        report.scope.as_str()
                    ),
                },
                Err(error) => archive_error(error, options.json),
            }
        }
        ArchiveOperation::Info => {
            let capabilities = snapshot.capabilities();
            let format = &capabilities.format;
            let selected: BTreeSet<_> = options.entries.iter().copied().collect();
            // The selected entries' AppleDouble files, and those that
            // describe them, are read so that their properties say what
            // they hold. Without --entry nothing is read, so a listing of a
            // large archive stays quick.
            if !selected.is_empty() && snapshot.has_apple_double() {
                let members = selected.iter().flat_map(|&id| {
                    std::iter::once(id).chain(snapshot.apple_double_describing(id).iter().copied())
                });
                let progress = work_progress::WorkLine::new("Reading macOS metadata");
                let checked = check_apple_double(
                    &snapshot,
                    members.collect::<Vec<_>>(),
                    &options.stream_limits,
                    &cancel,
                    progress.sink(),
                );
                progress.clear();
                if let Err(error) = checked {
                    return archive_error(error, options.json);
                }
            }
            let properties =
                match archive_properties(&snapshot, &BTreeSet::new(), &selected, &cancel) {
                    Ok(value) => value,
                    Err(error) => return archive_error(error, options.json),
                };
            let entries: Vec<_> = snapshot
                .entries
                .iter()
                .filter(|entry| selected.is_empty() || selected.contains(&entry.id))
                .map(|entry| entry_properties(&snapshot, entry))
                .collect();
            let provisional = snapshot
                .entries
                .iter()
                .filter(|entry| entry.name.state == NameState::Provisional)
                .count();
            let unresolved = snapshot
                .entries
                .iter()
                .filter(|entry| {
                    matches!(entry.name.state, NameState::Conflict | NameState::Invalid)
                })
                .count();
            let encrypted = snapshot
                .entries
                .iter()
                .filter(|entry| entry.encrypted)
                .count();
            // A format that records no size, such as gzip, has no total;
            // it is never shown as 0.
            let uncompressed = snapshot
                .entries
                .iter()
                .all(|entry| entry.recorded_size().is_some())
                .then_some(snapshot.uncompressed_size);
            // Whether the desktop app offers Direct Mode for the archive
            // (#102), from the same rules.
            let direct_mode = snapshot.direct_mode();
            // Read-only means no edit can be staged, whether or not the
            // format can be created.
            let editable = format.operations.iter().any(|operation| {
                matches!(
                    operation,
                    ArchiveCapability::Delete
                        | ArchiveCapability::Rename
                        | ArchiveCapability::EditComment
                        | ArchiveCapability::NewFolder
                        | ArchiveCapability::AddFiles
                        | ArchiveCapability::CopyEntries
                        | ArchiveCapability::ChangePassword
                )
            });
            if options.json {
                let serde_json::Value::Object(fields) = serde_json::json!({
                    "snapshot_id":snapshot.id,"metadata_revision":snapshot.metadata_revision,"source":snapshot.source,"format":format.id,
                    "entry_count":snapshot.entries.len(),"compressed_size":snapshot.compressed_size,"uncompressed_size":uncompressed,
                    "provisional_names":provisional,"conflicting_or_invalid_names":unresolved,"encrypted_entries":encrypted,
                    "comment_hex":snapshot.comment_hex,"warnings":snapshot.warnings,"filename_policy":snapshot.policy,"providers":diagnostics().providers,
                    "capabilities":capabilities,
                    "location":snapshot.location,"nesting_path":snapshot.nesting_path(" › "),
                    "classic_zip_delete_copy":supports_zip_removal(&snapshot),
                    "direct_mode":direct_mode,
                    "properties":properties,
                }) else {
                    unreachable!("an object literal");
                };
                stream_json(
                    &Document::new(
                        "info",
                        WithMember {
                            fields,
                            key: "entry_properties",
                            value: &entries,
                        },
                    ),
                    stdout,
                )
            } else {
                Output {
                    code: 0,
                    text: format!(
                        "Archive: {}\n{}Snapshot: {}\nMetadata revision: {}\nFormat: {}\nProvider: {}\nOperations: {}\nEntries: {}\nUncompressed bytes: {}\nCompressed entry bytes: {}\nProvisional names: {provisional}\nConflicting or invalid names: {unresolved}\nEncrypted entries: {encrypted}\nSelected records: {}\nSelected original bytes: {}\nVolumes: {}\nHeader encryption: {}\nPayload integrity: not verified\nRead-only: {}\nDirect Mode: {}\n",
                        escape_display(&snapshot.source),
                        location_lines(&snapshot),
                        snapshot.id,
                        snapshot.metadata_revision,
                        format.label,
                        capabilities.provider,
                        format
                            .operations
                            .iter()
                            .copied()
                            .map(ArchiveCapability::name)
                            .collect::<Vec<_>>()
                            .join(", "),
                        snapshot.entries.len(),
                        uncompressed.map_or_else(|| "Unknown".into(), |bytes| bytes.to_string()),
                        snapshot.compressed_size,
                        properties.selection.records,
                        properties.selection.original_bytes,
                        properties
                            .volume_count
                            .map_or_else(|| "Unknown".into(), |count| count.to_string()),
                        properties
                            .header_encrypted
                            .map_or_else(|| "Unknown".into(), |encrypted| encrypted.to_string()),
                        match &capabilities.read_only {
                            Some(reason) => format!("yes: {}", escape_display(reason)),
                            None if editable => "no".into(),
                            None => "yes".into(),
                        },
                        match &direct_mode.reason {
                            Some(reason) => format!("not available: {}", escape_display(reason)),
                            None => "available".into(),
                        },
                    ) + &properties
                        .format_details
                        .iter()
                        .map(|detail| {
                            format!("{}: {}\n", detail.label, escape_display(&detail.value))
                        })
                        .collect::<String>()
                        + &entries
                            .iter()
                            .filter_map(apple_double_text)
                            .collect::<String>(),
                }
            }
        }
        ArchiveOperation::Preview => preview_output(
            &snapshot,
            options.entries[0],
            &options.limits,
            &cancel,
            options.json,
        ),
        ArchiveOperation::Hash if checksums.is_some() => integrity::check(
            &snapshot,
            checksums.as_mut().expect("a list was read"),
            options.remaining,
            &cancel,
            options.json,
            stdout,
        ),
        ArchiveOperation::Test | ArchiveOperation::Hash => integrity::report(
            &snapshot,
            &options.entries.into_iter().collect(),
            if operation == ArchiveOperation::Test {
                IntegrityMode::Test
            } else {
                IntegrityMode::Sha256
            },
            options.expected_sha256.as_deref(),
            options.remaining,
            &cancel,
            options.json,
            stdout,
        ),
        ArchiveOperation::Extract => {
            let selection = if options.entries.is_empty() {
                ExtractionSelection::All
            } else if affected.is_some() {
                // A folder the filter takes came with what it contains.
                ExtractionSelection::ExactEntries(options.entries)
            } else {
                ExtractionSelection::Entries(options.entries)
            };
            let destination = options
                .output
                .as_deref()
                .expect("validated output directory");
            let limits = ExtractionLimits {
                stream: options.stream_limits.clone(),
                ..ExtractionLimits::default()
            };
            if let Some(after) = &options.after
                && let Err(refused) = after.prepare(|plan, host| {
                    PreparedPostActions::for_extraction(plan, &snapshot, destination, host)
                })
            {
                return refused;
            }
            if options.dry_run {
                extraction_preview_output(
                    &snapshot,
                    &selection,
                    destination,
                    (&options.extraction, &limits),
                    &cancel,
                    options.json,
                    options.preset.as_ref(),
                )
            } else {
                extraction_output(
                    &snapshot,
                    &selection,
                    destination,
                    (&options.extraction, &limits),
                    &cancel,
                    (options.json, options.after.as_deref()),
                    options.preset.as_ref(),
                )
            }
        }
        ArchiveOperation::Delete => {
            let removed: BTreeSet<EntryId> = options.entries.iter().copied().collect();
            let edits = ArchiveEdits {
                removed: &removed,
                renamed: &Default::default(),
                utf8: &Default::default(),
                archive_comment: None,
                new_folders: &NewFolders::new(),
                files: &arcforge_core::archive::NO_STAGED_FILES,
            };
            if options.dry_run {
                return rewrite_metadata_output(&snapshot, edits, &options, &cancel);
            }
            let result = options.save_edits(&snapshot, edits, &cancel);
            match result {
                Ok(saved) if options.json => {
                    json_output(serde_json::json!({"kind":"delete","data":saved.report}))
                }
                Ok(saved) => Output {
                    code: 0,
                    text: saved_text(
                        format!(
                            "Saved {} ({} removed, {} retained).",
                            escape_display(&saved.report.destination),
                            saved.report.entries_removed,
                            saved.report.entries_retained,
                        ),
                        &saved.report,
                    ),
                },
                Err(error) => save_error(error, options.json),
            }
        }
        ArchiveOperation::Rename => {
            let target = options.folders.first().map_or_else(
                || RenameTarget::Entry(options.entries[0]),
                |folder| RenameTarget::Folder(folder),
            );
            let removed = BTreeSet::new();
            let renamed = match plan_rename(
                &snapshot,
                &removed,
                target,
                options.name.as_deref().expect("validated basename"),
                &cancel,
            ) {
                Ok(renamed) => renamed,
                Err(error) => {
                    return filename_commands::save_operation_error(&snapshot, error, options.json);
                }
            };
            let edits = ArchiveEdits {
                removed: &removed,
                renamed: &renamed,
                utf8: &Default::default(),
                archive_comment: None,
                new_folders: &NewFolders::new(),
                files: &arcforge_core::archive::NO_STAGED_FILES,
            };
            if options.dry_run {
                return rewrite_metadata_output(&snapshot, edits, &options, &cancel);
            }
            let result = options.save_edits(&snapshot, edits, &cancel);
            match result {
                Ok(saved) if options.json => {
                    json_output(serde_json::json!({"kind":"rename","data":saved.report}))
                }
                Ok(saved) => Output {
                    code: 0,
                    text: saved_text(
                        format!(
                            "Saved {} ({} renamed).",
                            escape_display(&saved.report.destination),
                            saved.report.entries_renamed,
                        ),
                        &saved.report,
                    ),
                },
                Err(error) => {
                    filename_commands::save_operation_error(&snapshot, error, options.json)
                }
            }
        }
        ArchiveOperation::Move => {
            let targets = options
                .entries
                .iter()
                .map(|id| RenameTarget::Entry(*id))
                .chain(
                    options
                        .folders
                        .iter()
                        .map(|folder| RenameTarget::Folder(folder)),
                )
                .collect::<Vec<_>>();
            let removed = BTreeSet::new();
            let no_edits = ArchiveEdits {
                removed: &removed,
                renamed: &Default::default(),
                utf8: &Default::default(),
                archive_comment: None,
                new_folders: &NewFolders::new(),
                files: &arcforge_core::archive::NO_STAGED_FILES,
            };
            let plan = match plan_move(
                &snapshot,
                no_edits,
                &targets,
                options
                    .destination
                    .as_deref()
                    .expect("validated destination"),
                &cancel,
            ) {
                Ok(plan) => plan,
                Err(error) => {
                    return filename_commands::save_operation_error(&snapshot, error, options.json);
                }
            };
            let edits = ArchiveEdits {
                renamed: &plan.renamed,
                ..no_edits
            };
            if options.dry_run {
                return rewrite_metadata_output(&snapshot, edits, &options, &cancel);
            }
            let result = options.save_edits(&snapshot, edits, &cancel);
            match result {
                Ok(saved) if options.json => {
                    json_output(serde_json::json!({"kind":"move","data":saved.report}))
                }
                Ok(saved) => Output {
                    code: 0,
                    text: saved_text(
                        format!(
                            "Saved {} ({} moved).",
                            escape_display(&saved.report.destination),
                            saved.report.entries_renamed,
                        ),
                        &saved.report,
                    ),
                },
                Err(error) => {
                    filename_commands::save_operation_error(&snapshot, error, options.json)
                }
            }
        }
        ArchiveOperation::Copy => copy_entries(&snapshot, &options, &cancel),
        ArchiveOperation::Update => {
            let filter = std::mem::take(&mut options.filter).into_input();
            update_archive(&snapshot, &options, filter.as_ref(), &cancel)
        }
        ArchiveOperation::NewFolder => {
            let removed = BTreeSet::new();
            let no_folders = NewFolders::new();
            let no_edits = ArchiveEdits {
                removed: &removed,
                renamed: &Default::default(),
                utf8: &Default::default(),
                archive_comment: None,
                new_folders: &no_folders,
                files: &arcforge_core::archive::NO_STAGED_FILES,
            };
            let folder = match plan_new_folder(
                &snapshot,
                no_edits,
                options.destination.as_deref().unwrap_or_default(),
                options.name.as_deref().expect("validated name"),
                &cancel,
            ) {
                Ok(folder) => folder,
                Err(error) => {
                    return filename_commands::save_operation_error(&snapshot, error, options.json);
                }
            };
            let edits = ArchiveEdits {
                new_folders: &NewFolders::from([folder]),
                ..no_edits
            };
            if options.dry_run {
                return rewrite_metadata_output(&snapshot, edits, &options, &cancel);
            }
            let result = options.save_edits(&snapshot, edits, &cancel);
            match result {
                Ok(saved) if options.json => {
                    json_output(serde_json::json!({"kind":"new_folder","data":saved.report}))
                }
                Ok(saved) => Output {
                    code: 0,
                    text: saved_text(
                        format!(
                            "Saved {} ({} folder added).",
                            escape_display(&saved.report.destination),
                            saved.report.folders_created,
                        ),
                        &saved.report,
                    ),
                },
                Err(error) => {
                    filename_commands::save_operation_error(&snapshot, error, options.json)
                }
            }
        }
        ArchiveOperation::Comment => {
            let comment = options
                .archive_comment
                .as_deref()
                .expect("validated comment");
            let edits = ArchiveEdits {
                removed: &BTreeSet::new(),
                renamed: &Default::default(),
                utf8: &Default::default(),
                archive_comment: Some(comment),
                new_folders: &NewFolders::new(),
                files: &arcforge_core::archive::NO_STAGED_FILES,
            };
            if options.dry_run {
                return rewrite_metadata_output(&snapshot, edits, &options, &cancel);
            }
            let result = options.save_edits(&snapshot, edits, &cancel);
            match result {
                Ok(saved) if options.json => {
                    json_output(serde_json::json!({"kind":"comment","data":saved.report}))
                }
                Ok(saved) => Output {
                    code: 0,
                    text: saved_text(
                        format!(
                            "Saved {} (archive comment {}).",
                            escape_display(&saved.report.destination),
                            if !saved.report.archive_comment_changed {
                                "unchanged"
                            } else if comment.is_empty() {
                                "removed"
                            } else {
                                "replaced"
                            },
                        ),
                        &saved.report,
                    ),
                },
                Err(error) => {
                    filename_commands::save_operation_error(&snapshot, error, options.json)
                }
            }
        }
        ArchiveOperation::Password => change_password(&snapshot, &options, &cancel),
        _ => command_error(CommandError::NotImplemented(operation.name()), options.json),
    }
}

/// Save the archive with a new password for every file, or without one.
fn change_password(
    snapshot: &ArchiveSnapshot,
    options: &ArchiveOptions,
    cancel: &CancellationToken,
) -> Output {
    let new_password = options.new_password.expect("validated new password");
    if options.encrypt_names.is_some() && snapshot.capabilities().format.id != "7z" {
        return usage_error(
            "the password command changes filename encryption only for 7z archives",
        );
    }
    let change = match new_password.read() {
        Ok(Some(change)) => change,
        Ok(None) => {
            return Output {
                code: 4,
                text: "arcforge-cli: no password was given; nothing was saved.\n".into(),
            };
        }
        Err(error) => return usage_error(&error),
    };
    let change = match (change, options.encrypt_names) {
        (PasswordChange::Set(password), Some(encrypt_names)) => PasswordChange::SetWithNames {
            password,
            encrypt_names,
        },
        (change, _) => change,
    };
    let files = StagedFiles {
        password: Some(change),
        ..StagedFiles::new()
    };
    let edits = ArchiveEdits {
        removed: &BTreeSet::new(),
        renamed: &Default::default(),
        utf8: &Default::default(),
        archive_comment: None,
        new_folders: &NewFolders::new(),
        files: &files,
    };
    if options.dry_run {
        return rewrite_metadata_output(snapshot, edits, options, cancel);
    }
    match options.save_edits(snapshot, edits, cancel) {
        Ok(saved) if options.json => {
            json_output(serde_json::json!({"kind":"password","data":saved.report}))
        }
        Ok(saved) => Output {
            code: 0,
            text: saved_text(
                format!("Saved {}.", escape_display(&saved.report.destination)),
                &saved.report,
            ),
        },
        Err(error) => filename_commands::save_operation_error(snapshot, error, options.json),
    }
}

fn preview_output(
    snapshot: &ArchiveSnapshot,
    entry: u64,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    json: bool,
) -> Output {
    match preview_entry(snapshot, entry, limits, cancel) {
        Ok(preview) if json => json_output(
            serde_json::json!({"kind":"preview","data":{"snapshot_id":snapshot.id,"metadata_revision":snapshot.metadata_revision,"preview":preview}}),
        ),
        Ok(preview) => {
            let rendered = if let Some(text) = preview.text {
                text.split('\n')
                    .map(escape_display)
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                format!("Hex: {}", preview.data_hex)
            };
            Output {
                code: 0,
                text: format!(
                    "Snapshot: {}\nMetadata revision: {}\nEntry: {entry}\nBytes: {}\nData verified: {}\n{rendered}\n",
                    snapshot.id,
                    snapshot.metadata_revision,
                    preview.bytes.len(),
                    preview.crc32_verified
                ),
            }
        }
        Err(error) => archive_error(error, json),
    }
}

/// The step an extraction or its review shows on a progress line: only
/// reading the AppleDouble members first, which writes nothing and can take
/// long in a solid archive.
fn metadata_step(
    sample: &arcforge_core::archive::ExtractionProgress,
) -> Option<arcforge_core::archive::WorkProgress> {
    (sample.phase == arcforge_core::archive::ExtractionPhase::ReadingMetadata).then(|| {
        arcforge_core::archive::WorkProgress::step(
            arcforge_core::archive::WorkPhase::Entries,
            sample.completed_entries,
            sample.total_entries,
            sample.bytes_written,
        )
    })
}

/// Show [`metadata_step`] on `line`, and clear it when another phase starts.
fn show_metadata_step(
    line: &work_progress::WorkLine,
) -> impl FnMut(arcforge_core::archive::ExtractionProgress) + '_ {
    move |sample| match metadata_step(&sample) {
        Some(step) => line.sink().report(step),
        None => line.clear(),
    }
}

fn extraction_output(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    destination: &Path,
    (options, limits): (&ExtractionOptions, &ExtractionLimits),
    cancel: &CancellationToken,
    (json, after): (bool, Option<&post_actions::Actions>),
    plan: Option<&preset::Plan>,
) -> Output {
    let line = work_progress::WorkLine::counting("Reading macOS metadata", "._ files");
    let extracted = extract_archive_with(
        snapshot,
        selection,
        destination,
        options,
        limits,
        cancel,
        &mut show_metadata_step(&line),
    );
    drop(line);
    match extracted {
        Ok(report) => {
            if let Some(after) = after {
                after.extracted(snapshot, &report);
            }
            extraction_report_output(
                &snapshot.id,
                &snapshot.metadata_revision,
                report,
                json,
                plan,
            )
        }
        Err(error) => filename_commands::operation_error(snapshot, error, json),
    }
}

fn extraction_preview_output(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    destination: &Path,
    (options, limits): (&ExtractionOptions, &ExtractionLimits),
    cancel: &CancellationToken,
    json: bool,
    plan: Option<&preset::Plan>,
) -> Output {
    let line = work_progress::WorkLine::counting("Reading macOS metadata", "._ files");
    let previewed = preview_extraction_with_progress(
        snapshot,
        selection,
        destination,
        options,
        limits,
        cancel,
        &mut show_metadata_step(&line),
    );
    drop(line);
    let preview = match previewed {
        Ok(preview) => preview,
        Err(error) => return filename_commands::operation_error(snapshot, error, json),
    };
    if json {
        let mut document = serde_json::json!({"kind":"extract_preview","data":preview});
        preset::Plan::add_to(plan, &mut document);
        return json_output(document);
    }
    let mut text = plan.map_or_else(String::new, |plan| plan.text().to_owned());
    text.push_str(&preview_text(&preview));
    Output { code: 0, text }
}

fn preview_text(preview: &ExtractionPreview) -> String {
    use arcforge_core::archive::{ExtractionPermissionsAction, ExtractionTimeAction};
    use std::fmt::Write;
    let mut text = format!(
        "Snapshot: {}\nMetadata revision: {}\nDestination: {}\nNew files and folders: {}\n",
        preview.snapshot_id,
        preview.metadata_revision,
        escape_display(&preview.destination),
        preview.created,
    );
    for item in &preview.items {
        let action = match &item.action {
            OutputAction::Merge => "merge".to_owned(),
            OutputAction::Replace => "replace".to_owned(),
            OutputAction::KeepBoth { written } => {
                format!("keep both as {}", escape_display(written))
            }
            OutputAction::Skip { reason } => format!("skip ({})", skip_reason(*reason)),
            OutputAction::Blocked { reason } => format!("blocked ({})", block_reason(*reason)),
        };
        let _ = writeln!(
            text,
            "{}{}: {action}",
            escape_display(&item.path),
            if item.directory { "/" } else { "" },
        );
    }
    for item in &preview.apple_double {
        use arcforge_core::archive::AppleDoubleAction;
        let action = match &item.action {
            AppleDoubleAction::Apply => format!("apply to {}", described(&item.describes)),
            AppleDoubleAction::Keep { written } => {
                format!("keep as file {}", escape_display(written))
            }
            AppleDoubleAction::Skip { reason } => format!("leave out ({})", reason.label()),
        };
        let _ = writeln!(
            text,
            "macOS metadata {}: {action}",
            escape_display(&item.path)
        );
    }
    if let Some(entries) = &preview.metadata {
        for entry in entries {
            let time = match entry.metadata.modification_time {
                ExtractionTimeAction::Restore { utc_seconds } => {
                    format!("restore modification time (Unix second {utc_seconds} UTC)")
                }
                ExtractionTimeAction::Unsupported { .. } => {
                    "directory modification time unsupported on this platform".to_owned()
                }
                ExtractionTimeAction::Unknown => "modification time unknown".to_owned(),
                ExtractionTimeAction::TimeZoneUnknown => {
                    "keep filesystem time (archive time zone unknown)".to_owned()
                }
            };
            let permissions = match entry.metadata.permissions {
                ExtractionPermissionsAction::Restore {
                    source_mode,
                    safe_mode,
                } if source_mode != safe_mode => {
                    format!("use safe permissions {safe_mode:04o} from {source_mode:04o}")
                }
                ExtractionPermissionsAction::Restore { safe_mode, .. } => {
                    format!("restore permissions {safe_mode:04o}")
                }
                ExtractionPermissionsAction::Unknown => "archive permissions unknown".to_owned(),
                ExtractionPermissionsAction::Unsupported { source_mode } => {
                    format!("archive permissions {source_mode:04o} unsupported on this platform")
                }
            };
            let _ = writeln!(
                text,
                "Metadata for {}: {time}; {permissions}",
                escape_display(&entry.path)
            );
        }
    }
    write_metadata_policy(&mut text, preview.metadata_policy);
    text.push_str(&warning_lines(&preview.warnings));
    if preview.blocked == 0 {
        text.push_str("Nothing is blocked; extraction can run with these options.\n");
    } else {
        let _ = writeln!(
            text,
            "Blocked: {}. Choose another action for them with --if-exists, --folders or --choice PATH=ACTION.",
            preview.blocked
        );
    }
    text
}

/// The count of links an extraction created, when it created any.
fn links_line(report: &ExtractionReport) -> String {
    if report.links_created == 0 {
        String::new()
    } else {
        format!("Links created: {}\n", report.links_created)
    }
}

fn skip_reason(reason: arcforge_core::archive::SkipReason) -> &'static str {
    use arcforge_core::archive::SkipReason as R;
    match reason {
        R::Chosen => "chosen",
        R::NotNewer => "existing file is as new",
        R::TimeUnknown => "time cannot be compared",
        R::InSkippedFolder => "folder skipped",
        R::Layout => "layout",
        R::Duplicate => "same name in a flat extraction",
        R::LinkTargetOutside => "link target is outside the destination",
        R::LinkTargetUnsupported => "link target cannot be written safely",
        R::LinkNotCreated => "the system did not create the link",
        R::SpecialFile => "devices and FIFOs are not created",
        R::UnknownType => "the entry type has no file to create",
        R::LinkUnresolved => "the hard link names no file in the archive",
        R::Superseded => "a later entry has the same path",
        R::MacMetadataFolder => "it held only macOS metadata, which is applied or left out",
    }
}

fn block_reason(reason: arcforge_core::archive::BlockReason) -> &'static str {
    use arcforge_core::archive::BlockReason as R;
    match reason {
        R::Exists => "exists",
        R::FolderInTheWay => "a folder has this name",
        R::NotAFolder => "a file or link has this name",
        R::SourceArchive => "it is the archive being extracted",
        R::StageUnavailable => {
            "it cannot be replaced without a protected staging folder on this file system"
        }
    }
}

fn extraction_report_output(
    snapshot_id: &str,
    metadata_revision: &str,
    report: ExtractionReport,
    json: bool,
    plan: Option<&preset::Plan>,
) -> Output {
    if report.status == ExtractionStatus::Completed {
        return if json {
            let mut document = serde_json::json!({"kind":"extract","data":{
                "snapshot_id":snapshot_id,
                "metadata_revision":metadata_revision,
                "report":report,
            }});
            preset::Plan::add_to(plan, &mut document);
            json_output(document)
        } else {
            Output {
                code: 0,
                text: format!(
                    "Snapshot: {}\nMetadata revision: {}\nDestination: {}\nCompleted entries: {}\nFiles written: {}\n{}Directories created: {}\nBytes written: {}\n{}{}\n{}",
                    snapshot_id,
                    metadata_revision,
                    escape_display(&report.destination),
                    report.completed_entries.len(),
                    report.files_written,
                    links_line(&report),
                    report.directories_created,
                    report.bytes_written,
                    placement_lines(&report),
                    if report.crc32_verified {
                        "Extraction completed. Data verified for all extracted files."
                    } else {
                        "Extraction completed."
                    },
                    warning_lines(&report.warnings),
                ),
            }
        };
    }
    // A cancelled extraction reports the status the process ends with.
    let code = if report.status == ExtractionStatus::Cancelled {
        interrupt::cancelled_exit()
    } else {
        4
    };
    if json {
        return error_output(
            code,
            serde_json::json!({
                "error":report.error,
                "snapshot_id":snapshot_id,
                "metadata_revision":metadata_revision,
                "extraction":report,
            }),
        );
    }
    let status = if report.status == ExtractionStatus::Cancelled {
        "canceled"
    } else {
        "failed"
    };
    let reason = report
        .error
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_else(|| "operation did not complete".into());
    let mut text = format!(
        "arcforge-cli: extraction {status}: {}\nRetained output: {}\nCompleted entries: {} of {}\nFiles written: {}\n{}Directories created: {}\nBytes written: {}\n",
        escape_display(&reason),
        escape_display(&report.destination),
        report.completed_entries.len(),
        report.entries_planned,
        report.files_written,
        links_line(&report),
        report.directories_created,
        report.bytes_written,
    );
    text.push_str(&placement_lines(&report));
    if let Some(entry) = &report.incomplete {
        use std::fmt::Write;
        if entry.replacing {
            let _ = writeln!(
                text,
                "Incomplete entry: {} {} (the existing file was not replaced)",
                entry.entry_id,
                escape_display(&entry.path),
            );
        } else {
            let _ = writeln!(
                text,
                "Incomplete entry: {} {} ({} bytes; not verified)",
                entry.entry_id,
                escape_display(&entry.path),
                entry.bytes_written,
            );
        }
    }
    text.push_str(&warning_lines(&report.warnings));
    text.push_str("Created files remain in the destination; extraction did not complete.\n");
    Output { code, text }
}

/// Lines for merged folders, replaced, renamed and skipped outputs, when
/// there are any.
fn placement_lines(report: &ExtractionReport) -> String {
    use std::fmt::Write;
    let mut text = String::new();
    if report.directories_merged != 0 {
        let _ = writeln!(text, "Folders merged: {}", report.directories_merged);
    }
    for replaced in &report.replaced {
        let _ = writeln!(text, "Replaced: {}", escape_display(&replaced.path));
    }
    for renamed in &report.kept_both {
        let _ = writeln!(
            text,
            "Kept both: {} as {}",
            escape_display(&renamed.path),
            escape_display(&renamed.written)
        );
    }
    for skipped in &report.skipped {
        let _ = writeln!(
            text,
            "Skipped: {} ({})",
            escape_display(&skipped.path),
            skip_reason(skipped.reason)
        );
    }
    text.push_str(&apple_double_lines(&report.apple_double));
    if let Some(metadata) = &report.metadata {
        let _ = writeln!(
            text,
            "Modification times restored: {}",
            metadata.modification_times_restored
        );
        let _ = writeln!(
            text,
            "Permission modes restored: {}",
            metadata.permissions_restored
        );
    }
    if let Some(policy) = report.metadata_policy {
        let _ = writeln!(text, "{}", policy.summary);
    }
    text
}

/// The item an AppleDouble member describes, for a report line.
fn described(path: &str) -> String {
    if path.is_empty() {
        "the destination folder".to_owned()
    } else {
        escape_display(path)
    }
}

/// One line for each AppleDouble member: what was applied to which item,
/// the file it was kept as, or why it was left out.
fn apple_double_lines(outcomes: &[arcforge_core::archive::AppleDoubleOutcome]) -> String {
    use arcforge_core::archive::AppleDoubleResult;
    use std::fmt::Write;
    let mut text = String::new();
    for outcome in outcomes {
        let path = escape_display(&outcome.path);
        match &outcome.result {
            AppleDoubleResult::Applied {
                applied,
                not_applied,
            } => {
                let applied = if applied.is_empty() {
                    "nothing".to_owned()
                } else {
                    applied
                        .iter()
                        .map(|name| escape_display(name))
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                let _ = write!(
                    text,
                    "macOS metadata {path}: applied {applied} to {}",
                    described(&outcome.describes)
                );
                if !not_applied.is_empty() {
                    let rest = not_applied
                        .iter()
                        .map(|item| format!("{} ({})", escape_display(&item.name), item.reason))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let _ = write!(text, "; not applied: {rest}");
                }
                text.push('\n');
            }
            AppleDoubleResult::Kept { written } => {
                let _ = writeln!(
                    text,
                    "macOS metadata {path}: kept as file {}",
                    escape_display(written)
                );
            }
            AppleDoubleResult::Skipped { reason } => {
                let _ = writeln!(text, "macOS metadata {path}: left out ({})", reason.label());
            }
        }
    }
    text
}

/// One `Warning:` line for each problem that did not stop an operation.
fn warning_lines(warnings: &[String]) -> String {
    warnings
        .iter()
        .map(|warning| format!("Warning: {}\n", escape_display(warning)))
        .collect()
}

/// A JSON object of `fields` and one more member, `key`, whose value is
/// serialized as it is written instead of being built in memory first.
/// The members keep the sorted order of `fields`.
struct WithMember<'a, T: ?Sized> {
    fields: serde_json::Map<String, serde_json::Value>,
    key: &'static str,
    value: &'a T,
}

impl<T: serde::Serialize + ?Sized> serde::Serialize for WithMember<'_, T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(self.fields.len() + 1))?;
        let mut pending = Some(self.value);
        // A field of the same name, such as an emptied list, is replaced.
        for (key, value) in self
            .fields
            .iter()
            .filter(|(key, _)| key.as_str() != self.key)
        {
            if key.as_str() > self.key
                && let Some(member) = pending.take()
            {
                map.serialize_entry(self.key, member)?;
            }
            map.serialize_entry(key, value)?;
        }
        if let Some(member) = pending {
            map.serialize_entry(self.key, member)?;
        }
        map.end()
    }
}

/// Write `document` to standard output while it is serialized. A listing
/// has a record for every entry, and building the whole text first held a
/// million entries several times over in memory.
fn stream_json(document: &impl serde::Serialize, stdout: &mut dyn Write) -> Output {
    stream_output(stdout, |writer| {
        serde_json::to_writer_pretty(&mut *writer, document).map_err(io::Error::from)?;
        writer.write_all(b"\n")
    })
}

fn stream_output(
    stdout: &mut dyn Write,
    write: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> Output {
    let mut writer = io::BufWriter::with_capacity(1 << 16, stdout);
    let written = write(&mut writer).and_then(|()| writer.flush());
    match written {
        Ok(()) => Output {
            code: 0,
            text: String::new(),
        },
        // A reader that stops early, such as `head`, is not a failure.
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Output {
            code: 0,
            text: String::new(),
        },
        Err(error) => Output {
            code: 1,
            text: format!(
                "arcforge-cli: output failed: {}\n",
                escape_display(&error.to_string())
            ),
        },
    }
}

impl ArchiveOptions {
    /// Charge the open of `snapshot` to the script's budget: the operation
    /// that follows gets only what is left of its read and time limits.
    fn charge_open(&mut self, snapshot: &ArchiveSnapshot) {
        self.remaining = self.budget.after_open(snapshot);
        if let Some(time) = self.remaining.time {
            self.limits.operation_timeout = time;
            self.stream_limits.operation_timeout = time;
        }
        if let Some(bytes) = self.remaining.read_bytes {
            self.limits.max_read_bytes = bytes;
            self.stream_limits.max_read_bytes = bytes;
        }
    }

    /// Check the plan of a save before the archive opens. An extraction
    /// needs the archive for that and checks its own.
    fn prepare_post_actions(&self, operation: ArchiveOperation) -> Result<(), Output> {
        let Some(after) = &self.after else {
            return Ok(());
        };
        let target = match self.publication {
            Publication::ReplaceSource => &self.path,
            _ => self.output.as_ref().unwrap_or(&self.path),
        };
        match operation {
            ArchiveOperation::Extract => Ok(()),
            ArchiveOperation::Update => after.prepare(|plan, host| {
                PreparedPostActions::for_inputs(
                    plan,
                    PostActionOperation::Update,
                    &self.sources,
                    std::slice::from_ref(target),
                    target,
                    host,
                )
            }),
            _ => after.prepare(|plan, host| PreparedPostActions::for_edit(plan, target, host)),
        }
    }

    fn has_save_target(&self) -> bool {
        self.output.is_some() || self.publication == Publication::ReplaceSource
    }

    fn rewrite_preview(
        &self,
        snapshot: &ArchiveSnapshot,
        edits: ArchiveEdits<'_>,
        cancel: &CancellationToken,
    ) -> Result<RewriteMetadataPreview, ArchiveError> {
        preview_archive_rewrite(
            snapshot,
            edits,
            self.save_target(),
            self.save_limits(snapshot)?,
            cancel,
        )
    }

    fn save_edits(
        &self,
        snapshot: &ArchiveSnapshot,
        edits: ArchiveEdits<'_>,
        cancel: &CancellationToken,
    ) -> Result<arcforge_core::archive::SavedArchive, ArchiveError> {
        let saved = rewrite_review::save(
            snapshot,
            edits,
            self.save_target(),
            self.save_limits(snapshot)?,
            cancel,
            self.expected_rewrite.as_deref(),
        )?;
        if let Some(after) = &self.after {
            after.wrote(&saved.snapshot);
        }
        Ok(saved)
    }

    /// The limits of a save of `snapshot`: the ones the command set. Every
    /// format honors the --max-* options, but a ZIP write profile is for the
    /// ZIP provider's saves only, ZIP and ZIP64, so another format refuses a
    /// profile that sets limits rather than ignore them.
    fn save_limits(&self, snapshot: &ArchiveSnapshot) -> Result<&StreamLimits, ArchiveError> {
        if sets_zip_limits(self.zip_profile) && snapshot.capabilities().provider != "zip-rs" {
            return Err(ArchiveError::Unsupported(format!(
                "{ZIP_WRITE_LIMITS} standard and large-archives set limits for a ZIP only, and this archive is not a ZIP; no-limits, the default, is accepted, and a --max-* option sets a limit on any save"
            )));
        }
        Ok(&self.stream_limits)
    }

    /// The validated destination of delete, rename and convert-filenames.
    fn save_target(&self) -> SaveTarget<'_> {
        match self.publication {
            Publication::ReplaceSource => SaveTarget::ReplaceSource,
            Publication::ReplaceExisting => {
                let output = self.output.as_deref().expect("validated ZIP output");
                // --overwrite creates a missing file, like a confirmed name
                // from a Save panel. Exclusive creation still refuses a race.
                match std::fs::symlink_metadata(output) {
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        SaveTarget::NewFile(output)
                    }
                    _ => SaveTarget::ReplaceExisting(output),
                }
            }
            Publication::NewFile => {
                SaveTarget::NewFile(self.output.as_deref().expect("validated ZIP output"))
            }
        }
    }
}

/// Classify a save failure for scripts. Every error returned before the
/// commit point leaves the source and any existing destination unchanged; a
/// verified output that could not be published remains at `recovery_path`.
fn save_outcome(error: &ArchiveError) -> &'static str {
    match error {
        ArchiveError::SaveNotPublished { .. } => "recoverable",
        _ => "unchanged",
    }
}

/// A successful save's text report, followed by any warning about the
/// published file.
pub(crate) fn saved_text(summary: String, report: &arcforge_core::archive::EditReport) -> String {
    let mut text = summary;
    if report.retained_crc32_verified && report.entries_retained > 0 {
        text.push_str(" Retained data verified.");
    }
    text.push('\n');
    if let Some(encryption) = &report.encryption {
        text.push_str(&encryption.summary());
        text.push_str(".\n");
    }
    if report.source_revalidated {
        text.push_str("The archive changed on disk after it was opened, but its entries and headers did not, so it was saved.\n");
    }
    if let Some(policy) = report.metadata_policy {
        text.push_str(policy.summary);
        text.push('\n');
    }
    let files = |count: usize| {
        if count == 1 {
            "1 kept file was".to_owned()
        } else {
            format!("{count} kept files were")
        }
    };
    if report.retained_unverified > 0 {
        text.push_str(&format!(
            "{} copied without decoding, and the archive has no recovery record to check them against; Test checks them.\n",
            files(report.retained_unverified)
        ));
    } else if report.retained_copied > 0 {
        text.push_str(&format!(
            "{} copied without decoding; the source's recovery record found no damage.\n",
            files(report.retained_copied)
        ));
    }
    text.push_str(&warning_lines(&report.post_commit_warnings));
    text
}

fn save_error(error: ArchiveError, json: bool) -> Output {
    if !json {
        let mut output = archive_error(error.clone(), false);
        if save_outcome(&error) == "unchanged" {
            output
                .text
                .push_str("arcforge-cli: no archive was replaced or created.\n");
        }
        return output;
    }
    error_output(
        operation_exit_code(&error),
        serde_json::json!({"error":error, "outcome":save_outcome(&error)}),
    )
}

/// Whether `operation` reads the data of entries, so an encrypted entry
/// needs the password.
const fn reads_entry_data(operation: ArchiveOperation) -> bool {
    matches!(
        operation,
        ArchiveOperation::Preview
            | ArchiveOperation::Extract
            | ArchiveOperation::ExportEntry
            | ArchiveOperation::Test
            | ArchiveOperation::Hash
    )
}

/// Whether `operation` saves the archive again, which checks its encrypted
/// files with the password, or writes them with it (#507, #77).
const fn saves_with_password(operation: ArchiveOperation) -> bool {
    matches!(
        operation,
        ArchiveOperation::Delete
            | ArchiveOperation::Rename
            | ArchiveOperation::Move
            | ArchiveOperation::Copy
            | ArchiveOperation::NewFolder
            | ArchiveOperation::Comment
            | ArchiveOperation::Password
            | ArchiveOperation::ConvertFilenames
            | ArchiveOperation::Update
    )
}

/// Open the archive with the password the flags provide. With
/// `--ask-password` the terminal is asked when the headers are encrypted,
/// or when an entry the operation reads or a save writes again is, and
/// asked again after a wrong password, at most
/// [`password::TERMINAL_ATTEMPTS`] times. Only the password given for this
/// command is tried; nothing is guessed. Each
/// `--inner` archive is opened as [`open_inner`] says.
fn open_with_password(
    operation: ArchiveOperation,
    options: &ArchiveOptions,
    policy: &FilenamePolicy,
    cancel: &CancellationToken,
) -> Result<ArchiveSnapshot, Output> {
    let name = options.path.file_name().map_or_else(
        || options.path.to_string_lossy(),
        |name| name.to_string_lossy(),
    );
    let prompt = format!("Password for “{}”: ", escape_display(&name));
    let terminal = options.password == PasswordSource::Terminal;
    // A preset's password in the credential store, read when the archive
    // turns out to need one, and once.
    let mut stored = options
        .preset
        .as_ref()
        .and_then(|plan| plan.stored.as_ref());
    let mut given = match options.password {
        PasswordSource::Stdin => Some(password::read_stdin().map_err(|error| usage_error(&error))?),
        PasswordSource::Terminal if !password::terminal_available() => {
            return Err(usage_error(
                "--ask-password needs a terminal; in a script use --password-stdin",
            ));
        }
        _ => None,
    };
    let mut attempts = 0;
    // One budget for everything this invocation opens: the selected file,
    // each detection and each --inner layer. A retry draws on what is left.
    // It has no limit unless a script sets --max-read-bytes or
    // --time-limit-seconds; the operation then gets what the chain left.
    let budget =
        options
            .budget
            .traversal(&options.limits, options.traversal_limits.clone(), cancel);
    // Plain names beside the archive, and the files given for names.
    let mut sidecars = SidecarPolicy::siblings_of(&options.path);
    for (name, path) in &options.sidecars {
        sidecars.approve(&SidecarReference::Derived(name.clone()), path.clone());
    }
    let snapshot = loop {
        let progress = open_progress::TerminalProgress::new();
        let mut request = OpenRequest::new(policy, &options.limits, &budget);
        request.open_as = options.open_as.as_deref();
        request.password = given.as_ref();
        request.progress = progress.sink().clone();
        request.sidecars = Some(&sidecars);
        let opened = builtin_registry().open_request(&options.path, &request);
        progress.clear();
        match opened {
            Ok(snapshot) => break snapshot,
            Err(error)
                if (terminal || stored.is_some())
                    && attempts < password::TERMINAL_ATTEMPTS
                    && match &error {
                        ArchiveError::PasswordRequired { .. } => given.is_none(),
                        ArchiveError::WrongPassword { .. } => true,
                        _ => false,
                    } =>
            {
                if let Some(id) = stored.take() {
                    given = preset::system_password(id);
                    continue;
                }
                if matches!(error, ArchiveError::WrongPassword { .. }) {
                    let diagnosis = diagnose_open(&options.path, &error);
                    password::say(&diagnosis.failure.summary(&name))
                        .map_err(|error| usage_error(&error))?;
                }
                attempts += 1;
                match password::ask(&prompt).map_err(|error| usage_error(&error))? {
                    password::Typed::Password(typed) => given = Some(typed),
                    password::Typed::Nothing => {
                        return Err(open_failure(&options.path, error, options.json));
                    }
                }
            }
            Err(error) => return Err(open_failure(&options.path, error, options.json)),
        }
    };
    // Opening an --inner entry reads the entry's data.
    let uses_password = reads_entry_data(operation)
        || saves_with_password(operation)
        || conversion::opens_encrypted_payload(operation, options)
        || !options.inner.is_empty();
    if uses_password
        && let Some(id) = stored
        && snapshot.password_status() == PasswordStatus::Missing
        && let Some(password) = preset::system_password(id)
    {
        match snapshot.unlock(&password, None, cancel) {
            Ok(()) => given = Some(password),
            Err(error @ ArchiveError::WrongPassword { .. }) if terminal => {
                let diagnosis = diagnose_open(&options.path, &error);
                password::say(&diagnosis.failure.summary(&name))
                    .map_err(|error| usage_error(&error))?;
            }
            Err(error) => return Err(archive_error(error, options.json)),
        }
    }
    if terminal && uses_password && snapshot.password_status() == PasswordStatus::Missing {
        let mut wrong = None;
        while attempts < password::TERMINAL_ATTEMPTS {
            attempts += 1;
            let password::Typed::Password(typed) =
                password::ask(&prompt).map_err(|error| usage_error(&error))?
            else {
                // A password change cannot proceed without the old password.
                // Stop here instead of prompting for a new one after Ctrl+C.
                if operation == ArchiveOperation::Password {
                    return Err(archive_error(
                        ArchiveError::PasswordRequired { entry_id: None },
                        options.json,
                    ));
                }
                // Other operations report each encrypted entry as needing
                // the password.
                return open_inner(snapshot, operation, options, policy, &budget, given);
            };
            match snapshot.unlock(&typed, None, cancel) {
                Ok(()) => return open_inner(snapshot, operation, options, policy, &budget, given),
                Err(error @ ArchiveError::WrongPassword { .. }) => {
                    let diagnosis = diagnose_open(&options.path, &error);
                    password::say(&diagnosis.failure.summary(&name))
                        .map_err(|error| usage_error(&error))?;
                    wrong = Some(error);
                }
                Err(error) => return Err(archive_error(error, options.json)),
            }
        }
        if let Some(error) = wrong {
            return Err(archive_error(error, options.json));
        }
    }
    open_inner(snapshot, operation, options, policy, &budget, given)
}

/// Open each `--inner` entry as an archive, inside the one before it,
/// under the invocation's budget. The result is read-only.
///
/// Each layer is first tried with the password the layer before took, if
/// any: with `--password-stdin` that one password is all there is. With
/// `--ask-password` a layer that needs another one, for its headers or for
/// the entries the next layer or the operation reads, asks for it, naming
/// the layer, at most [`password::TERMINAL_ATTEMPTS`] times.
fn open_inner(
    mut snapshot: ArchiveSnapshot,
    operation: ArchiveOperation,
    options: &ArchiveOptions,
    policy: &FilenamePolicy,
    budget: &TraversalBudget,
    mut password: Option<arcforge_core::archive::ArchivePassword>,
) -> Result<ArchiveSnapshot, Output> {
    let terminal = options.password == PasswordSource::Terminal;
    for (index, layer) in options.inner.iter().enumerate() {
        if options.traversal_limits.max_decoded_bytes != u64::MAX
            && !matches!(
                snapshot.capabilities().provider.as_str(),
                "zip-rs" | "sevenz-rust2"
            )
        {
            let error = ArchiveError::Unsupported(
                "--max-inner-decoded-bytes requires a ZIP or 7z containing the inner entry".into(),
            );
            return Err(inner_failure(&snapshot, index, layer, error, options));
        }
        let label = layer_label(&snapshot, layer);
        let prompt = format!("Password for {label}: ");
        let mut attempts = 0;
        let mut typed = false;
        let child = loop {
            let mut request = OpenRequest::new(policy, &options.limits, budget);
            request.open_as = layer.open_as.as_deref();
            request.password = password.as_ref();
            request.spool_limit = options.max_spool_bytes;
            let progress = open_progress::TerminalProgress::new();
            request.progress = progress.sink().clone();
            let opened = builtin_registry().open_nested(&snapshot, layer.entry, &request);
            progress.clear();
            match opened {
                Ok(child) => break child,
                Err(
                    error @ (ArchiveError::PasswordRequired { .. }
                    | ArchiveError::WrongPassword { .. }),
                ) if terminal && attempts < password::TERMINAL_ATTEMPTS => {
                    // The password the layer before took is tried without
                    // a word; only one typed for this layer is called wrong.
                    if typed && let ArchiveError::WrongPassword { evidence, .. } = &error {
                        password::say(&wrong_password_line(&label, *evidence))
                            .map_err(|error| usage_error(&error))?;
                    }
                    attempts += 1;
                    match password::ask(&prompt).map_err(|error| usage_error(&error))? {
                        password::Typed::Password(entered) => {
                            password = Some(entered);
                            typed = true;
                        }
                        password::Typed::Nothing => {
                            return Err(inner_failure(&snapshot, index, layer, error, options));
                        }
                    }
                }
                Err(error) => {
                    return Err(inner_failure(&snapshot, index, layer, error, options));
                }
            }
        };
        // Open headers and encrypted entries: the next layer's entry, or
        // the entries the operation reads, need the password.
        let reads_data = index + 1 < options.inner.len()
            || reads_entry_data(operation)
            || conversion::opens_encrypted_payload(operation, options);
        if terminal && reads_data && child.password_status() == PasswordStatus::Missing {
            let mut wrong = None;
            let mut tries = 0;
            loop {
                if tries == password::TERMINAL_ATTEMPTS {
                    if let Some(error) = wrong {
                        return Err(archive_error(error, options.json));
                    }
                    break;
                }
                tries += 1;
                let password::Typed::Password(entered) =
                    password::ask(&prompt).map_err(|error| usage_error(&error))?
                else {
                    // Cancelled: the operation reports each encrypted entry
                    // as needing the password.
                    break;
                };
                match child.unlock(&entered, None, budget.cancellation()) {
                    Ok(()) => {
                        password = Some(entered);
                        break;
                    }
                    Err(error @ ArchiveError::WrongPassword { .. }) => {
                        if let ArchiveError::WrongPassword { evidence, .. } = &error {
                            password::say(&wrong_password_line(&label, *evidence))
                                .map_err(|error| usage_error(&error))?;
                        }
                        wrong = Some(error);
                    }
                    Err(error) => return Err(archive_error(error, options.json)),
                }
            }
        }
        snapshot = child;
    }
    Ok(snapshot)
}

/// An `--inner` layer as a prompt or a message names it: entry 0 (“b.rar”)
/// of “a.zip”, or of “a.zip › b.zip” further in.
fn layer_label(parent: &ArchiveSnapshot, layer: &InnerLayer) -> String {
    let inside = escape_display(&parent.nesting_path(" › "));
    match parent.entry(layer.entry) {
        Some(entry) => format!(
            "entry {} (“{}”) of “{inside}”",
            layer.entry,
            entry.name.shown()
        ),
        None => format!("entry {} of “{inside}”", layer.entry),
    }
}

/// What the terminal says after a typed password for `label` was wrong.
fn wrong_password_line(label: &str, evidence: arcforge_core::archive::PasswordEvidence) -> String {
    match evidence {
        arcforge_core::archive::PasswordEvidence::CheckValue => {
            format!("The password for {label} is not correct.")
        }
        arcforge_core::archive::PasswordEvidence::Checksum => {
            format!("{label} could not be decrypted with this password.")
        }
    }
}

/// The lines `info` prints for a selected entry that is an AppleDouble
/// file or has one: what it describes and what it holds, or which members
/// carry its macOS metadata.
fn apple_double_text(entry: &arcforge_core::archive::EntryProperties) -> Option<String> {
    use arcforge_core::archive::{AppleDoubleContent, AppleDoubleTarget};
    if let Some(member) = &entry.apple_double {
        let describes = if member.describes.is_empty() {
            "the folder the archive was made from".to_owned()
        } else {
            escape_display(&member.describes)
        };
        let target = match &member.target {
            AppleDoubleTarget::Entry { entry_id } => format!("entry {entry_id}"),
            AppleDoubleTarget::Root => "the extraction's folder".into(),
            AppleDoubleTarget::ImplicitFolder => "a folder without an entry of its own".into(),
            AppleDoubleTarget::Missing => "no matching item".into(),
            AppleDoubleTarget::Ambiguous { items, members } => format!(
                "ambiguous: {} items, {} AppleDouble files",
                items.len(),
                members.len()
            ),
        };
        let mut text = format!(
            "Entry {}: AppleDouble file for {describes} ({target}); {}",
            entry.id,
            member.content.label()
        );
        if let AppleDoubleContent::Metadata { summary } = &member.content {
            let mut parts = Vec::new();
            if summary.finder_info {
                parts.push("Finder info".to_owned());
            }
            if summary.resource_fork_bytes > 0 {
                parts.push(format!(
                    "resource fork ({} bytes)",
                    summary.resource_fork_bytes
                ));
            }
            for attribute in &summary.attributes {
                parts.push(format!(
                    "{} ({} bytes)",
                    escape_display(&attribute.name),
                    attribute.bytes
                ));
            }
            parts.extend(summary.other_records.iter().cloned());
            if !parts.is_empty() {
                text.push_str(": ");
                text.push_str(&parts.join(", "));
            }
        }
        text.push('\n');
        return Some(text);
    }
    (!entry.apple_double_members.is_empty()).then(|| {
        let ids: Vec<String> = entry
            .apple_double_members
            .iter()
            .map(ToString::to_string)
            .collect();
        format!(
            "Entry {}: macOS metadata named in AppleDouble entries {}\n",
            entry.id,
            ids.join(", ")
        )
    })
}

/// Where an archive was read from, for `info`: the archives it is inside,
/// how it was read when that was not the whole file by its signature, and
/// the other ways to read it.
fn location_lines(snapshot: &ArchiveSnapshot) -> String {
    let Some(location) = &snapshot.location else {
        return String::new();
    };
    let mut text = String::new();
    if location.is_nested() {
        text.push_str(&format!(
            "Inside: {}\n",
            escape_display(&snapshot.nesting_path(" › "))
        ));
    }
    if let Some(layer) = location.current() {
        let interpretation = &layer.interpretation;
        if !layer.alternatives.is_empty()
            || interpretation.confidence != arcforge_core::archive::source::Confidence::Signature
        {
            text.push_str(&format!(
                "Opened as: {} ({})\nEvidence: {}\n",
                interpretation.description(),
                interpretation.id,
                escape_display(&interpretation.evidence)
            ));
        }
        if !layer.alternatives.is_empty() {
            text.push_str(&format!(
                "Can also open as: {}\n",
                layer
                    .alternatives
                    .iter()
                    .map(|item| format!("{} ({})", item.description(), item.id))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    text
}

/// Say which `--inner` entry did not open, inside which archive, and why.
fn inner_failure(
    parent: &ArchiveSnapshot,
    index: usize,
    layer: &InnerLayer,
    error: ArchiveError,
    options: &ArchiveOptions,
) -> Output {
    let code = operation_exit_code(&error);
    let inside = parent.nesting_path(" › ");
    let name = parent
        .entry(layer.entry)
        .map(|entry| entry.name.display.clone());
    if options.json {
        return error_output(
            code,
            serde_json::json!({
                "error": error,
                "inner": {"index": index, "entry_id": layer.entry, "name": name, "inside": inside},
            }),
        );
    }
    let mut text = format!(
        "arcforge-cli: {} did not open as an archive: {}\n",
        layer_label(parent, layer),
        escape_display(&error.to_string())
    );
    if let ArchiveError::InterpretationRequired {
        interpretations, ..
    } = &error
    {
        text.push_str(&interpretation_hint(
            &format!("--inner {}=", layer.entry),
            interpretations,
        ));
    }
    // A layer that needs a password after --ask-password was cancelled at
    // its prompt; the flag is no news to the user.
    if let Some(hint) = error_hint(&error)
        && options.password == PasswordSource::None
    {
        text.push_str(&hint);
    }
    Output { code, text }
}

/// How to choose among `interpretations` with `flag`, one per line.
fn interpretation_hint(
    flag: &str,
    interpretations: &[arcforge_core::archive::Interpretation],
) -> String {
    let mut text = String::from("Choose one:\n");
    for item in interpretations {
        text.push_str(&format!(
            "  {flag}{}    {}\n",
            item.id,
            escape_display(&item.evidence)
        ));
    }
    text
}

/// What RAR's recovery data can do for an archive that did not open (#83):
/// rebuild a set's volumes from its recovery volumes, or repair a damaged
/// archive from its recovery record. The desktop offers the same actions.
fn recovery_hint(path: &Path, failure: &arcforge_core::archive::OpenFailure) -> &'static str {
    use arcforge_core::archive::{OpenFailure, UnsupportedLayout};
    match failure {
        OpenFailure::UnsupportedLayout {
            layout: UnsupportedLayout::RarRecoveryVolume,
        } => {
            "Check the set with check-volumes, and rebuild its missing or damaged volumes with rebuild-volumes.\n"
        }
        OpenFailure::MissingSidecar { kind, .. }
            if kind.starts_with("volume")
                && arcforge_core::archive::rar::recovery_volumes_beside(path) =>
        {
            "Recovery volumes of the set are beside it: rebuild the missing volume with rebuild-volumes.\n"
        }
        OpenFailure::BrokenArchive { format: "RAR", .. } => {
            "If the archive has a recovery record, repair writes a repaired copy: repair FILE --output NEW.\n"
        }
        _ => "",
    }
}

/// Say why the archive did not open, from its content, with an exit code
/// for each case (#150).
fn open_failure(path: &Path, error: ArchiveError, json: bool) -> Output {
    let diagnosis = diagnose_open(path, &error);
    let code = if error == ArchiveError::Cancelled {
        interrupt::cancelled_exit()
    } else {
        diagnosis.failure.exit_code()
    };
    if json {
        return error_output(
            code,
            serde_json::json!({"error": error, "open_failure": diagnosis}),
        );
    }
    let name = path
        .file_name()
        .map_or_else(|| path.to_string_lossy(), |name| name.to_string_lossy());
    let mut text = format!(
        "arcforge-cli: {}\n{}\n",
        escape_display(&diagnosis.failure.summary(&name)),
        escape_display(&diagnosis.failure.explanation())
    );
    if diagnosis.failure.can_scan() {
        text.push_str("Use --scan-entries to list and extract the entries that are there.\n");
    }
    if let Some(hint) = error_hint(&error) {
        text.push_str(&hint);
    }
    match &error {
        ArchiveError::MissingSidecar {
            reference, native, ..
        } if !reference.is_empty() => {
            text.push_str(&format!(
                "If it is elsewhere or named differently, give it with --sidecar {}.\n",
                sidecar_argument(native, reference)
            ));
        }
        ArchiveError::SidecarDenied {
            reference,
            native,
            selectable: true,
            ..
        } if !reference.is_empty() => {
            text.push_str(&format!(
                "To use the file itself, give it with --sidecar {}.\n",
                sidecar_argument(native, reference)
            ));
        }
        _ => {}
    }
    if let ArchiveError::InterpretationRequired {
        interpretations, ..
    } = &error
    {
        text.push_str(&interpretation_hint("--open-as ", interpretations));
    }
    text.push_str(recovery_hint(path, &diagnosis.failure));
    text.push_str(&format!(
        "Technical detail: {}\n",
        escape_display(&diagnosis.technical)
    ));
    Output { code, text }
}

fn archive_error(error: ArchiveError, json: bool) -> Output {
    archive_error_with_warnings(error, json, &[])
}

/// What to do next, for an error the user can resolve: how to give a
/// password, how to see why items are blocked, or a larger volume size. A
/// blocked item can have a reason the error does not name, such as a
/// replacement that cannot be staged, which the review explains.
fn error_hint(error: &ArchiveError) -> Option<String> {
    match error {
        ArchiveError::PasswordRequired { .. } => Some(
            "Give the password with --ask-password, or with --password-stdin in a script.\n"
                .into(),
        ),
        ArchiveError::OutputConflicts { .. } => Some(
            "Run the command with --dry-run to see why each item is blocked, and choose another action with --if-exists, --folders or --choice PATH=ACTION.\n".into(),
        ),
        ArchiveError::VolumeTooSmall { .. } => Some("Give a larger --volume-size.\n".into()),
        _ => memory_hint(error).map(|hint| format!("{hint}\n")),
    }
}

/// How to let a decoder take the memory `error` says it needs: the option
/// with that amount. The desktop asks instead.
pub(crate) fn memory_hint(error: &ArchiveError) -> Option<String> {
    let ArchiveError::MemoryNeeded { needed, limit } = error else {
        return None;
    };
    Some(match limit {
        MemoryLimit::Available { .. } | MemoryLimit::Unmeasured { .. } => format!(
            "To decode it anyway, give {MAX_MEMORY_BYTES} {needed}; the system may then page memory to disk."
        ),
        MemoryLimit::Allowed { .. }
        | MemoryLimit::Background { .. }
        | MemoryLimit::Unasked { .. } => {
            format!("To decode it, give {MAX_MEMORY_BYTES} {needed} or more.")
        }
    })
}

/// The `--max-memory-bytes` value of `limits`, when the command gave it.
fn memory_option(given: bool, limits: &StreamLimits) -> Option<u64> {
    match limits.decoder_memory {
        DecoderMemory::Allowed(bytes) if given => Some(bytes),
        _ => None,
    }
}

/// The exit code for a failed archive operation: 2 for a volume size too
/// small for a set, as for another option that cannot be used, 7 for a
/// layout ArcForge does not read, as for such a format, 14 for a
/// wrong password, 15 for a password that was needed and not given, 16 for
/// a file that needs --open-as or --inner ID=, 17 for a missing file the
/// archive needs beside it, 18 for one that was refused, the status the
/// shell sees when a signal stopped it (130 for Ctrl+C, 143 for SIGTERM,
/// 129 for SIGHUP), else 4.
fn operation_exit_code(error: &ArchiveError) -> u8 {
    match error {
        ArchiveError::VolumeTooSmall { .. } => 2,
        ArchiveError::UnsupportedLayout(_) => 7,
        ArchiveError::WrongPassword { .. } => 14,
        ArchiveError::PasswordRequired { .. } => 15,
        ArchiveError::InterpretationRequired { .. } => 16,
        ArchiveError::MissingSidecar { .. } => 17,
        ArchiveError::SidecarDenied { .. } => 18,
        ArchiveError::Cancelled => interrupt::cancelled_exit(),
        _ => 4,
    }
}

fn archive_error_with_warnings(error: ArchiveError, json: bool, warnings: &[String]) -> Output {
    let code = operation_exit_code(&error);
    if json {
        let mut data = serde_json::json!({"error":error});
        if !warnings.is_empty() {
            data["warnings"] = serde_json::json!(warnings);
        }
        return error_output(code, data);
    }
    let text = format!(
        "arcforge-cli: {}\n{}{}",
        escape_display(&error.to_string()),
        error_hint(&error).unwrap_or_default(),
        warning_lines(warnings)
    );
    Output { code, text }
}

fn render_text(result: CommandResult) -> String {
    match result {
        CommandResult::Version(info) => format!("{} {} ({})", info.name, info.version, info.stage),
        // `commands` lists this program's own commands too.
        CommandResult::Commands(_) => discovery::output(false).text.trim_end().to_owned(),
        CommandResult::Doctor(report) => format!(
            "ArcForge {} ({})\nReady for archive operations: {}\nArchive providers: {}\nSupported archive formats: {}\nFormat records: {} ({} offered, {} pending; see formats)\nCodec libraries: {}\n{}",
            report.application.version,
            report.application.stage,
            report.ready_for_archive_operations,
            report.archive_provider_count,
            report.supported_archive_formats.join(", "),
            report.format_support.records,
            report.format_support.offered.len(),
            report.format_support.pending,
            backend_summary(&report.backends),
            report.scope
        ),
        CommandResult::Formats(report) => render_formats(&report),
    }
}

/// The codec libraries' self-checks in one line: those that failed, with
/// the reason, or that every one passed.
fn backend_summary(backends: &[arcforge_core::archive::backends::BackendStatus]) -> String {
    use arcforge_core::archive::backends::BackendState;
    let failed: Vec<String> = backends
        .iter()
        .filter_map(|backend| match &backend.state {
            BackendState::Ok => None,
            BackendState::Failed(reason) => Some(format!("{} failed ({reason})", backend.id)),
        })
        .collect();
    if failed.is_empty() {
        format!("{} checked, all passed", backends.len())
    } else {
        failed.join("; ")
    }
}

/// One line per format record: its summary status, provider and either
/// the operations it offers here or the issues that own it.
fn render_formats(report: &arcforge_core::archive::support::SupportReport) -> String {
    use std::fmt::Write;
    let mut text = format!(
        "Format support ({} version {}); --json for every record, --markdown for the page\n{:<18} {:<12} {:<9} Operations or issues\n",
        report.schema, report.version, "Format", "Status", "Provider"
    );
    for format in &report.formats {
        let record = format.record;
        let detail = if record.operations.is_empty() {
            record
                .pending
                .iter()
                .map(|issue| format!("#{issue}"))
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            record
                .operations
                .iter()
                .filter(|operation| operation.status.offered())
                .map(|operation| match operation.status {
                    arcforge_core::archive::support::SupportStatus::Verified => {
                        operation.operation.name().to_owned()
                    }
                    status => format!("{} ({})", operation.operation.name(), status.name()),
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let _ = writeln!(
            text,
            "{:<18} {:<12} {:<9} {}",
            record.id,
            format.summary.name(),
            record.provider.unwrap_or("-"),
            detail
        );
        for unavailable in &format.unavailable_here {
            let _ = writeln!(
                text,
                "  {} is unavailable here: {}",
                unavailable.operation.name(),
                unavailable.reason
            );
        }
    }
    let _ = writeln!(text, "\nNative preview hosts");
    for host in report.preview_hosts {
        let detail = if host.formats.is_empty() {
            host.pending
                .iter()
                .map(|issue| format!("#{issue}"))
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            host.formats.join(", ")
        };
        let _ = writeln!(
            text,
            "{:<18} {:<12} {:<9} {}",
            host.id,
            host.status.name(),
            host.source.name(),
            detail
        );
    }
    text.trim_end().to_owned()
}

fn editor_digest(value: &OsStr) -> Option<[u8; 32]> {
    let value = value.to_str()?;
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut digest = [0; 32];
    for (index, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(digest)
}

fn usage_error(message: &str) -> Output {
    Output {
        code: 2,
        text: format!("arcforge-cli: {}. See --help.\n", escape_display(message)),
    }
}

fn command_error(error: CommandError, json: bool) -> Output {
    let code = match error {
        CommandError::UnknownCommand(_) | CommandError::ArgumentsRequired(_) => 2,
        CommandError::NotImplemented(_) => 3,
    };
    match (json, &error) {
        (true, CommandError::NotImplemented(command)) => error_output(
            code,
            serde_json::json!({"error": {
                "kind": "not_implemented",
                "command": command,
                "message": error.to_string(),
            }}),
        ),
        _ => Output {
            code,
            text: format!("arcforge-cli: {}\n", escape_display(&error.to_string())),
        },
    }
}

/// The `NAME=PATH` argument a `--sidecar` hint shows, so that it can be
/// pasted into a shell as one argument. On Unix the name gives its own
/// bytes back in a POSIX shell: as it is when it holds only characters a
/// shell takes as they are, otherwise quoted as `$'…'`, with a byte that
/// is not UTF-8 or not printable as `\xNN`. On Windows the name is shown
/// as text, and the whole argument is quoted when cmd or PowerShell would
/// split or change it: PowerShell splits `"a b"=PATH` after the quote.
#[cfg(unix)]
fn sidecar_argument(native: &OsStr, reference: &str) -> String {
    format!("{}=PATH", sidecar_name_argument(native, reference))
}

#[cfg(not(unix))]
fn sidecar_argument(native: &OsStr, reference: &str) -> String {
    let _ = native;
    // A Windows file name cannot contain a double quote.
    let text = format!("{}=PATH", escape_display(reference));
    if text
        .chars()
        .any(|c| c.is_whitespace() || "&|<>^%!();,'`$@{}#".contains(c))
    {
        format!("\"{text}\"")
    } else {
        text
    }
}

#[cfg(unix)]
fn sidecar_name_argument(native: &OsStr, reference: &str) -> String {
    use std::os::unix::ffi::OsStrExt as _;
    let bytes = native.as_bytes();
    if bytes.is_empty() {
        return escape_display(reference);
    }
    let plain = |byte: &u8| byte.is_ascii_alphanumeric() || b"._+-,@%:/".contains(byte);
    if bytes.iter().all(plain) {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let mut quoted = String::from("$'");
    for chunk in bytes.utf8_chunks() {
        for character in chunk.valid().chars() {
            match character {
                '\'' => quoted.push_str("\\'"),
                '\\' => quoted.push_str("\\\\"),
                character if character.is_control() => {
                    let mut buffer = [0; 4];
                    for byte in character.encode_utf8(&mut buffer).bytes() {
                        quoted.push_str(&format!("\\x{byte:02x}"));
                    }
                }
                character => quoted.push(character),
            }
        }
        for byte in chunk.invalid() {
            quoted.push_str(&format!("\\x{byte:02x}"));
        }
    }
    quoted.push('\'');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;
    use arcforge_core::archive::DownloadMarkOutcome;
    use arcforge_core::archive::IncompleteExtractionEntry;

    #[test]
    fn editor_saved_requires_the_completed_digest_and_ignores_ordinary_files() {
        let command = [
            OsString::from("editor-saved"),
            OsString::from("ordinary-file.txt"),
        ];
        let mut output = Vec::new();
        assert_eq!(run(&command, &mut output).code, 2);

        let mut command = command.to_vec();
        command.push("wrong".into());
        assert_eq!(run(&command, &mut output).code, 2);
        command[2] = "7f".repeat(32).into();
        assert_eq!(editor_digest(&command[2]), Some([127; 32]));
        assert_eq!(run(&command, &mut output).code, 0);
    }

    /// Reading the `._` files before an extraction or its review is shown
    /// with the files read and the bytes decoded; the other phases are not.
    #[test]
    fn reading_macos_metadata_is_the_step_an_extraction_shows() {
        use arcforge_core::archive::{ExtractionPhase, ExtractionProgress, WorkPhase};
        let sample = |phase| ExtractionProgress {
            phase,
            completed_entries: 2,
            total_entries: 5,
            bytes_written: 3 * 1024 * 1024,
            total_bytes: 0,
            current_entry: Some(7),
        };
        let step = metadata_step(&sample(ExtractionPhase::ReadingMetadata)).unwrap();
        assert_eq!(
            (step.phase, step.done, step.total, step.bytes),
            (WorkPhase::Entries, 2, 5, 3 * 1024 * 1024)
        );
        assert_eq!(
            work_progress::status_line("Reading macOS metadata", "._ files", &step),
            "Reading macOS metadata… 2 of 5 ._ files, 3.0 MiB"
        );
        for phase in [
            ExtractionPhase::Checking,
            ExtractionPhase::Extracting,
            ExtractionPhase::Finalizing,
        ] {
            assert_eq!(metadata_step(&sample(phase)), None);
        }
    }

    /// `--sidecar NAME=PATH` keeps both as the platform has them: on Unix a
    /// name that is not UTF-8 is given as its bytes.
    #[test]
    fn a_sidecar_name_is_split_at_its_first_equals_sign_as_given() {
        assert_eq!(
            split_sidecar(OsStr::new("set.part2.rar=/tmp/a=b")),
            Some(("set.part2.rar".into(), PathBuf::from("/tmp/a=b")))
        );
        assert_eq!(split_sidecar(OsStr::new("=path")), None);
        assert_eq!(split_sidecar(OsStr::new("name=")), None);
        assert_eq!(split_sidecar(OsStr::new("name")), None);
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt as _;
            let (name, path) =
                split_sidecar(OsStr::from_bytes(b"set-\xff.part2.rar=moved")).unwrap();
            assert_eq!(name.as_bytes(), b"set-\xff.part2.rar");
            assert_eq!(path, PathBuf::from("moved"));
        }
    }

    /// A `--sidecar` hint gives a name a POSIX shell takes back as the
    /// same bytes: plain names as they are, others as `$'…'` (#84 review).
    #[cfg(unix)]
    #[test]
    fn a_sidecar_hint_quotes_a_name_for_the_shell() {
        use std::os::unix::ffi::OsStrExt as _;
        let argument = |bytes: &[u8]| sidecar_name_argument(OsStr::from_bytes(bytes), "shown");
        assert_eq!(argument(b"set.part2.rar"), "set.part2.rar");
        assert_eq!(argument(b"my set.part2.rar"), "$'my set.part2.rar'");
        assert_eq!(argument(b"set-\xff.rar.002"), "$'set-\\xff.rar.002'");
        assert_eq!(argument(b"it's\\a\n.r00"), "$'it\\'s\\\\a\\x0a.r00'");
        assert_eq!(
            argument("caf\u{e9}.part2.rar".as_bytes()),
            "$'caf\u{e9}.part2.rar'"
        );
    }

    #[test]
    fn a_streamed_member_replaces_its_field_and_keeps_the_sorted_order() {
        let serde_json::Value::Object(fields) = serde_json::json!({"a": 1, "entries": [], "z": 2})
        else {
            unreachable!("an object literal");
        };
        let document = Document::new(
            "list",
            WithMember {
                fields,
                key: "entries",
                value: &[3, 4],
            },
        );
        assert_eq!(
            serde_json::to_string(&document).unwrap(),
            r#"{"data":{"a":1,"entries":[3,4],"z":2},"kind":"list","schema_version":1}"#
        );
        let mut written = Vec::new();
        assert_eq!(stream_json(&document, &mut written).code, 0);
        let parsed: serde_json::Value = serde_json::from_slice(&written).unwrap();
        assert_eq!(parsed["data"]["entries"], serde_json::json!([3, 4]));
    }

    #[test]
    fn a_blocked_extraction_points_to_the_review() {
        let error = ArchiveError::OutputConflicts {
            count: 1,
            paths: vec!["target".into()],
        };
        let output = archive_error(error, false);
        assert_eq!(output.code, 4);
        assert!(output.text.contains("\"target\""), "{}", output.text);
        assert!(output.text.contains("--dry-run"), "{}", output.text);
    }

    #[test]
    fn failed_and_cancelled_extraction_reports_keep_retained_output_details() {
        for (status, error) in [
            (ExtractionStatus::Cancelled, ArchiveError::Cancelled),
            (
                ExtractionStatus::Failed,
                ArchiveError::InvalidArchive("CRC mismatch".into()),
            ),
        ] {
            let report = ExtractionReport {
                destination: "retained output".into(),
                destination_created: true,
                status,
                entries_planned: 2,
                completed_entries: vec![0],
                files_written: 1,
                links_created: 0,
                directories_created: 1,
                directories_merged: 0,
                replaced: Vec::new(),
                kept_both: Vec::new(),
                outputs: Vec::new(),
                skipped: Vec::new(),
                bytes_written: 23,
                crc32_verified: false,
                incomplete: Some(IncompleteExtractionEntry {
                    entry_id: 1,
                    path: "folder/pending.txt".into(),
                    bytes_written: 3,
                    replacing: false,
                }),
                error: Some(error),
                download_mark: DownloadMarkOutcome::NotStored,
                metadata: None,
                metadata_policy: None,
                warnings: vec!["the destination cannot store the mark".into()],
                apple_double: Vec::new(),
            };
            let expected = serde_json::to_value(&report).unwrap();
            let output = extraction_report_output("snapshot", "revision", report, true, None);
            // Without a signal, a cancelled extraction reports 130, as
            // after Ctrl+C.
            let code = if status == ExtractionStatus::Cancelled {
                130
            } else {
                4
            };
            assert_eq!(output.code, code);
            let value: serde_json::Value = serde_json::from_str(&output.text).unwrap();
            assert_eq!(value["kind"], "error");
            assert_eq!(value["data"]["exit_code"], code);
            assert_eq!(value["data"]["extraction"], expected);
            assert_eq!(value["data"]["error"], expected["error"]);
            assert_eq!(value["data"]["snapshot_id"], "snapshot");
            assert_eq!(value["data"]["extraction"]["download_mark"], "not_stored");
        }
    }

    #[test]
    fn extraction_text_names_the_file_whose_flush_failed() {
        let report = ExtractionReport {
            destination: "share/output".into(),
            destination_created: true,
            status: ExtractionStatus::Failed,
            entries_planned: 3,
            completed_entries: vec![0],
            files_written: 1,
            links_created: 0,
            directories_created: 0,
            directories_merged: 0,
            replaced: Vec::new(),
            kept_both: Vec::new(),
            outputs: Vec::new(),
            skipped: Vec::new(),
            bytes_written: 11,
            crc32_verified: false,
            incomplete: Some(IncompleteExtractionEntry {
                entry_id: 1,
                path: "b.txt".into(),
                bytes_written: 6,
                replacing: false,
            }),
            error: Some(ArchiveError::Io(
                "\"b.txt\" could not be flushed to the network volume: Disk quota exceeded".into(),
            )),
            download_mark: DownloadMarkOutcome::Absent,
            metadata: None,
            metadata_policy: None,
            warnings: Vec::new(),
            apple_double: Vec::new(),
        };
        let output = extraction_report_output("snapshot", "revision", report, false, None);
        assert_eq!(output.code, 4);
        for line in [
            "arcforge-cli: extraction failed: archive I/O failed: \"b.txt\" could not be flushed to the network volume: Disk quota exceeded\n",
            "Completed entries: 1 of 3\n",
            "Incomplete entry: 1 b.txt (6 bytes; not verified)\n",
        ] {
            assert!(output.text.contains(line), "{}", output.text);
        }
        assert!(!output.text.contains("Data verified"), "{}", output.text);
    }

    #[test]
    fn extraction_text_prints_each_warning_on_its_own_line() {
        let report = |status| ExtractionReport {
            destination: "output".into(),
            destination_created: true,
            status,
            entries_planned: 1,
            completed_entries: vec![0],
            files_written: 1,
            links_created: 0,
            directories_created: 0,
            directories_merged: 0,
            replaced: Vec::new(),
            kept_both: Vec::new(),
            outputs: Vec::new(),
            skipped: Vec::new(),
            bytes_written: 4,
            crc32_verified: true,
            incomplete: None,
            error: (status == ExtractionStatus::Failed)
                .then(|| ArchiveError::InvalidArchive("CRC mismatch".into())),
            download_mark: DownloadMarkOutcome::NotStored,
            metadata: None,
            metadata_policy: None,
            warnings: vec!["the destination cannot store the mark".into()],
            apple_double: Vec::new(),
        };
        for status in [ExtractionStatus::Completed, ExtractionStatus::Failed] {
            let output =
                extraction_report_output("snapshot", "revision", report(status), false, None);
            assert!(
                output
                    .text
                    .contains("\nWarning: the destination cannot store the mark\n"),
                "{}",
                output.text
            );
        }
    }
}
mod filename_commands;
mod integrity;
mod listing_csv;

/// `copy`: stage copies of the selected files and folders in `--to` and save.
fn copy_entries(
    snapshot: &ArchiveSnapshot,
    options: &ArchiveOptions,
    cancel: &CancellationToken,
) -> Output {
    let targets = options
        .entries
        .iter()
        .map(|id| RenameTarget::Entry(*id))
        .chain(
            options
                .folders
                .iter()
                .map(|folder| RenameTarget::Folder(folder)),
        )
        .collect::<Vec<_>>();
    let removed = BTreeSet::new();
    let no_edits = ArchiveEdits {
        removed: &removed,
        renamed: &Default::default(),
        utf8: &Default::default(),
        archive_comment: None,
        new_folders: &NewFolders::new(),
        files: &arcforge_core::archive::NO_STAGED_FILES,
    };
    let destination = options
        .destination
        .as_deref()
        .expect("validated destination");
    let plan = match plan_copy(snapshot, no_edits, &targets, destination, cancel) {
        Ok(plan) => plan,
        Err(error) => {
            return filename_commands::save_operation_error(snapshot, error, options.json);
        }
    };
    let files = StagedFiles {
        copied: plan.copied,
        ..StagedFiles::new()
    };
    let edits = ArchiveEdits {
        files: &files,
        new_folders: &plan.new_folders,
        ..no_edits
    };
    if options.dry_run {
        return rewrite_metadata_output(snapshot, edits, options, cancel);
    }
    let result = options
        .save_edits(snapshot, edits, cancel)
        .map(|saved| (saved, plan.top));
    match result {
        Ok((saved, top)) if options.json => json_output(serde_json::json!({
            "kind": "copy",
            "data": {
                "report": saved.report,
                "copies": top.iter().map(|path| &**path).collect::<Vec<_>>(),
            },
        })),
        Ok((saved, top)) => {
            let mut text = String::new();
            for path in &top {
                text.push_str(&format!("Copy: {}\n", escape_display(path)));
            }
            text.push_str(&format!(
                "Saved {} ({} copied).",
                escape_display(&saved.report.destination),
                saved.report.entries_copied,
            ));
            Output {
                code: 0,
                text: saved_text(text, &saved.report),
            }
        }
        Err(error) => filename_commands::save_operation_error(snapshot, error, options.json),
    }
}
