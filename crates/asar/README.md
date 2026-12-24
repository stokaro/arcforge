# arcforge-asar

Reads, changes and creates ASAR archives, the format in which Electron apps
keep their files (`app.asar`).

An ASAR archive is a list of files in JSON and then their data, not
compressed. The crate opens an archive by reading only the list. It reads
single files as streams and compares their SHA-256, and it writes a changed
archive that keeps everything it was not asked to change. It works on any
`Read + Seek`, opens no files itself and never has the whole archive in memory.
It has no unsafe code, and its dependencies are serde, serde_json and sha2.

It was written for [ArcForge](https://github.com/stokaro/arcforge), an archive
manager, and knows nothing about it.

## Read

```rust
use std::io::Read;
use arcforge_asar::{Archive, Kind};

fn print(path: &str) -> Result<(), Box<dyn std::error::Error>> {
    let mut file = std::fs::File::open(path)?;
    let archive = Archive::open(&mut file)?;
    for (index, entry) in archive.entries().iter().enumerate() {
        if let Kind::File(facts) = entry.kind() {
            println!("{:10} {}", facts.size, archive.path(index).unwrap());
        }
    }
    if let Some(index) = archive.find("package.json") {
        let mut text = String::new();
        archive.read(index, &mut file)?.read_to_string(&mut text)?;
        println!("{text}");
    }
    Ok(())
}
```

A file with a wrong SHA-256 gives an error, and its last part is not given out
before that. Each later read of it gives the same error. A file can also lie
beside the archive, in the folder `app.asar.unpacked`. The list says so
(`Data::Unpacked`), and the program opens such a file itself and gives it to
`Archive::read_unpacked`. The example `examples/asar.rs` lists an archive or
prints one of its files.

## Change

```rust
use std::io::{Cursor, Write};
use arcforge_asar::{Archive, Changes};

fn change(old: &[u8]) -> Result<Vec<u8>, arcforge_asar::Error> {
    let mut old = Cursor::new(old);
    let archive = Archive::open(&mut old)?;

    let mut changes = Changes::new();
    if let Some(index) = archive.find("main.js") {
        changes.rename(index, "lib/start.js");
    }
    changes.add_file("notes.txt", 5, false, "hello");

    let mut new = Cursor::new(Vec::new());
    let written = archive
        .plan(changes, &mut old)?
        .write(&mut new, |text, output| output.write_all(text.as_bytes()))?;
    written.verify(&Archive::open(&mut new)?, &mut new)?;
    Ok(new.into_inner())
}
```

The function that `write` gets is called once for each new file and is given
what `add_file` or `replace` was given for it, so that can be an open file too.
`plan` checks everything and writes nothing. It refuses changes that do not fit
each other, such as a new path for an entry that is removed. `verify` compares
the new archive with the plan and reads all files in it. The order of the list,
fields that the crate does not know and data that several files share stay as
they are. So do the entries that old archives have below a link, with their
data. For a new archive start with `Archive::empty()`. `plan_with_progress`,
`write_with_progress` and `verify_with_progress` take a callback that can show
the progress and stop the work.

An index is the place of an entry in the archive that it came from. It means
nothing in another archive, also not in the changed one.

An app can be built so that Electron compares the list of its archive with a
checksum in the app. `header_sha256` gives that checksum for the old and the new
archive. The crate does not change the app.

## What it accepts

`@electron/asar` writes all lists in one way, and other programs do not. The
crate also reads:

- a list with no padding after it, or with more than usual;
- a size as text (`"3"`) or as `3.0`, and an offset as a number;
- `null` for `unpacked` and `executable`, which is the same as nothing;
- an empty file without an offset.

With one of these the archive opens, and its other files can be read. It cannot
be changed, and `Archive::read_only` says why:

- An entry with no size, or with a size or place that is no whole number. Only
  this entry is damaged.
- A file whose data goes on past the end of the archive.
- An entry like these below a link. Electron does not use what is there, and the
  crate gives only the number of these entries.
- A name twice in one folder. Programs use the last one, and the crate gives
  that one and the number of the others.
- A name or another text that is not Unicode, for example with half of a
  surrogate pair. `Entry::name` has a replacement character there, and
  `Entry::raw_name` has the bytes.
- An empty name, or one with a slash or a zero byte.

A list that is no JSON, or that has something else in the place of a number, a
text or a folder, is an error for the whole archive.

## Limits

- `Limits` bounds the length of the list (128 MiB unless you say otherwise) and
  the number of entries (1,000,000).
- A path can have 4,095 bytes, and folders can be 61 deep.
- The length of the list has 32 bits in the format.
- Electron does not find a file of 2 GiB or more, because it reads the size as a
  signed number of 32 bits. `ELECTRON_MAX_SIZE` is the largest size that it
  finds. The crate reads and writes larger files. `@electron/asar` adds files up
  to 4 GiB less one byte.

When it changes or creates an archive, version 0.1.0 does not:

- make links;
- add files that lie beside the archive in the `.unpacked` folder, or change
  those that are there;
- put the files in an order of your own. New ones come last.

## How it was checked

- The tests read archives of `@electron/asar` 4.3.4 and `asar` 3.2.0 and 3.0.3,
  and compare each file with what `@electron/asar` 4.3.4 reads from them. An
  archive of theirs is byte for byte the same after an empty change.
- ArcForge's command line, which uses this crate, extracted 13 archives of
  installed apps with 62,045 files. `@electron/asar` 4.3.4 extracted the same.
  So it did after a file was removed, one renamed, one replaced and a folder
  added in each of them.
- The fuzz target in the repository opens any bytes, reads all files, changes the
  archive and compares what was kept. It ran 36 million times and found nothing.
- What Electron accepts comes from its source and that of Chromium in December
  2026. Older versions were not looked at.

No code of `@electron/asar` or Electron is in the crate.

## License

MIT
