//! game-archives list FILE            print every entry
//! game-archives hash FILE            decode every entry, print its SHA-256
//! game-archives extract FILE N OUT   write entry N to a new file OUT

use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::AtomicBool;

use arcforge_game_archives_research::{Archive, Body, Limits, Result};
use sha2::{Digest, Sha256};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["list", file] => show(file, false),
        ["hash", file] => show(file, true),
        ["extract", file, index, out] => extract(file, index, out),
        _ => {
            eprintln!("usage: game-archives list FILE | hash FILE | extract FILE N OUT");
            std::process::exit(2);
        }
    };
    if let Err(error) = done {
        eprintln!("{}: {error}", args[1]);
        std::process::exit(1);
    }
}

fn show(file: &str, decode: bool) -> Result<()> {
    let archive = Archive::open(Path::new(file), Limits::default())?;
    println!("{}: {} entries", archive.format, archive.entries.len());
    archive
        .notes
        .iter()
        .for_each(|note| println!("note: {note}"));
    for (index, entry) in archive.entries.iter().enumerate() {
        let name = entry.name.as_deref().unwrap_or("(name unknown)");
        let size = entry.size.map_or("?".into(), |n| n.to_string());
        let state = match &entry.body {
            Body::KeyNeeded(why) | Body::Refused(why) => (*why).to_owned(),
            _ if decode => {
                let mut sum = Hasher(Sha256::new());
                match archive.extract(index, &mut sum, &AtomicBool::new(false)) {
                    Ok(_) => sum
                        .0
                        .finalize()
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect(),
                    Err(error) => error.to_string(),
                }
            }
            _ => String::new(),
        };
        println!("{index:5} {size:>10} {name:?} {state}");
    }
    Ok(())
}

struct Hasher(Sha256);

impl Write for Hasher {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.update(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn extract(file: &str, index: &str, out: &str) -> Result<()> {
    let archive = Archive::open(Path::new(file), Limits::default())?;
    let index = index
        .parse()
        .ok()
        .filter(|i| *i < archive.entries.len())
        .expect("N is an entry number");
    let mut output = File::create_new(out)?;
    let size = archive.extract(index, &mut output, &AtomicBool::new(false))?;
    println!("{size} bytes");
    Ok(())
}
