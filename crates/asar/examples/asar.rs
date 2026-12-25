//! Lists an archive, or prints one of its files.
//!
//!     cargo run --example asar -- app.asar
//!     cargo run --example asar -- app.asar package.json

use std::error::Error;
use std::fs::File;
use std::io;

use arcforge_asar::{Archive, Data, Kind};

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let name = arguments.next().ok_or("give the path of an archive")?;
    let mut source = File::open(&name)?;
    let archive = Archive::open(&mut source)?;

    if let Some(path) = arguments.next() {
        let index = archive.find(&path).ok_or("the archive has no such file")?;
        if archive.data(index) == Some(Data::Unpacked) {
            return Err(format!("the file is in the folder {name}.unpacked").into());
        }
        io::copy(&mut archive.read(index, &mut source)?, &mut io::stdout())?;
        return Ok(());
    }

    for (index, entry) in archive.entries().iter().enumerate() {
        let path = archive.path(index).unwrap_or_default();
        match entry.kind() {
            Kind::File(file) => println!("{:>12} {path:?}", file.size),
            Kind::Link(link) => println!("{:>12} {path:?} -> {:?}", "link", link.target),
            _ => println!("{:>12} {path:?}", "folder"),
        }
    }
    let sha256: String = archive
        .header_sha256()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    println!("SHA-256 of the list: {sha256}");
    Ok(())
}
