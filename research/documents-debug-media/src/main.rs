//! `read [--password P] [--out DIR] FILE` lists what one file gives.
//! `compare FILE` runs the candidate libraries on the same file.
//! `measure FILE [--cancel-after MS]` reports the result, the time and nothing else.

use anyhow::{Result, anyhow, bail};
use arcforge_documents_debug_media::{Budget, Row, flv, pdb, pdf, sha256, swf_view};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

fn read(data: Vec<u8>, password: &str, budget: &mut Budget<'_>) -> Result<Vec<Row>> {
    match data.get(..3).unwrap_or_default() {
        b"%PD" => pdf::read(data, password, budget),
        b"Mic" | b"BSJ" => pdb::read(&data, budget),
        b"FWS" | b"CWS" | b"ZWS" => swf_view::read(&data, budget),
        b"FLV" => flv::read(&data, budget),
        _ => bail!("unknown signature"),
    }
}

fn main() -> Result<()> {
    let (mut words, mut password, mut out, mut after) = (Vec::new(), String::new(), None, None);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| anyhow!("{arg} needs a value"));
        match arg.as_str() {
            "--password" => password = value()?,
            "--out" => out = Some(value()?),
            "--cancel-after" => after = Some(Duration::from_millis(value()?.parse()?)),
            _ => words.push(arg),
        }
    }
    let [command, file] = &words[..] else {
        bail!("read|compare|measure|candidate:NAME FILE")
    };
    let (path, cancel) = (Path::new(file), AtomicBool::new(false));
    let data = std::fs::read(path)?;
    let done = AtomicBool::new(false);
    let mut budget = Budget::new(256 << 20, 10_000_000, &cancel);
    match command.as_str() {
        "read" => {
            for (number, row) in read(data, &password, &mut budget)?.iter().enumerate() {
                let sum = if row.data.is_empty() {
                    "-".into()
                } else {
                    sha256(&row.data)
                };
                println!(
                    "{:?}\t{}\t{}\t{}\t{sum}\t{}",
                    row.kind,
                    row.source,
                    row.name,
                    row.data.len(),
                    row.note
                );
                if let Some(folder) = &out
                    && !row.data.is_empty()
                {
                    // The number keeps names from the input out of the path.
                    let kind =
                        row.name.rsplit_once('.').map(|n| n.1).filter(|e| {
                            e.len() < 8 && e.bytes().all(|b| b.is_ascii_alphanumeric())
                        });
                    std::fs::write(
                        Path::new(folder).join(format!("{number:04}.{}", kind.unwrap_or("bin"))),
                        &row.data,
                    )?;
                }
            }
        }
        "compare" => match data.get(..3).unwrap_or_default() {
            b"%PD" => println!("lopdf 0.48.0: {:#?}", pdf::lopdf_files(&data, &password)),
            b"FWS" | b"CWS" | b"ZWS" => println!("swf 0.5.0: {:?}", swf_view::candidate(&data)),
            _ => {
                let ours = pdb::Container::open(&data, &mut budget)?;
                let ours = (0..ours.len())
                    .map(|i| {
                        Ok(ours
                            .stream(i, &mut budget)?
                            .map_or("nil".into(), |s| sha256(&s)))
                    })
                    .collect::<Result<Vec<_>>>()?;
                for (name, theirs) in [
                    ("ms-pdb 0.1.22", pdb::microsoft(path)),
                    ("pdb2 0.11.0", pdb::pdb2(path)),
                ] {
                    match theirs {
                        // ms-pdb shows the old directory, stream 0, as empty.
                        Ok(theirs) => println!(
                            "{name}: {} streams, {} of them equal from stream 1",
                            theirs.len(),
                            ours.iter()
                                .zip(&theirs)
                                .skip(1)
                                .filter(|(a, b)| a == b)
                                .count()
                        ),
                        Err(error) => println!("{name}: {error:#}"),
                    }
                }
            }
        },
        "measure" => std::thread::scope(|scope| {
            let start = Instant::now();
            let (cancel, done) = (&cancel, &done);
            if let Some(after) = after {
                scope.spawn(move || {
                    while start.elapsed() < after && !done.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    cancel.store(true, Ordering::Relaxed);
                });
            }
            let result = read(data, &password, &mut budget);
            let time = start.elapsed();
            done.store(true, Ordering::Relaxed);
            let result = result
                .map(|rows| format!("{} rows", rows.len()))
                .unwrap_or_else(|e| format!("error: {e:#}"));
            println!("{result}\t{:.3} s", time.as_secs_f64());
        }),
        name => {
            let start = Instant::now();
            let result = match name {
                "candidate:hayro" => hayro_load(data),
                "candidate:lopdf" => {
                    pdf::lopdf_files(&data, &password).map(|f| format!("{} files", f.len()))
                }
                "candidate:swf" => swf_view::candidate(&data).map(|r| format!("{} tags", r.1)),
                "candidate:ms-pdb" => pdb::microsoft(path).map(|s| format!("{} streams", s.len())),
                "candidate:pdb2" => pdb::pdb2(path).map(|s| format!("{} streams", s.len())),
                _ => bail!("unknown command {name}"),
            };
            println!(
                "{}\t{:.3} s",
                result.unwrap_or_else(|e| format!("error: {e:#}")),
                start.elapsed().as_secs_f64()
            );
        }
    }
    Ok(())
}

/// The parser alone: load, then ask for each embedded file through its own decoder.
fn hayro_load(data: Vec<u8>) -> Result<String> {
    use hayro_syntax::object::{Name, Object};
    let pdf = hayro_syntax::Pdf::new(data).map_err(|e| anyhow!("{e:?}"))?;
    let mut sizes = Vec::new();
    for object in pdf.objects() {
        if let Object::Stream(stream) = object
            && stream
                .dict()
                .get::<Name<'_>>("Type")
                .is_some_and(|n| n.as_str() == "EmbeddedFile")
        {
            sizes.push(
                stream
                    .decoded()
                    .map_or("failed".into(), |d| d.len().to_string()),
            );
        }
    }
    Ok(format!("loaded, decoded sizes {sizes:?}"))
}
