# Research: archive plugins and the Windows module interfaces

Status: research finished 2026-12-18
([#114](https://github.com/stokaro/arcforge/issues/114)). Nothing here ships.
`helper-formats` stays planned in [format support](../formats.md).
Prototype: [`research/plugins`](../../research/plugins/README.md).
For authors: [plugin author guide](../plugin-authors.md).

## Decision

1. ArcForge gets one portable provider protocol. A provider is a program of
   its own that talks to the host over two pipes. It never gets a path, a
   password or a destination. The host serves the archive's bytes, checks
   every answer and places the files. The same protocol runs on macOS, Linux
   and Windows.
2. WCX modules are supported on Windows only, through a worker that loads one
   module and translates it to this protocol. The module interface is a
   compatibility layer with its own version. A DLL is never offered as a
   plugin for other systems, and the portable protocol has no DLL form.
3. On Windows a module, and a provider as well, runs only in an AppContainer
   inside a job object. If that cannot be set up, it does not run. There is no
   fallback to the user's own rights.
4. Observer modules are not supported for now. The interface would fit the
   same worker, but its only published declaration is under the LGPL.
5. A common format gets a native reader. Plugins are for the rare ones.

Two contracts follow, with separate version numbers:

| | Portable provider protocol | Windows module interface |
| --- | --- | --- |
| Version | Protocol 1 | `wcx` 2.21 |
| Where | Any system | Windows, one worker per architecture |
| Unit | A program and its manifest | A `.wcx` or `.wcx64` library |
| Who describes it | Its author, in the manifest | ArcForge, in a record made when the user adds it |
| Names | Raw bytes, UTF-8 or UTF-16, marked | UTF-16 from the `W` functions |
| Source | Asked from the host in pieces | A private copy on disk |

```mermaid
flowchart LR
  A[Archive] --> H[ArcForge host]
  H -- "bytes it asks for" --> W[Worker process]
  W -- "entries, data by entry ID" --> H
  W --- M[WCX module, Windows only]
  H --> C[Limits, CRC, placement]
  C --> D[Destination]
```

## The portable protocol, version 1

**Frames.** Each direction starts with the 8 bytes `AFPROV1\n`. Then come
frames: a length (u32, little endian, counts the kind and the body), a kind
(1 byte) and a body. Kind 1 is one JSON object of at most 256 KiB. Kind 2 is
data: a stream number (u64), an offset (u64) and 1 to 256 KiB of bytes.
Standard error is free text. The host keeps its last 16 KiB as diagnostics
and never parses it.

**Order of a session.** One process serves one source, once.

| Step | Host sends | Worker answers |
| --- | --- | --- |
| Negotiate | `hello {protocol{min,max}, host}` | `hello {protocol, provider{id,version}, backend, formats, requires}` |
| Open | `open {format, length, extension}` | `entries` (any number), then `opened {entries, warnings}` |
| Read | `read {entries}` with rising IDs | For each: `entry_begin`, data, `entry_end {entry, bytes, error}`; then `done` |
| Source | Data with the read's number as stream, or `source_error` | `source_read {read, offset, length}`, at any time in open or read |
| Progress | | `progress {done, total}` |
| Stop | `cancel` or `close` | `failed {error}` with class `cancelled`, or the end of the process |

**Versions.** The host offers a range and the worker picks one number. A number
outside the range ends the session. A reader ignores members it does not know,
so a version can gain optional members. A message type it does not know is an
error, so new messages need a new version or a feature. A worker lists in
`requires` the features without which its answers would be wrong. A host that
does not know one of them refuses the worker. The preamble changes only if the
frames do. All of this happens before `open`, so a worker that does not fit
never sees the archive and never shows an entry. The host also compares the
`hello` with what was installed: the ID, the version, the kind of backend and
the machine. The worker may offer less than its manifest, never more.

**Entries.** An entry has an ID, a kind, a name and optional size, packed
size, CRC-32 and time. IDs are the numbers 0, 1, 2 in listing order, and an
ID is the only way to select an entry. Two entries with the same name stay
two entries. A name is `{encoding, hex}` with the encoding `bytes`, `utf8` or
`utf16le`. Unpaired surrogates and invalid bytes survive. A missing value is
absent, never 0. The host shows a listing only when it is complete and its
count matches.

**Data.** The offset in a data frame must equal the number of bytes already
received for that entry. The host counts the bytes and computes the CRC-32
itself. If the listing has a checksum, the entry is verified or failed. If it
has none, the entry is marked unverified.

**Errors.** An error has a class, an optional code of the backend (`wcx:12`,
`windows:193`) and a message. The classes are `invalid_archive`,
`checksum_mismatch`, `unsupported`, `password_required`, `io`, `cancelled`,
`incompatible`, `internal` and `other`. The core's `ArchiveError` has the same
kinds except `checksum_mismatch` and the last three, which need a mapping. An
error in `entry_end` concerns that entry only. The next ones can succeed.

What the host finds out itself is separate and never attributed to the
archive: not started, incompatible, broke the protocol, ended (with status),
limit exceeded, canceled (with or without force). In the core the first four
become `ProviderUnavailable`, which is exit code 13 in the CLI, and the last
two `LimitExceeded` and `Cancelled`.

**Cancel and limits.** After `cancel` the worker has 1 second. Then the host
ends its whole process group or job. Either way the session is over. User
work has no time limit by default, because the user can stop it. Background
work such as detection should set one. The host limits entries, name length,
listing size, bytes read from the source, bytes per entry and in total, and
bytes written by the process. These are the budgets of the core, not numbers
the provider can choose.

**Secrets.** Version 1 carries no password. A provider can only say
`password_required`. The environment is cleared. Passwords need a feature of
their own, with a decision on which providers may ask.

**What it does not cover.** Writing archives, volumes, links with targets and
comments are not in version 1. They need features or version 2.

### Identity, selection and trust

These rules are a design. The prototype implements the manifest, its checks
and the comparison with the worker's `hello`.

- A provider has a reverse-domain ID such as `org.example.toy`, and so has
  each format. ArcForge's own IDs have no dot, so the two never collide.
- The [manifest](../plugin-authors.md#the-manifest) names the provider, its
  license, protocol range, formats and one program for each system and
  architecture, with a SHA-256. An unknown member is an error, because a
  misspelled restriction must not be ignored.
- A WCX module cannot say who it is, which version it has or which files it
  reads. The user adds it, names the extensions, and ArcForge writes the
  record: interface and version, machine, file name, SHA-256.
- The user adds a provider by choosing its folder or file. ArcForge shows the
  name, ID, license, digest and what it can reach on this system, and copies
  it into its own folder. It does not search `PATH`, the current folder or
  the archive's folder.
- Trust belongs to one digest. A changed file does not start. An update is a
  new version beside the old one, and asks again. ArcForge does not download
  providers or updates.
- ArcForge's own reader wins over a plugin for the same format. If two
  plugins claim a file, the user chooses, and the choice is kept.
- **Nothing found inside an archive is ever run, loaded or installed.** A
  provider that arrives in an archive must first be extracted and then added
  by the user, like any other file.
- The App Store editions load no outside code
  (`BuildVariant::may_load_outside_code`). They have no plugins.

### Fit with #27 and #15

The inventory and export contract of
[#27](https://github.com/stokaro/arcforge/issues/27) selects an entry by a
number within one view of the source, and gives names with their encoding in
hexadecimal. Provider entry IDs are the same kind of number (`EntryId` is
u64) and provider names the same kind of record, so the host passes them on
without conversion. The source revision stays with the host. The encodings in
#27 describe a path of this computer, and a provider's name is what the
archive holds.

Scripting ([#15](https://github.com/stokaro/arcforge/issues/15), decided in
[automation](../automation.md)) uses the commands of the CLI. It sees a
plugin's format as one more format. A script is never a provider and the
protocol is no scripting interface.

## The Windows module interface

### WCX

The facts come from the published plugin guide, not from other hosts.

| Source | Version | SHA-256 |
| --- | --- | --- |
| [`wcx_ref2.21se_chm.zip`](https://plugins.ghisler.com/plugins/wcx_ref2.21se_chm.zip) | WCX guide 2.21se, 2019-01-03 | `afdf166e2868cce1ab4179ffea5701f1120fdf004654f3a8f0ea0e57225abed7` |
| `pkplugin.chm` in it | same | `113e3b0e63c8687d5817ae5bc147bcdf19b934b801b2119ce9bf3a97a130ad1d` |
| [ghisler/WCX-SDK](https://github.com/ghisler/WCX-SDK), `src/wcxhead.h` | commit `13b5af8f4265733becf423e61bf000276dc528f8` | `387b07d2600d67b900926e19d97e37e437636863ce0c95523740a6204f675262` |

The eight pages compared are the same in both. The guide says "All Rights
Reserved" and neither source states a license. The repository therefore
contains no text or header of them, only own declarations in
[`abi.rs`](../../research/plugins/src/windows/abi.rs).

What the interface means for a host:

- Exported functions are `stdcall` without decoration. 64-bit modules have
  the extension `.wcx64`. The process and the module must have the same
  architecture, so x86 and x64 modules need two workers.
- Reading needs `OpenArchiveW`, `ReadHeaderExW`, `ProcessFileW` and
  `CloseArchive`. The older functions with names in the system code page lose
  names. Version 1 refuses a module that has only those.
- The module opens a file by name and walks it from the start. There is no
  access by index. The worker copies the source into its folder, lists once,
  and walks again for each read. It stops if the second walk shows other
  entries than the first.
- `ProcessFileW` writes to a path that the caller gives. The worker always
  gives the same private file, so the entry's name never becomes a path.
- The callbacks have no context argument. One process can serve one archive.
- A CRC of 0 means "not available". Such an entry is unverified.
- The guide contradicts itself on calling `ProcessFile` with `PK_SKIP` while
  listing. The worker calls it, as the overview says.
- A module may unpack in `CloseArchive`. The prototype reports `unsupported`
  for an entry whose file is missing after `ProcessFileW`.

### Observer

[lazyhamster/Observer](https://github.com/lazyhamster/Observer) at commit
`ddbe6b6d13a51c09d14c565e110b3e6b8b06a69a` (2023-05-03), last release
1.12.1 (2022-09-01), LGPL-3.0-or-later. `src/common/ModuleDef.h` has SHA-256
`80dbd72280d44294dbcfa9b13c591f69f6651717ac8a2c8810a0bb47f9aedca7`.

A module states a GUID, a version and the API version (6), and Observer
refuses any other number. Items are read by index, with UTF-16 names of at
most 1024 units, and extracted to a path that the caller gives.

This was read from the source. No module was built, loaded or downloaded.
The structures are published only in an LGPL header, so own declarations need
a decision first. The modules also have dependencies: the readme names the
Visual C++ 2019 runtime, .NET 4 and Windows Installer 4, and Poppler is GPL.

## Threats and boundaries

A process of the same user is not a sandbox. It can read and change whatever
the user can. The prototype ran the same module both ways to show the
difference:

| The module tries to | Job object, user's rights | AppContainer in the same job |
| --- | --- | --- |
| Read a file of the user | Works | Error 5 |
| List or write the user's folder | Works | Error 5 |
| Write beside the module | Works | Error 5 |
| Open the host's process | Works | Error 5 |
| Connect to a port on this computer | Works | Error 10013 |
| Start a program | Error 367 | Error 367 |
| Read `win.ini` | Works | Works |
| Write into its work folder | Works | Works |

The AppContainer has no capabilities. Its rights come from access entries on
three folders made for the session: program and module (read) and work
(write). The job object ends all processes when the host closes it, allows
one process, limits memory if asked, and closes off the clipboard, other
windows and system settings (set, but not tried).

| Threat | What happens | Observed on Windows (x64 / x86 worker) |
| --- | --- | --- |
| Crash | The host reports "ended" with the status. No entry of a cut listing is shown | `0xC0000005` after 45 / 47 ms |
| The module ends the process with status 0 | Same. Status 0 is no success without `done` | Reported as ended |
| Hang | Ends at the time limit or at the user's cancel | Limit 1 s: 1030 / 1029 ms. Cancel: 1025 / 1036 ms after it, forced |
| Cancel, cooperative | The progress callback tells the module to stop | 57 / 47 ms after it, not forced |
| Child processes | Refused in an AppContainer. If allowed, they are in the job and end with it | Error 367. The allowed child was gone after the cancel |
| Output flood to disk | The host polls the job's write counter every 20 ms | Limit 64 MiB: stopped after 79 / 102 MiB |
| Flood of printed text | Goes to the diagnostics, 16 KiB are kept, the protocol is untouched | 8 MiB printed, the entry was verified |
| Listing without end | Limit on entries | Stopped at 10,000 |
| Memory | Limit of the job | `wcx:11` at 256 MiB |
| Wrong data reported as success | The host's own CRC-32 | `checksum_mismatch` |
| Wrong architecture | The PE header is read before anything starts. `LoadLibrary` fails as well | Refused; error 193 |
| Changed module | SHA-256 before every start. The checked bytes are the ones copied into the session | Refused |
| Library that is no module | Refused in the `hello` | Refused |
| Names that leave the folder, duplicates | Names are data. The host keys by ID and its placement rules decide | Raw names unchanged, both duplicates readable |

After these cases the module still gave correct answers in new sessions, and
no session folder or AppContainer profile was left.

The module cannot get around the host's rules either. The worker has no
destination, so it cannot place a file. It gets only an extension of the
archive's name. The host refuses reads outside the source, counts the budgets
and sends no secret.

What is **not** contained or not known:

- The worker and its module are one unit. A hostile module can write protocol
  messages itself, so the host checks them all. It can still lie about names,
  sizes and, where there is no checksum, data.
- An AppContainer can read what Windows lets all app packages read: most of
  the Windows folder and of the installed programs. The registry, COM, WMI
  and the Task Scheduler were not tried, and neither was a connection to
  another computer.
- The write limit is a poll and runs over. Writes through a mapped file are
  probably not in that counter, so the product also needs a check of free
  space.
- CPU time is not limited before a cancel.
- A module may open its own window, to ask for a password. This was not tried.
- A temporary folder isolates nothing.
- On macOS and Linux the prototype has a process group, a cleared environment
  and the protocol's checks. That stops hangs and crashes. It is **not** a
  sandbox: a provider has all rights of the user there, and a child that
  makes its own process group escapes the kill.
- There the program is checked and then started from its path, so it can
  change in between. The product must start its private copy.

Loading on macOS and Linux should stay off until a sandbox for it is built
and proven. The protocol does not change with it.

### Windows details that cost time

- `CREATE_NO_WINDOW` starts `conhost.exe`. With a limit of one process the
  worker then ends with `0xC0000142`. `DETACHED_PROCESS` works.
- An AppContainer SID only derived from a name fails with error 2. The profile
  must be registered, and deleted after the session. A killed host leaves one
  behind, so the product must clean up at start.
- The environment block must contain `LOCALAPPDATA`, or the start fails with
  error 203.
- The child process restriction is documented as effective only in a sandbox.
- The job list and child process policy attributes are documented from
  Windows 10 and Server 2016 on.

## Evidence

All of it ran on 2026-12-18 from commit `3acfce6a8`.

| Where | What | Result |
| --- | --- | --- |
| Windows Server Core 2022 (10.0.20348.5499), Hyper-V container, as `ContainerAdministrator` | 11 protocol and 3 manifest tests, x64 and x86 (WOW64) | Passed |
| Same, x64 host | 26 scenarios with the x64 worker and 26 with the x86 worker | Passed |
| Same, x64 and x86 | The native provider against the fixture, in an AppContainer | Passed |
| macOS, arm64 | 11 protocol, 3 manifest and 5 process tests | Passed |
| Linux arm64, Debian 12 container | Same 19 tests | Passed |
| macOS, arm64 | 11 checks of the host removed one at a time | Each made a test fail |

The observed values, the image digest and the digests of worker and module are
in [`windows-x64.json`](../../research/plugins/results/windows-x64.json) and
[`windows-x86.json`](../../research/plugins/results/windows-x86.json). The
programs were built on macOS with `cargo xwin` and the pinned Rust 1.100.1.

In a Linux x86_64 container with AppArmor, 3 of the 5 process tests failed:
even a plain `kill` of an own child was refused there. That run is not
counted. The product must report a worker that it cannot end.

Not run:

- Windows on Arm, Windows 10 and 11, and a user without administrator rights.
- Any module of a third party. None was downloaded. How many of the existing
  modules have the `W` functions, or work in an AppContainer, is unknown.
- The Windows interface on macOS and Linux. It does not exist there.
- Large archives. The module path writes the source and each entry to disk
  once more than a native reader.

## Follow-up tasks for #6

1. Public protocol: host side in the core as an `ArchiveProvider`, with the
   manifest, the error mapping, and a CLI command that lists providers.
2. Worker host on Windows: AppContainer and job in `crates/platform-windows`,
   cleanup of old profiles, free space check, and a test as an ordinary user
   on Windows 10 and 11.
3. Worker sandbox on macOS and Linux. Loading stays off there until it is
   proven. Start the private copy of the program.
4. WCX compatibility: test real modules the owner approves, then decide on
   code page functions, unpacking at close, volumes, passwords, module
   windows and Windows on Arm.
5. Observer: decide whether own declarations of the LGPL interface are
   acceptable. Without that, no work.
6. Provider management: add, show, trust, update and remove, in the CLI and
   with native dialogs.
7. Native readers: choose formats by demand, each as its own task. A plugin
   does not close such a task.

Scripting stays a separate consumer of the shared commands (#15) and needs no
task here.
