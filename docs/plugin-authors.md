# Writing an archive plugin

Status: draft for protocol version 1. ArcForge does not load plugins yet. The
[plugin research](research/plugins.md) has the reasons and the full rules, and
[`research/plugins`](../research/plugins/README.md) a working example with a
program that checks a provider.

A plugin ("provider") is a program that reads one archive and tells ArcForge
what is in it. It can be written in any language. ArcForge starts it once for
each archive and talks to it over standard input and output. The program does
not get a path, a password or a place to extract to. It asks for the
archive's bytes and answers with entries and their data.

Ask first whether the format should be read by ArcForge itself. A plugin is
for formats that are rare or that you cannot contribute.

## The manifest

`provider.json` lies beside the program. Members that ArcForge does not know
are an error.

```json
{"schema": "arcforge.provider-manifest", "version": 1,
 "id": "org.example.toy", "provider_version": "1.0.0",
 "name": "Toy archives", "license": "MIT",
 "protocol": {"min": 1, "max": 1},
 "formats": [{"id": "org.example.toy.archive", "name": "Toy archive",
   "extensions": ["toy"],
   "signatures": [{"offset": 0, "hex": "4146544f59310d0a"}],
   "operations": ["list", "read"]}],
 "programs": [{"os": "linux", "arch": "x86_64", "path": "toy-provider",
   "sha256": "<64 hexadecimal digits>"}]}
```

Use a domain you control, reversed, for the IDs. `path` is a plain file name
in the same folder. Add one program for each system (`linux`, `macos`,
`windows`) and architecture (`x86_64`, `aarch64`, `x86`). A signature lies in
the first 512 bytes.

## A session

Write `AFPROV1\n` first and flush after every frame. `>` is ArcForge and `<`
is the provider:

```text
> hello        {"type":"hello","protocol":{"min":1,"max":1},"host":"arcforge 1.0"}
< hello        {"type":"hello","protocol":1,
                "provider":{"id":"org.example.toy","version":"1.0.0"},
                "backend":{"kind":"native"},
                "formats":[{"id":"org.example.toy.archive","operations":["list","read"]}]}
> open         {"type":"open","format":"org.example.toy.archive","length":33,"extension":"toy"}
< source_read  {"type":"source_read","read":0,"offset":0,"length":8}
> data         stream 0, offset 0, 8 bytes
< entries      {"type":"entries","entries":[{"id":0,"kind":"file",
                "name":{"encoding":"utf16le","hex":"6100"},"bytes":3,"crc32":2053932785}]}
< opened       {"type":"opened","entries":1}
> read         {"type":"read","entries":[0]}
< entry_begin  {"type":"entry_begin","entry":0}
< data         stream 0, offset 0, 3 bytes
< entry_end    {"type":"entry_end","entry":0,"bytes":3}
< done         {"type":"done"}
> close        {"type":"close"}
```

The [frame layout and the order of messages](research/plugins.md#the-portable-protocol-version-1)
are in the report. What goes wrong most often:

- Print nothing to standard output except frames. Use standard error for
  messages. ArcForge shows its last 16 KiB when something fails.
- Give a name exactly as the archive has it. Do not repair it, do not remove
  `..`, do not merge entries with the same name. ArcForge decides where a
  file goes.
- Leave out what the archive does not say. A size or checksum of 0 is a
  statement.
- If one entry is damaged, put the error into its `entry_end` and go on.
- Pass on the checksum from the archive. ArcForge computes its own from the
  data. Without one the entry is shown as unverified.
- Look for `cancel` at least between two blocks of data. Answer with
  `failed` and the class `cancelled`. After one second the process is ended.
- Keep reading standard input while you work, or a `cancel` is not seen.
- Do not start other programs and do not write files. A sandbox may refuse
  both.

## The conformance fixture

A fixture has small archives and the answers that must come back. This one is
[`minimal.json`](../research/plugins/fixtures/minimal.json): two entries with
the same name, and the same archive without its last byte.

```json
{"schema": "arcforge.provider-fixture", "version": 1,
 "format": "org.example.toy.archive", "extension": "toy",
 "cases": [
  {"name": "two entries with one name",
   "archive_hex": "4146544f59310d0a4601006100c563925d03000000f1866c7a3a3b304601006100c563925d03000000668aca1121223a5a02000000",
   "entries": [
    {"kind": "file", "name": {"encoding": "utf16le", "hex": "6100"}, "bytes": 3, "state": "verified",
     "sha256": "7692c3ad3540bb803c020b3aee66cd8887123234ea0c6e7143c0add73ff431ed"},
    {"kind": "file", "name": {"encoding": "utf16le", "hex": "6100"}, "bytes": 3, "state": "verified",
     "sha256": "3fc4ccfe745870e2c0d99f71f30ff0656c8dedd41cc1d7d3d376b0dbe685e2f3"}],
   "error": null},
  {"name": "cut",
   "archive_hex": "4146544f59310d0a4601006100c563925d03000000f1866c7a3a3b304601006100c563925d03000000668aca1121223a5a020000",
   "entries": null, "error": "invalid_archive"}
]}
```

`state` is `verified`, `unverified` or the class of the entry's error. A
fixture for a real format should have at least: a name that is not ASCII, two
equal names, a name with `..`, an empty file, a folder, one damaged entry
between good ones, a cut file and a file of another format.

```sh
cargo run --bin plugin-probe -- conformance provider.json minimal.json
```

The exit code is 0 if all cases pass, 1 if one does not and 2 if the provider
could not be started.

## A diagnostic example

A failed case shows what the provider said. Here the fixture expects the
class `unsupported` for a cut archive:

```json
{"case": "cut inside a record",
 "found": {"class": "invalid_archive", "code": null,
           "message": "the archive ends at byte 227 and more is needed"},
 "passed": false}
```

A good message names the place and the reason, and the class is the one a
user can act on: `invalid_archive` for a damaged file, `unsupported` for a
valid one with a feature you lack, `io` when a read of the source failed. Put
the number of your backend into `code`, such as `wcx:12`.

If the provider never gets that far, the reason comes from ArcForge:

| Message | Cause |
| --- | --- |
| `... changed since it was installed` | The program does not match the SHA-256 in the manifest |
| `it speaks protocol versions 2 to 2, and this host 1 to 1` | No common version |
| `its output ended 8 bytes before the end of a frame` | It ended, or never wrote the preamble |
| `the data's CRC-32 is 277efd9f and the listing says dd9c15e6` | Wrong data, or the checksum of something else |

## WCX modules

An existing WCX module needs no manifest and no change. It works on Windows
only, in a worker of ArcForge, with the limits of that interface. Export the
functions with `W` (`OpenArchiveW`, `ReadHeaderExW`, `ProcessFileW`), write
the file in `ProcessFileW` and not in `CloseArchive`, call the progress
callback often and stop when it returns 0. The module has no rights to the
user's files, no network capability, and cannot start programs.

Do not write a new WCX module for ArcForge. A provider works on every system.
