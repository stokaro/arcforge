//! Print every file and fork of an old archive with its size and SHA-256.
//!
//!     legacy-archives list READER FILE [PASSWORD]
//!     legacy-archives export FILE DIRECTORY
//!
//! `export` writes the one file of a Mac envelope and its `._name` sidecar.

mod envelope;
mod readers;
mod sink;
#[cfg(test)]
mod tests;

use std::{env, error::Error, fs, path::Path};

use sink::Control;

/// More than any fixture holds.
const LIMIT: u64 = 64 << 20;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let control = Control::new(LIMIT);
    match words[..] {
        ["list", reader, file] => list(reader, file, None, &control),
        ["list", reader, file, password] => list(reader, file, Some(password), &control),
        ["export", file, directory] => {
            let found = envelope::read(&fs::read(file)?, &control)?.ok_or("no Mac envelope")?;
            let name = found
                .name
                .clone()
                .ok_or("an AppleDouble header names no file")?;
            let directory = Path::new(directory);
            if let Some(sidecar) = envelope::apple_double(&found) {
                fs::write(directory.join(format!("._{name}")), sidecar)?;
            }
            Ok(fs::write(
                directory.join(name),
                found.data.unwrap_or_default(),
            )?)
        }
        _ => Err("usage: list READER FILE [PASSWORD] | export FILE DIRECTORY".into()),
    }
}

fn list(
    reader: &str,
    file: &str,
    password: Option<&str>,
    control: &Control,
) -> Result<(), Box<dyn Error>> {
    for line in readers::list(reader, Path::new(file), password, control)? {
        println!("{line}");
    }
    Ok(())
}
