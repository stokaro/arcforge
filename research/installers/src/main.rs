use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use arcforge_installers_eval as readers;
use readers::sink::Sink;

const USAGE: &str = "usage: arcforge-installers-eval FORMAT FILE [--out NEW_FOLDER] [--limit BYTES]
FORMAT: is-z, is-cab, is-exe, install4j, wise, setup-factory, createinstall";

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (Some(format), Some(file)) = (args.next(), args.next()) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let file = PathBuf::from(file);
    let (mut out, mut limit) = (None, 8 << 30);
    while let Some(option) = args.next() {
        let value = args.next();
        match (option.to_str(), value) {
            (Some("--out"), Some(value)) => out = Some(PathBuf::from(value)),
            (Some("--limit"), Some(value))
                if value.to_str().is_some_and(|v| v.parse::<u64>().is_ok()) =>
            {
                limit = value.to_str().and_then(|v| v.parse().ok()).unwrap_or(limit);
            }
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    let mut sink = Sink::new(out, limit, Arc::new(AtomicBool::new(false)));
    let result = if format == "is-cab" {
        readers::is_cab::unpack(&file, &mut sink)
    } else {
        let data = match std::fs::read(&file) {
            Ok(data) => data,
            Err(error) => {
                eprintln!("{}: {error}", file.display());
                return ExitCode::FAILURE;
            }
        };
        match format.to_str() {
            Some("is-z") => readers::is_z::unpack(&data, &mut sink),
            Some("is-exe") => readers::is_exe::unpack(&data, &mut sink),
            Some("install4j") => readers::install4j::unpack(&data, &mut sink),
            Some("wise") => readers::wise::unpack(&data, &mut sink),
            Some("setup-factory") => readers::setup_factory::unpack(&data, &mut sink),
            Some("createinstall") => readers::gea::unpack(&data, &mut sink),
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    };
    for member in &sink.members {
        println!(
            "{}  {:>10}  {:<7}  {}",
            member.sha256, member.size, member.check, member.name
        );
    }
    for note in &sink.notes {
        eprintln!("note: {note}");
    }
    let bytes: u64 = sink.members.iter().map(|m| m.size).sum();
    eprintln!("{} members, {bytes} bytes", sink.members.len());
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
