# arcforge-cli

`afc`, the command line of [ArcForge](https://github.com/stokaro/arcforge):
create, list, test, extract, convert and edit archives. It needs no display
server.

```sh
cargo install arcforge-cli
```

installs `afc`. Add `--no-default-features` to leave out the credential store
of the system, where presets can keep a password. On Linux that build has no
D-Bus client.

```sh
afc create photos.zip photos/
afc list photos.zip
afc test photos.zip
afc extract photos.zip -o restored
afc convert photos.zip --output photos.7z
afc help extract
```

Every command can print JSON for other programs (`--json`), and
`afc commands --json` describes them all. `afc` reads ZIP and ZIP64, 7z,
RAR 1.3 to 7, TAR, WIM, CAB and other formats, and writes ZIP, 7z, RAR,
TAR and single compressed files.
[Format support](https://github.com/stokaro/arcforge/blob/main/docs/formats.md)
lists what each format can do.

On Linux, `afc mount photos.zip` prints the path to a private, read-only
folder. Keep the command running while you browse it. This requires FUSE 3,
a working `/dev/fuse` and your session's private `XDG_RUNTIME_DIR`. See
[`afc mount`](https://github.com/stokaro/arcforge/blob/main/docs/automation.md#read-an-archive-as-a-folder-on-linux)
for limits and how to unmount.

## License

MIT, in [LICENSE](LICENSE). Dependencies keep their own licenses.
