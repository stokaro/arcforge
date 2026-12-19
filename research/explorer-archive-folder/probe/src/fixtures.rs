//! Test archives. The name and large-listing archives are written here
//! byte by byte, so they can hold names that no Windows folder could hold.
//! The large-file archives come from ArcForge's own writers.

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use arcforge_core::archive::rar::{RarVersion, RarWriteOptions};
use arcforge_core::archive::sevenz::SevenZipWriteOptions;
use arcforge_core::archive::stream::{StreamFormat, StreamWriteOptions};
use arcforge_core::archive::tar::{TarVariant, TarWriteOptions};
use arcforge_core::archive::{
    CancellationToken, CreateCompression, CreateFormat, CreateOptions, InputLimits, StreamLimits,
    create_archive, plan_filtered_archive_inputs,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{AesMode, CompressionMethod, ZipWriter};

/// Files in the large listing, all in one folder.
pub const FLAT_FILES: usize = 100_000;
/// Files in the large-file archives, and the size of each.
const BIG_FILES: usize = 16;
const BIG_FILE_BYTES: usize = 4 * 1024 * 1024;

pub fn write_all(dir: &Path, flat: usize) -> io::Result<Value> {
    fs::create_dir_all(dir)?;
    let mut manifest = serde_json::Map::new();
    flat_zip(&dir.join("flat-100k.zip"), flat)?;
    flat_tar(&dir.join("flat-100k.tar"), flat)?;
    manifest.insert("flat_files".into(), json!(flat));
    names_zip(&dir.join("names.zip"))?;
    names_tar(&dir.join("names.tar"))?;
    let big = big_archives(dir)?;
    manifest.insert("big".into(), big);
    let manifest = Value::Object(manifest);
    fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    Ok(manifest)
}

fn flat_name(index: usize) -> String {
    format!("files/f{index:06}.txt")
}

fn flat_body(index: usize) -> String {
    format!("file {index}\n")
}

fn zip_error(error: zip::result::ZipError) -> io::Error {
    io::Error::other(error)
}

fn flat_zip(path: &Path, count: usize) -> io::Result<()> {
    let mut zip = ZipWriter::new(BufWriter::new(File::create(path)?));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    zip.start_file("README.txt", stored).map_err(zip_error)?;
    zip.write_all(b"One folder with many small files.\n")?;
    zip.add_directory("files/", stored).map_err(zip_error)?;
    for index in 0..count {
        zip.start_file(flat_name(index), stored)
            .map_err(zip_error)?;
        zip.write_all(flat_body(index).as_bytes())?;
    }
    zip.finish().map_err(zip_error)?.flush()
}

fn flat_tar(path: &Path, count: usize) -> io::Result<()> {
    let mut tar = TarWriter::new(BufWriter::new(File::create(path)?));
    tar.file("README.txt", b"One folder with many small files.\n")?;
    tar.folder("files/")?;
    for index in 0..count {
        tar.file(&flat_name(index), flat_body(index).as_bytes())?;
    }
    tar.finish()
}

/// The names a Windows folder cannot hold as they are, and entries a
/// projection must not show as they are.
fn awkward_names() -> Vec<(String, &'static [u8])> {
    let long = format!("{}.txt", "long".repeat(70));
    vec![
        ("Read me.txt".into(), b"Plain name.\n".as_slice()),
        ("Report: Q1?.txt".into(), b"Colon and question mark.\n"),
        ("pipe|star*.txt".into(), b"Pipe and star.\n"),
        ("CON.txt".into(), b"Device name.\n"),
        ("aux".into(), b"Device name without extension.\n"),
        ("trailing dot.".into(), b"Trailing dot.\n"),
        ("trailing space ".into(), b"Trailing space.\n"),
        ("Case.txt".into(), b"Upper case.\n"),
        ("case.txt".into(), b"Lower case.\n"),
        ("Folder/inside.txt".into(), b"In Folder.\n"),
        ("folder/other.txt".into(), b"In folder.\n"),
        ("back\\slash.txt".into(), b"A backslash inside a name.\n"),
        ("../escape.txt".into(), b"Parent folder.\n"),
        ("/absolute.txt".into(), b"Absolute path.\n"),
        (long, b"A name of 284 characters.\n"),
        ("Ünïcödé ✓.txt".into(), b"Composed.\n"),
        ("e\u{301}cole.txt".into(), b"Decomposed.\n"),
        ("Photos/pixel.ppm".into(), b"P3\n1 1\n255\n255 0 0\n"),
    ]
}

/// Small pictures, so that Explorer has thumbnails to make.
fn pictures() -> Vec<(String, Vec<u8>)> {
    [
        ("red", [40u8, 40, 220]),
        ("green", [40, 180, 40]),
        ("blue", [220, 90, 30]),
    ]
    .iter()
    .map(|(name, bgr)| (format!("Photos/{name}.bmp"), bitmap(64, 64, *bgr)))
    .collect()
}

/// A 24-bit BMP of one color with a diagonal stripe.
fn bitmap(width: u32, height: u32, bgr: [u8; 3]) -> Vec<u8> {
    let row = (width * 3).div_ceil(4) * 4;
    let pixels = row * height;
    let mut out = Vec::with_capacity(54 + pixels as usize);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + pixels).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&pixels.to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&[0; 8]);
    for y in 0..height {
        let start = out.len();
        for x in 0..width {
            if x.abs_diff(y) < 6 {
                out.extend_from_slice(&[255, 255, 255]);
            } else {
                out.extend_from_slice(&bgr);
            }
        }
        out.resize(start + row as usize, 0);
    }
    out
}

fn names_zip(path: &Path) -> io::Result<()> {
    let mut zip = ZipWriter::new(BufWriter::new(File::create(path)?));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, body) in awkward_names() {
        zip.start_file(name, options).map_err(zip_error)?;
        zip.write_all(body)?;
    }
    for (name, body) in pictures() {
        zip.start_file(name, options).map_err(zip_error)?;
        zip.write_all(&body)?;
    }
    zip.start_file(
        "secret.txt",
        options.with_aes_encryption(AesMode::Aes256, "probe-password"),
    )
    .map_err(zip_error)?;
    zip.write_all(b"Encrypted with AES-256.\n")?;
    zip.add_symlink("link-to-readme", "Read me.txt", options)
        .map_err(zip_error)?;
    zip.start_file("nested/inner.zip", options)
        .map_err(zip_error)?;
    zip.write_all(&inner_zip()?)?;
    zip.finish().map_err(zip_error)?.flush()
}

fn inner_zip() -> io::Result<Vec<u8>> {
    let mut zip = ZipWriter::new(io::Cursor::new(Vec::new()));
    zip.start_file("inner.txt", SimpleFileOptions::default())
        .map_err(zip_error)?;
    zip.write_all(b"Inside the nested archive.\n")?;
    Ok(zip.finish().map_err(zip_error)?.into_inner())
}

fn names_tar(path: &Path) -> io::Result<()> {
    let mut tar = TarWriter::new(BufWriter::new(File::create(path)?));
    for (name, body) in awkward_names() {
        tar.file(&name, body)?;
    }
    for (name, body) in pictures() {
        tar.file(&name, &body)?;
    }
    tar.link(b'2', "link-to-readme", "Read me.txt")?;
    tar.link(b'2', "escape-link", "../../Windows")?;
    tar.link(b'1', "hard-link.txt", "Read me.txt")?;
    tar.special(b'6', "fifo")?;
    tar.file("nested/inner.zip", &inner_zip()?)?;
    tar.finish()
}

/// Deterministic text that compresses about three to one.
fn big_body(seed: usize, len: usize) -> Vec<u8> {
    const WORDS: [&str; 16] = [
        "archive",
        "folder",
        "explorer",
        "placeholder",
        "stream",
        "entry",
        "solid",
        "block",
        "window",
        "listing",
        "header",
        "offset",
        "cancel",
        "progress",
        "verify",
        "publish",
    ];
    let mut state = (seed as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut out = Vec::with_capacity(len + 16);
    while out.len() < len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.extend_from_slice(WORDS[(state & 15) as usize].as_bytes());
        out.push(if state & 0x1f0 == 0 { b'\n' } else { b' ' });
        if state & 0x7000 == 0 {
            out.extend_from_slice(format!("{}", state % 100_000).as_bytes());
        }
    }
    out.truncate(len);
    out
}

fn big_archives(dir: &Path) -> io::Result<Value> {
    let source = dir.join("big-src");
    let folder = source.join("big");
    fs::create_dir_all(&folder)?;
    let mut last = None;
    for index in 0..BIG_FILES {
        let name = format!("part{index:02}.txt");
        let body = big_body(index, BIG_FILE_BYTES);
        let digest = hex(&Sha256::digest(&body));
        fs::write(folder.join(&name), &body)?;
        last = Some((format!("big/{name}"), digest));
    }
    let (last_name, last_digest) = last.expect("at least one file");
    let first_digest = hex(&Sha256::digest(big_body(0, BIG_FILE_BYTES)));
    let inputs = vec![folder.clone()];
    let token = CancellationToken::new();
    let limits = StreamLimits::user_started();
    let plan = plan_filtered_archive_inputs(&inputs, None, &InputLimits::from(&limits), &token)
        .map_err(io::Error::other)?;
    let formats: [(&str, CreateOptions); 4] = [
        (
            "big.tar.gz",
            CreateOptions {
                format: CreateFormat::Tar(TarWriteOptions {
                    variant: TarVariant::Pax,
                    compression: Some(StreamWriteOptions {
                        format: StreamFormat::Gzip,
                        level: 6,
                    }),
                }),
                ..CreateOptions::default()
            },
        ),
        (
            "solid.7z",
            CreateOptions {
                format: CreateFormat::SevenZip(SevenZipWriteOptions {
                    level: 5,
                    solid: true,
                    self_extracting: false,
                }),
                ..CreateOptions::default()
            },
        ),
        (
            "solid.rar",
            CreateOptions {
                format: CreateFormat::Rar(RarWriteOptions {
                    version: RarVersion::Rar5,
                    level: 3,
                    solid: true,
                    volume_size: None,
                    recovery_record: None,
                    recovery_volumes: None,
                }),
                ..CreateOptions::default()
            },
        ),
        (
            "big.zip",
            CreateOptions {
                compression: CreateCompression::Deflate { level: 6 },
                ..CreateOptions::default()
            },
        ),
    ];
    let mut made = Vec::new();
    for (name, options) in formats {
        let destination = dir.join(name);
        let started = std::time::Instant::now();
        create_archive(&plan, &destination, &options, &limits, &token, &mut |_| {})
            .map_err(io::Error::other)?;
        made.push(json!({
            "archive": name,
            "bytes": fs::metadata(&destination)?.len(),
            "create_ms": started.elapsed().as_millis() as u64,
        }));
    }
    fs::remove_dir_all(&source)?;
    Ok(json!({
        "files": BIG_FILES,
        "file_bytes": BIG_FILE_BYTES,
        "first": {"path": "big/part00.txt", "sha256": first_digest},
        "last": {"path": last_name, "sha256": last_digest},
        "archives": made,
    }))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A minimal POSIX TAR writer: ustar headers, and a PAX record for a name
/// that does not fit.
struct TarWriter<W: Write> {
    out: W,
}

impl<W: Write> TarWriter<W> {
    fn new(out: W) -> Self {
        Self { out }
    }

    fn file(&mut self, name: &str, body: &[u8]) -> io::Result<()> {
        self.entry(b'0', name, "", body)
    }

    fn folder(&mut self, name: &str) -> io::Result<()> {
        self.entry(b'5', name, "", &[])
    }

    fn link(&mut self, kind: u8, name: &str, target: &str) -> io::Result<()> {
        self.entry(kind, name, target, &[])
    }

    fn special(&mut self, kind: u8, name: &str) -> io::Result<()> {
        self.entry(kind, name, "", &[])
    }

    fn entry(&mut self, kind: u8, name: &str, target: &str, body: &[u8]) -> io::Result<()> {
        if name.len() > 99 || target.len() > 99 || !name.is_ascii() || !target.is_ascii() {
            let mut records = Vec::new();
            pax_record(&mut records, "path", name);
            if !target.is_empty() {
                pax_record(&mut records, "linkpath", target);
            }
            let header = header(b'x', "PaxHeader", "", records.len() as u64);
            self.out.write_all(&header)?;
            self.out.write_all(&records)?;
            pad(&mut self.out, records.len())?;
        }
        let short: String = name.chars().filter(char::is_ascii).take(99).collect();
        let short_target: String = target.chars().filter(char::is_ascii).take(99).collect();
        self.out
            .write_all(&header(kind, &short, &short_target, body.len() as u64))?;
        self.out.write_all(body)?;
        pad(&mut self.out, body.len())
    }

    fn finish(mut self) -> io::Result<()> {
        self.out.write_all(&[0; 1024])?;
        self.out.flush()
    }
}

fn pax_record(out: &mut Vec<u8>, key: &str, value: &str) {
    let body = format!(" {key}={value}\n");
    let mut length = body.len() + 1;
    while format!("{length}{body}").len() != length {
        length += 1;
    }
    out.extend_from_slice(format!("{length}{body}").as_bytes());
}

fn pad(out: &mut impl Write, len: usize) -> io::Result<()> {
    let rest = (512 - len % 512) % 512;
    out.write_all(&vec![0; rest])
}

fn octal(field: &mut [u8], value: u64) {
    let text = format!("{value:0width$o}", width = field.len() - 1);
    field[..text.len()].copy_from_slice(text.as_bytes());
}

fn header(kind: u8, name: &str, target: &str, size: u64) -> [u8; 512] {
    let mut block = [0u8; 512];
    block[..name.len()].copy_from_slice(name.as_bytes());
    octal(
        &mut block[100..108],
        if kind == b'5' { 0o755 } else { 0o644 },
    );
    octal(&mut block[108..116], 0);
    octal(&mut block[116..124], 0);
    octal(&mut block[124..136], size);
    octal(&mut block[136..148], 1_766_000_000);
    block[156] = kind;
    block[157..157 + target.len()].copy_from_slice(target.as_bytes());
    block[257..263].copy_from_slice(b"ustar\0");
    block[263..265].copy_from_slice(b"00");
    block[148..156].copy_from_slice(b"        ");
    let sum: u32 = block.iter().map(|byte| u32::from(*byte)).sum();
    let text = format!("{sum:06o}\0 ");
    block[148..156].copy_from_slice(text.as_bytes());
    block
}

pub fn default_dir() -> PathBuf {
    PathBuf::from("fixtures")
}
