//! Probe for opening an archive as a folder in Windows Explorer (#880).
//!
//! `fixtures DIR`            write the test archives
//! `index ARCHIVE`           open an archive and build the folder tree
//! `cfapi ARCHIVE ROOT ...`  serve the archive as a Cloud Files sync root
//! `projfs ARCHIVE ROOT ...` serve the archive as a ProjFS projection
//! `list DIR`                time a folder listing
//! `read FILE`               time reading a file
//! `try-write DIR FILE`      try to change a projected folder
//! `unregister ROOT [--id ID]` remove a sync root a killed provider left
//!
//! `decode ARCHIVE PATH`     time decoding one file without a file system
//!
//! Every command prints JSON.

#![cfg_attr(not(windows), allow(dead_code))]

mod fixtures;
mod log;
mod source;
mod tree;

#[cfg(windows)]
mod cfapi;
#[cfg(windows)]
mod projfs;
#[cfg(windows)]
mod win;

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::source::ms;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = run(&args);
    match result {
        Ok(value) => {
            if !value.is_null() {
                println!("{value}");
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("{}", json!({"error": error}));
            ExitCode::from(1)
        }
    }
}

fn flag(args: &[String], name: &str) -> bool {
    args.iter().any(|arg| arg == name)
}

fn option(args: &[String], name: &str) -> Option<PathBuf> {
    args.windows(2)
        .find(|pair| pair[0] == name)
        .map(|pair| PathBuf::from(&pair[1]))
}

fn positional(args: &[String], index: usize) -> Result<PathBuf, String> {
    args.get(index)
        .filter(|arg| !arg.starts_with("--"))
        .map(PathBuf::from)
        .ok_or_else(|| "missing argument; see the comment at the top of main.rs".into())
}

fn run(args: &[String]) -> Result<Value, String> {
    let command = args.first().map(String::as_str).unwrap_or("");
    match command {
        "fixtures" => {
            let dir = positional(args, 1).unwrap_or_else(|_| fixtures::default_dir());
            let flat = option(args, "--flat")
                .and_then(|value| value.to_string_lossy().parse().ok())
                .unwrap_or(fixtures::FLAT_FILES);
            fixtures::write_all(&dir, flat).map_err(|error| error.to_string())
        }
        "index" => {
            let archive = positional(args, 1)?;
            let source = source::Source::open(&archive)?;
            Ok(source.summary())
        }
        "decode" => decode(
            &positional(args, 1)?,
            &args.get(2).cloned().unwrap_or_default(),
        ),
        "list" => list(&positional(args, 1)?),
        "read" => read(&positional(args, 1)?),
        "try-write" => try_write(&positional(args, 1)?, &positional(args, 2)?),
        #[cfg(windows)]
        "cfapi" => {
            let options = cfapi::Options {
                archive: positional(args, 1)?,
                root: positional(args, 2)?,
                shell: flag(args, "--shell"),
                dehydrate: flag(args, "--dehydrate"),
                stop_file: option(args, "--stop-file").ok_or("--stop-file is required")?,
                keep: flag(args, "--keep"),
            };
            let log = log::Log::new(option(args, "--log").as_deref()).map_err(|e| e.to_string())?;
            cfapi::serve(&options, log)?;
            Ok(Value::Null)
        }
        #[cfg(windows)]
        "unregister" => {
            let id = args
                .windows(2)
                .find(|pair| pair[0] == "--id")
                .map(|pair| pair[1].clone());
            cfapi::unregister(&positional(args, 1)?, id.as_deref())
        }
        #[cfg(windows)]
        "projfs" => {
            let options = projfs::Options {
                archive: positional(args, 1)?,
                root: positional(args, 2)?,
                stop_file: option(args, "--stop-file").ok_or("--stop-file is required")?,
                keep: flag(args, "--keep"),
                deny_new: flag(args, "--deny-new"),
                clean: flag(args, "--clean"),
            };
            let log = log::Log::new(option(args, "--log").as_deref()).map_err(|e| e.to_string())?;
            projfs::serve(&options, log)?;
            Ok(Value::Null)
        }
        _ => Err(format!("unknown command {command:?}")),
    }
}

/// What the provider spends on one file: open the archive, then decode the
/// entry at `path` (`/` or `\\` between names) and hash it.
fn decode(archive: &Path, path: &str) -> Result<Value, String> {
    let source = source::Source::open(archive)?;
    let node = source
        .tree
        .lookup(path)
        .ok_or_else(|| format!("no {path} in the folder tree"))?;
    let started = Instant::now();
    let mut hasher = Sha256::new();
    let mut first_ms = None;
    let mut discarded = 0;
    let bytes = source.read(
        node,
        &arcforge_core::archive::CancellationToken::new(),
        &mut |data| {
            if first_ms.is_none() {
                first_ms = Some(ms(started));
            }
            hasher.update(data);
            Ok(())
        },
        &mut |_, skipped| discarded = skipped,
    )?;
    Ok(json!({
        "archive": archive.display().to_string(),
        "open_ms": source.open_ms,
        "tree_ms": source.tree_ms,
        "first_byte_ms": first_ms,
        "decode_ms": ms(started),
        "bytes": bytes,
        "discarded": discarded,
        "sha256": fixtures::hex(&hasher.finalize()),
    }))
}

/// Time to the first name and to the whole listing of one folder.
fn list(dir: &Path) -> Result<Value, String> {
    let started = Instant::now();
    let mut entries = fs::read_dir(dir).map_err(|error| error.to_string())?;
    let first = entries
        .next()
        .transpose()
        .map_err(|error| error.to_string())?;
    let first_ms = ms(started);
    let mut count = usize::from(first.is_some());
    let mut folders = 0usize;
    for entry in entries {
        let entry = entry.map_err(|error| error.to_string())?;
        count += 1;
        if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
            folders += 1;
        }
    }
    Ok(json!({
        "dir": dir.display().to_string(),
        "first_ms": first_ms,
        "count": count,
        "folders": folders,
        "total_ms": ms(started),
    }))
}

/// Time to open, to the first byte and to the last byte of a file.
fn read(file: &Path) -> Result<Value, String> {
    let started = Instant::now();
    let mut handle = fs::File::open(file).map_err(|error| error.to_string())?;
    let open_ms = ms(started);
    let mut buffer = vec![0u8; 1024 * 1024];
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    let mut first_ms = None;
    loop {
        let read = handle
            .read(&mut buffer)
            .map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        if first_ms.is_none() {
            first_ms = Some(ms(started));
        }
        hasher.update(&buffer[..read]);
        total += read as u64;
    }
    Ok(json!({
        "file": file.display().to_string(),
        "open_ms": open_ms,
        "first_byte_ms": first_ms,
        "total_ms": ms(started),
        "bytes": total,
        "sha256": fixtures::hex(&hasher.finalize()),
    }))
}

fn outcome(result: std::io::Result<()>) -> Value {
    match result {
        Ok(()) => json!("allowed"),
        Err(error) => json!({"refused": error.to_string(), "os_error": error.raw_os_error()}),
    }
}

/// What happens when a program tries to change a projected folder.
fn try_write(dir: &Path, existing: &Path) -> Result<Value, String> {
    let new_file = dir.join("probe-new-file.txt");
    let new_folder = dir.join("probe-new-folder");
    let renamed = existing.with_file_name("probe-renamed.txt");
    let create = outcome(fs::write(&new_file, b"new\n"));
    let mkdir = outcome(fs::create_dir(&new_folder));
    let overwrite = outcome(
        fs::OpenOptions::new()
            .write(true)
            .open(existing)
            .and_then(|mut file| std::io::Write::write_all(&mut file, b"changed")),
    );
    let rename = outcome(fs::rename(existing, &renamed));
    let delete = outcome(fs::remove_file(existing));
    let leftovers: Vec<String> = [&new_file, &new_folder, &renamed]
        .iter()
        .filter(|path| path.exists())
        .map(|path| path.display().to_string())
        .collect();
    Ok(json!({
        "create_file": create,
        "create_folder": mkdir,
        "overwrite": overwrite,
        "rename": rename,
        "delete": delete,
        "existing_still_there": existing.exists(),
        "left_behind": leftovers,
    }))
}
