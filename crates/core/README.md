# arcforge-core

The archive engine of [ArcForge](https://github.com/stokaro/arcforge). The
desktop application and `afc`, the command line in
[arcforge-cli](https://crates.io/crates/arcforge-cli), both run on it. It has
no user interface dependency and works without a display server.

It detects, lists, tests, extracts, creates and edits archives: ZIP and
ZIP64, 7z, RAR 1.3 to 7, TAR (plain or compressed), WIM, CAB, AR, CPIO, XAR,
installer packages, and single files compressed with gzip, bzip2, XZ, LZMA,
Zstandard, LZ4, Brotli, lzip and others.
[Format support](https://github.com/stokaro/arcforge/blob/main/docs/formats.md)
says what each format can do and how it is tested.

Extraction streams to disk and checks each file's checksum. An edit writes
a new archive and checks it before it replaces anything, so a failed or
canceled edit leaves the source as it was.

The feature `password-store` keeps archive passwords in the credential store
of the system: the login keychain, Credential Manager or, on Linux, a Secret
Service, for which it brings a D-Bus client. It is off by default.

The API serves ArcForge's own programs and may change in any 0.x release.

## License

MIT, in [LICENSE](LICENSE). Code adapted from other projects keeps its
notices, listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
Dependencies keep their own licenses.
