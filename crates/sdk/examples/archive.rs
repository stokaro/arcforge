//! List, test, extract or create an archive with the ArcForge library.
//!
//! ```text
//! cargo run -p arcforge-sdk --example archive -- list ARCHIVE
//! cargo run -p arcforge-sdk --example archive -- test ARCHIVE
//! cargo run -p arcforge-sdk --example archive -- extract ARCHIVE NEW_FOLDER
//! cargo run -p arcforge-sdk --example archive -- create NEW_ARCHIVE.zip INPUT...
//! ```
//!
//! Ctrl+C is not handled: the process ends, and extraction leaves the
//! files it finished. A program that should stop cleanly cancels its
//! [`Job`] instead.

use std::path::PathBuf;
use std::process::ExitCode;

use arcforge_sdk::{
    Archive, CreateOptions, Error, ExtractOptions, Format, Job, OpenOptions, Progress, create,
};

fn progress(progress: Progress) {
    if progress.entries_total > 0 {
        eprint!(
            "\r{:?}: {} of {} entries",
            progress.phase, progress.entries_done, progress.entries_total
        );
    }
}

fn run(arguments: &[String]) -> Result<(), Error> {
    let job = Job::new().with_progress(progress);
    match arguments {
        [command, archive] if command == "list" => {
            let archive = Archive::open(archive, &OpenOptions::default(), &job)?;
            println!("{} ({})", archive.path().display(), archive.format());
            for entry in archive.entries() {
                let size = entry
                    .size
                    .map_or_else(|| "?".to_owned(), |size| size.to_string());
                println!("{:>12}  {}", size, entry.path);
            }
        }
        [command, archive] if command == "test" => {
            let archive = Archive::open(archive, &OpenOptions::default(), &job)?;
            let summary = archive.test(&job)?;
            eprintln!();
            println!(
                "{:?}: {} verified, {} damaged",
                summary.outcome, summary.verified, summary.damaged
            );
        }
        [command, archive, destination] if command == "extract" => {
            let archive = Archive::open(archive, &OpenOptions::default(), &job)?;
            let summary = archive.extract(destination, &ExtractOptions::default(), &job)?;
            eprintln!();
            println!(
                "{} files, {} bytes written",
                summary.files_written, summary.bytes_written
            );
        }
        [command, destination, inputs @ ..] if command == "create" && !inputs.is_empty() => {
            let destination = PathBuf::from(destination);
            let format = match destination.extension().and_then(|suffix| suffix.to_str()) {
                Some("7z") => Format::SevenZip,
                Some("tar") => Format::Tar,
                Some("gz") => Format::TarGz,
                Some("xz") => Format::TarXz,
                _ => Format::Zip,
            };
            let summary = create(
                inputs,
                &destination,
                &CreateOptions::default().with_format(format),
                &job,
            )?;
            eprintln!();
            println!(
                "{}: {} files, {} links, {} folders",
                summary.destination, summary.files, summary.links, summary.folders
            );
            for warning in &summary.warnings {
                eprintln!("warning: {warning}");
            }
        }
        _ => {
            return Err(Error::new(
                arcforge_sdk::ErrorCode::InvalidArgument,
                "usage: archive (list|test) ARCHIVE | extract ARCHIVE NEW_FOLDER | create NEW_ARCHIVE INPUT...",
            ));
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match run(&arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("archive: {error} ({})", error.code().name());
            ExitCode::from(u8::try_from(error.code().number()).unwrap_or(1))
        }
    }
}
