//! Reads PST, OST and TBB mailboxes, read-only, for the research in
//! docs/research/mailboxes.md. See README.md for the commands.

mod candidates;
mod ltp;
mod ndb;
mod store;
mod tbb;
#[cfg(test)]
mod tests;

use ndb::{Error, Ndb, Result, Source, bad};
use sha2::{Digest, Sha256};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Hashes and counts what it is given.
#[derive(Default)]
struct Digesting(Sha256, u64);

impl Write for Digesting {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.update(data);
        self.1 += data.len() as u64;
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// "ID, path, size, SHA-256" of every entry.
fn list(ndb: &mut Ndb, line: &mut dyn FnMut(&str, &str, u64, &str)) -> Result<store::Walk> {
    store::walk(ndb, &mut |mut entry| {
        let mut digest = Digesting::default();
        entry.copy(&mut digest)?;
        line(&entry.id, &entry.path, digest.1, &hex(&digest.0.finalize()));
        Ok(())
    })
}

fn run(args: &[&str]) -> Result<()> {
    let open = |file: &str| Ndb::open(Source::open(Path::new(file))?);
    let start = Instant::now();
    match *args {
        ["info", file] => {
            let mut ndb = open(file)?;
            let walk = store::walk(&mut ndb, &mut |mut entry| entry.stored_size().map(drop))?;
            println!(
                "{:?}, encoding {}, offline {}",
                ndb.layout, ndb.crypt, ndb.offline
            );
            println!(
                "{} folders, {} messages, {} entries, password {}, {} warnings",
                walk.folders,
                walk.messages,
                walk.entries,
                walk.password,
                walk.warnings.len()
            );
            println!(
                "{} reads, {} bytes, {:?}",
                ndb.source.reads,
                ndb.source.bytes,
                start.elapsed()
            );
        }
        ["list", file] => {
            let mut ndb = open(file)?;
            let walk = list(&mut ndb, &mut |id, path, size, hash| {
                println!("{id}\t{path}\t{size}\t{hash}")
            })?;
            walk.warnings.iter().for_each(|w| eprintln!("warning: {w}"));
        }
        ["extract", file, id, out] => {
            let (mut ndb, mut found) = (open(file)?, false);
            store::walk(&mut ndb, &mut |mut entry| {
                if entry.id == id {
                    entry.copy(&mut std::fs::File::create_new(out)?)?;
                    found = true;
                }
                Ok(())
            })?;
            if !found {
                return bad("no entry has this ID");
            }
            println!(
                "{} reads, {} bytes, {:?}",
                ndb.source.reads,
                ndb.source.bytes,
                start.elapsed()
            );
        }
        ["eml", file, id, out] => {
            let nid = u32::from_str_radix(id.trim_start_matches("0x"), 16)
                .map_err(|e| Error::Bad(e.to_string()))?;
            let mut out = io::BufWriter::new(std::fs::File::create_new(out)?);
            let lost = store::rebuild(&mut open(file)?, nid, &mut out)?;
            out.flush()?;
            lost.iter().for_each(|what| println!("lost: {what}"));
        }
        ["check", file] => {
            let mut ndb = open(file)?;
            let (blocks, damage) = ndb.check()?;
            damage.iter().for_each(|what| println!("{what}"));
            println!(
                "{blocks} blocks, {} damaged, {:?}",
                damage.len(),
                start.elapsed()
            );
        }
        // Cancels `list` from another thread and reports how long it took.
        ["cancel", file, after] => {
            let mut ndb = open(file)?;
            let cancel = ndb.source.cancel.clone();
            let after = Duration::from_millis(
                after
                    .parse()
                    .map_err(|_| Error::Bad("not a number".into()))?,
            );
            let timer = std::thread::spawn(move || {
                std::thread::sleep(after);
                cancel.store(true, Ordering::Relaxed);
                Instant::now()
            });
            let result = list(&mut ndb, &mut |_, _, _, _| {});
            let stopped = Instant::now();
            let set = timer
                .join()
                .map_err(|_| Error::Bad("the timer failed".into()))?;
            let cancelled = matches!(result, Err(Error::Cancelled));
            println!(
                "cancelled {cancelled}, {:?} after the request",
                stopped.saturating_duration_since(set)
            );
        }
        ["tbb", file] => {
            let mut source = Source::open(Path::new(file))?;
            let (mails, warning) = tbb::list(&mut source)?;
            println!(
                "{} reads, {} bytes, {:?}",
                source.reads,
                source.bytes,
                start.elapsed()
            );
            for (n, mail) in mails.iter().enumerate() {
                let hash = hex(&Sha256::digest(source.read(mail.at, mail.size as usize)?));
                println!(
                    "{:04}\t{}\t{hash}\tflags {:#x}",
                    n + 1,
                    mail.size,
                    mail.flags
                );
            }
            warning.iter().for_each(|w| eprintln!("warning: {w}"));
        }
        ["tbi", index, base] => {
            let (same, count) = tbb::compare_index(
                &mut Source::open(Path::new(index))?,
                &mut Source::open(Path::new(base))?,
            )?;
            println!("{same} of {count} index records agree with the message base");
        }
        ["candidate", which, file] => {
            let ansi = open(file)?.layout == ndb::Layout::Ansi;
            let Some(result) = candidates::walk(which, ansi, file) else {
                return bad("outlook-pst or outlook-pst-ost");
            };
            let (files, [folders, messages, errors]) = result?;
            files.iter().for_each(|file| println!("{file}"));
            eprintln!(
                "{folders} folders, {messages} messages, {} values, {errors} errors, {:?}",
                files.len(),
                start.elapsed()
            );
        }
        _ => return bad("usage: see README.md"),
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(error) = run(&args.iter().map(String::as_str).collect::<Vec<_>>()) {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}
