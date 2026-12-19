# arcforge-sfx

The program at the start of a self-extracting 7z archive that
[ArcForge](https://github.com/stokaro/arcforge) creates for Windows, and the
library `arcforge-core` uses to place an archive after it and check the
result.

The program finds the archive after its own PE image, checks every entry
before it writes anything, and extracts regular files and folders into a new
folder, checking each file's size and checksum. It starts nothing it
extracts and changes no setting. The logic is portable and tested on every
host; ArcForge ships the program only for Windows.

## License

MIT, in [LICENSE](LICENSE). The program includes code under other licenses;
[LICENSES.txt](LICENSES.txt), which `arcforge-sfx --licenses` prints, gives
them in full.
