//! One function for each candidate. Every line is
//! `name <tab> data|rsrc|finder <tab> length <tab> SHA-256 [<tab> method]`.

use std::{
    error::Error,
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
};

use crate::{
    envelope,
    sink::{Control, Sink},
};

type Lines = Result<Vec<String>, Box<dyn Error>>;

pub fn list(reader: &str, file: &Path, password: Option<&str>, control: &Control) -> Lines {
    match reader {
        "envelope" => envelope_lines(&fs::read(file)?, control),
        "delharc" => delharc_lines(File::open(file)?, control),
        "chm" => chm_lines(file, control),
        "unretro" => unretro_lines(fs::read(file)?, file, control),
        #[cfg(feature = "unarc")]
        "unarc" => unarc_lines(File::open(file)?, password, control),
        _ => Err(format!(
            "no reader {reader} (password given: {})",
            password.is_some()
        )
        .into()),
    }
}

fn line(name: &str, part: &str, bytes: impl Read, control: &Control) -> io::Result<String> {
    let mut bytes = bytes;
    let mut sink = Sink::new(control);
    let mut buffer = vec![0; 32 * 1024];
    loop {
        let count = bytes.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        sink.write_all(&buffer[..count])?;
    }
    let (length, digest) = sink.finish();
    Ok(format!("{name}\t{part}\t{length}\t{digest}"))
}

pub fn envelope_lines(bytes: &[u8], control: &Control) -> Lines {
    let found = envelope::read(bytes, control)?.ok_or("no Mac envelope")?;
    let name = found.name.as_deref().unwrap_or("-");
    let mut lines = Vec::new();
    if let Some(data) = &found.data {
        lines.push(line(name, "data", &data[..], control)? + "\t" + found.envelope);
    }
    lines.push(line(name, "rsrc", &found.resource[..], control)? + "\t" + found.envelope);
    let finder: String = found.finder_info[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    lines.push(format!(
        "{name}\tfinder\t{finder}\tcomment={}",
        found.comment
    ));
    Ok(lines)
}

pub fn delharc_lines(source: impl Read, control: &Control) -> Lines {
    let mut lines = Vec::new();
    let mut archive = delharc::LhaDecodeReader::new(source).map_err(|error| error.to_string())?;
    loop {
        let header = archive.header();
        let name = header.parse_pathname().to_string_lossy().into_owned();
        let method = String::from_utf8_lossy(&header.compression).into_owned();
        if header.is_directory() {
            lines.push(format!("{name}\tdirectory\t0\t-\t{method}"));
        } else {
            // The header's length is checked before a byte is decoded.
            control.check(header.original_size)?;
            if !archive.is_decoder_supported() {
                return Err(format!("{name}: no decoder for {method}").into());
            }
            lines.push(line(&name, "data", &mut archive, control)? + "\t" + &method);
            archive
                .crc_check()
                .map_err(|error| format!("{name}: {error}"))?;
        }
        if !archive.next_file().map_err(|error| error.to_string())? {
            return Ok(lines);
        }
    }
}

pub fn chm_lines(file: &Path, control: &Control) -> Lines {
    let help = chm_rs::Chm::open(file)?;
    let mut lines = Vec::new();
    for entry in help.root_entry().children_tree() {
        if entry.is_dir() || entry.is_internal() {
            continue;
        }
        control.check(entry.len())?;
        let name = String::from_utf8_lossy(entry.path().as_bytes()).into_owned();
        lines.push(line(&name, "data", help.open_entry(&entry)?, control)?);
    }
    Ok(lines)
}

pub fn unretro_lines(bytes: Vec<u8>, file: &Path, control: &Control) -> Lines {
    let mut lines = Vec::new();
    let mut failure = None;
    let name = file
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let report = unretro::Loader::from_bytes(bytes, name.clone())
        .with_max_depth(1)
        .visit_with_report(unretro::EntryType::All, |entry| {
            let path = entry.path.strip_prefix(&name[..]).unwrap_or(entry.path);
            let path = path.trim_start_matches('/');
            let (path, part) = match path.strip_suffix("/..namedfork/rsrc") {
                Some(path) => (path, "rsrc"),
                None => (path, "data"),
            };
            let mut text = match line(path, part, entry.data, control) {
                Ok(text) => text,
                Err(error) => {
                    // The only way to stop: the visitor has no such answer.
                    let reason = error.to_string();
                    failure = Some(error);
                    return Err(unretro::Error::invalid_format(reason));
                }
            };
            if let Some(metadata) = entry.metadata {
                let method = metadata.compression_method.as_deref().unwrap_or("-");
                text += &format!("\t{method}");
                if let (Some(kind), Some(creator)) = (metadata.type_code, metadata.creator_code) {
                    let codes = [kind, creator].concat();
                    text += &format!("\t{}", String::from_utf8_lossy(&codes));
                }
            }
            lines.push(text);
            Ok(unretro::VisitAction::Handled)
        });
    if let Some(error) = failure {
        return Err(error.into());
    }
    let report = report?;
    // A damaged fork is left out of the walk and only reported here.
    if let Some(problem) = report.diagnostics.first() {
        return Err(format!("{}: {}", problem.path, problem.message).into());
    }
    Ok(lines)
}

#[cfg(feature = "unarc")]
fn unarc_lines(source: File, password: Option<&str>, control: &Control) -> Lines {
    use unarc_rs::unified::{ArchiveFormat, ArchiveOptions};

    let mut source = io::BufReader::new(source);
    let format = ArchiveFormat::detect_from_reader(&mut source)?.ok_or("unknown format")?;
    let mut options = ArchiveOptions::new()
        .with_verify_crc(true)
        .with_max_entry_size(Some(control.limit));
    if let Some(password) = password {
        options = options.with_password(password);
    }
    let mut archive = format.open_with_options(source, options)?;
    let mut lines = Vec::new();
    while let Some(entry) = archive.next_entry()? {
        let name = entry.name().to_owned();
        if entry.is_directory() {
            lines.push(format!("{name}\tdirectory\t0\t-"));
            archive.skip(&entry)?;
            continue;
        }
        let mut sink = Sink::new(control);
        archive.read_to(&entry, &mut sink)?;
        let (length, digest) = sink.finish();
        let method = entry.compression_method();
        lines.push(format!(
            "{name}\tdata\t{length}\t{digest}\t{} {method}",
            format.name()
        ));
    }
    Ok(lines)
}
