# ASAR test archives

`make_fixtures.mjs` makes the files of `tests/fixtures/asar`
([#1039](https://github.com/stokaro/arcforge/issues/1039)). It is not part of the
ArcForge workspace and no product code uses it.

It needs Node.js 20 or later and three versions of the asar program, which has
the MIT license:

```sh
mkdir modules && cd modules
npm install @electron/asar@4.3.4 asar-3.2@npm:asar@3.2.0 asar-3.0@npm:asar@3.0.3
cd ..
node make_fixtures.mjs modules NEW_FOLDER
```

The packed files are made in the script. `manifest.txt` has the size and the
SHA-256 of each file that `@electron/asar` 4.3.4 extracted, with the folders and
the links that it listed.
