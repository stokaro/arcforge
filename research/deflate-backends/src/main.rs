//! Measure flate2's Deflate backends, and parallel gzip writers, on a folder
//! and a TAR held in memory (#874, #875). Every output is decoded again and
//! compared with its input before it is timed; nothing is written but the
//! JSON on standard output and, for `parallel`, the gzip files for other
//! readers to check.

use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::Instant;

use flate2::{Compression, Decompress, FlushDecompress, Status};
use serde_json::{Value, json};

#[allow(dead_code)]
#[path = "../../../crates/core/src/archive/stream/encode/deflate.rs"]
mod deflate;
#[cfg(feature = "zlib-rs")]
#[allow(dead_code)]
#[path = "../../../crates/core/src/archive/stream/encode/parallel.rs"]
mod parallel;

#[cfg(feature = "zlib-rs")]
use deflate::{Backend, MinizWriter, Way};

/// What one input arrives in: ArcForge writes a TAR through buffers of this
/// size.
const WRITE: usize = 64 * 1024;

fn backend() -> &'static str {
    match (cfg!(feature = "zlib-rs"), cfg!(feature = "detect")) {
        (true, true) => "zlib-rs",
        (true, false) => "zlib-rs without runtime detection",
        (false, _) => "miniz_oxide",
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let result = match arguments.first().map(String::as_str) {
        Some("levels") => levels(&arguments[1..]),
        Some("parallel") => parallel_writers(&arguments[1..]),
        #[cfg(feature = "zlib-rs")]
        Some("ways") => ways(&arguments[1..]),
        #[cfg(feature = "zlib-rs")]
        Some("files") => each_file(&arguments[1..]),
        _ => Err(usage()),
    };
    match result {
        Ok(report) => println!("{}", serde_json::to_string_pretty(&report).expect("JSON")),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    }
}

fn usage() -> io::Error {
    io::Error::other(
        "usage: deflate-backends levels FOLDER TAR [--levels 1-9] [--runs N]\n       \
         deflate-backends parallel TAR OUT [--level 6] [--runs N] [--threads 1,2,4] [--blocks 131072]\n       \
         deflate-backends ways FOLDER TAR [--ways m1-9,z1-9] [--runs N] [--threads N]\n       \
         deflate-backends files FOLDER [--ways m1,z1,z2] [--runs N]",
    )
}

/// The value after `name`, if given.
fn option<'a>(arguments: &'a [String], name: &str) -> Option<&'a str> {
    arguments
        .iter()
        .position(|argument| argument == name)
        .and_then(|index| arguments.get(index + 1))
        .map(String::as_str)
}

fn numbers(text: &str) -> io::Result<Vec<usize>> {
    if let Some((low, high)) = text.split_once('-') {
        let low: usize = low.parse().map_err(io::Error::other)?;
        let high: usize = high.parse().map_err(io::Error::other)?;
        return Ok((low..=high).collect());
    }
    text.split(',')
        .map(|part| part.parse().map_err(io::Error::other))
        .collect()
}

fn cpu_ms() -> f64 {
    // SAFETY: getrusage writes the struct it is given and nothing else.
    #[allow(unsafe_code)]
    let usage = unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut usage);
        usage
    };
    let millis = |time: libc::timeval| time.tv_sec as f64 * 1000.0 + time.tv_usec as f64 / 1000.0;
    millis(usage.ru_utime) + millis(usage.ru_stime)
}

/// One warm-up run, which the caller's checks use, then `runs` timed runs.
fn measure<T>(runs: usize, mut work: impl FnMut() -> T) -> (Value, T) {
    let first = work();
    let mut wall = Vec::with_capacity(runs);
    let mut cpu = Vec::with_capacity(runs);
    for _ in 0..runs {
        let (start, start_cpu) = (Instant::now(), cpu_ms());
        std::hint::black_box(work());
        cpu.push(cpu_ms() - start_cpu);
        wall.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    let report = json!({
        "wall_ms": summary(&wall),
        "cpu_ms": summary(&cpu),
    });
    (report, first)
}

fn summary(samples: &[f64]) -> Value {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let median = if sorted.is_empty() {
        0.0
    } else if sorted.len() % 2 == 1 {
        sorted[sorted.len() / 2]
    } else {
        (sorted[sorted.len() / 2 - 1] + sorted[sorted.len() / 2]) / 2.0
    };
    json!({
        "median": round(median),
        "min": round(sorted.first().copied().unwrap_or(0.0)),
        "samples": sorted.iter().map(|value| round(*value)).collect::<Vec<_>>(),
    })
}

fn round(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// The regular files under `root`, in path order, as ZIP takes them.
fn files(root: &Path) -> io::Result<Vec<(PathBuf, Vec<u8>)>> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() {
                found.push(entry.path());
            }
        }
    }
    found.sort();
    found
        .into_iter()
        .map(|path| fs::read(&path).map(|data| (path, data)))
        .collect()
}

fn deflate(data: &[u8], level: u32) -> Vec<u8> {
    let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), Compression::new(level));
    encoder.write_all(data).expect("memory");
    encoder.finish().expect("memory")
}

fn inflate(stream: &[u8], size: usize) -> Vec<u8> {
    let mut output = Vec::with_capacity(size);
    let mut decompress = Decompress::new(false);
    let status = decompress
        .decompress_vec(stream, &mut output, FlushDecompress::Finish)
        .expect("valid Deflate");
    assert_eq!(
        status,
        Status::StreamEnd,
        "one call decodes the whole stream"
    );
    output
}

fn gzip(data: &[u8], level: u32) -> Vec<u8> {
    let mut encoder = flate2::GzBuilder::new()
        .operating_system(255)
        .write(Vec::new(), Compression::new(level));
    for chunk in data.chunks(WRITE) {
        encoder.write_all(chunk).expect("memory");
    }
    encoder.finish().expect("memory")
}

/// Decode one gzip member that fills `stream`.
fn gunzip(stream: &[u8], size: usize) -> Vec<u8> {
    let mut output = Vec::with_capacity(size);
    let mut decoder = flate2::bufread::GzDecoder::new(stream);
    decoder.read_to_end(&mut output).expect("valid gzip");
    assert!(
        decoder.into_inner().is_empty(),
        "one member, nothing after it"
    );
    output
}

fn levels(arguments: &[String]) -> io::Result<Value> {
    let [folder, tar, ..] = arguments else {
        return Err(usage());
    };
    let levels = numbers(option(arguments, "--levels").unwrap_or("1-9"))?;
    let runs: usize = option(arguments, "--runs")
        .unwrap_or("3")
        .parse()
        .map_err(io::Error::other)?;
    let files = files(Path::new(folder))?;
    let tar = fs::read(tar)?;
    let file_bytes: usize = files.iter().map(|(_, data)| data.len()).sum();
    let mut rows = Vec::new();
    for &level in &levels {
        let level = u32::try_from(level).map_err(io::Error::other)?;
        let (compress, streams) = measure(runs, || {
            files
                .iter()
                .map(|(_, data)| deflate(data, level))
                .collect::<Vec<_>>()
        });
        let (decompress, decoded) = measure(runs, || {
            streams
                .iter()
                .zip(&files)
                .map(|(stream, (_, data))| inflate(stream, data.len()))
                .collect::<Vec<_>>()
        });
        for ((path, data), back) in files.iter().zip(&decoded) {
            assert!(data == back, "{} did not round-trip", path.display());
        }
        rows.push(json!({
            "input": "files",
            "level": level,
            "compressed_bytes": streams.iter().map(Vec::len).sum::<usize>(),
            "compress": compress,
            "decompress": decompress,
        }));
        let (compress, stream) = measure(runs, || gzip(&tar, level));
        let (decompress, decoded) = measure(runs, || gunzip(&stream, tar.len()));
        assert!(decoded == tar, "the TAR did not round-trip");
        rows.push(json!({
            "input": "tar",
            "level": level,
            "compressed_bytes": stream.len(),
            "compress": compress,
            "decompress": decompress,
        }));
    }
    Ok(json!({
        "backend": backend(),
        "runs": runs,
        "files": { "path": folder, "count": files.len(), "bytes": file_bytes },
        "tar": { "path": arguments[1], "bytes": tar.len() },
        "results": rows,
    }))
}

fn parallel_writers(arguments: &[String]) -> io::Result<Value> {
    let [tar_path, out, ..] = arguments else {
        return Err(usage());
    };
    let level: u32 = option(arguments, "--level")
        .unwrap_or("6")
        .parse()
        .map_err(io::Error::other)?;
    let runs: usize = option(arguments, "--runs")
        .unwrap_or("5")
        .parse()
        .map_err(io::Error::other)?;
    let most = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let most_text = most.to_string();
    let threads = numbers(option(arguments, "--threads").unwrap_or(&most_text))?;
    let blocks = numbers(option(arguments, "--blocks").unwrap_or("131072"))?;
    let tar = fs::read(tar_path)?;
    let out = Path::new(out);
    fs::create_dir_all(out)?;
    let mut rows = Vec::new();
    let mut record = |name: String, timing: Value, stream: Vec<u8>| -> io::Result<()> {
        assert!(
            gunzip(&stream, tar.len()) == tar,
            "{name} did not round-trip"
        );
        fs::write(out.join(format!("{name}.gz")), &stream)?;
        rows.push(json!({ "writer": name, "compressed_bytes": stream.len(), "timing": timing }));
        Ok(())
    };

    let (timing, stream) = measure(runs, || gzip(&tar, level));
    record("flate2-one-thread".into(), timing, stream)?;

    #[cfg(feature = "zlib-rs")]
    for &block in &blocks {
        for &count in &threads {
            let (timing, stream) = measure(runs, || blocks_gzip(&tar, level, count, block));
            record(
                format!("blocks-t{count}-b{}k", block / 1024),
                timing,
                stream,
            )?;
        }
    }
    #[cfg(not(feature = "zlib-rs"))]
    let _ = (&blocks, &threads);

    #[cfg(feature = "gzp")]
    {
        let (timing, stream) = measure(runs, || gzp_gzip(&tar, level, most));
        record(format!("gzp-t{most}"), timing, stream)?;
    }

    Ok(json!({
        "backend": backend(),
        "level": level,
        "runs": runs,
        "available_parallelism": most,
        "tar": { "path": tar_path, "bytes": tar.len() },
        "results": rows,
    }))
}

/// ArcForge's block writer, with the header and trailer ArcForge writes.
#[cfg(feature = "zlib-rs")]
fn blocks_gzip(data: &[u8], level: u32, threads: usize, block: usize) -> Vec<u8> {
    let extra = match level {
        9.. => 2,
        0 | 1 => 4,
        _ => 0,
    };
    let mut writer =
        parallel::ParallelDeflate::with_threads(Vec::new(), deflate::way(level), threads, block);
    writer
        .sink_mut()
        .extend_from_slice(&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, extra, 255]);
    for chunk in data.chunks(WRITE) {
        writer.write_all(chunk).expect("memory");
    }
    let (mut stream, crc, size) = writer.finish().expect("memory");
    stream.extend_from_slice(&crc.to_le_bytes());
    stream.extend_from_slice(&size.to_le_bytes());
    stream
}

#[cfg(feature = "gzp")]
fn gzp_gzip(data: &[u8], level: u32, threads: usize) -> Vec<u8> {
    use gzp::ZWriter as _;
    use gzp::deflate::Gzip;
    use gzp::par::compress::{ParCompress, ParCompressBuilder};
    use std::sync::{Arc, Mutex};

    struct Shared(Arc<Mutex<Vec<u8>>>);
    impl io::Write for Shared {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().expect("unpoisoned").extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let buffer = Arc::new(Mutex::new(Vec::new()));
    let mut writer: ParCompress<'static, Gzip, Shared> = ParCompressBuilder::new()
        .num_threads(threads)
        .expect("threads")
        .compression_level(Compression::new(level))
        .from_writer(Shared(Arc::clone(&buffer)));
    for chunk in data.chunks(WRITE) {
        writer.write_all(chunk).expect("memory");
    }
    writer.finish().expect("gzp");
    std::mem::take(&mut *buffer.lock().expect("unpoisoned"))
}

/// Ways named `m1` to `m9` (miniz_oxide called directly) and `z1` to `z9`
/// (zlib-rs through flate2), with ranges such as `z1-9`.
#[cfg(feature = "zlib-rs")]
fn parse_ways(text: &str) -> io::Result<Vec<Way>> {
    let mut found = Vec::new();
    for part in text.split(',') {
        let (backend, levels) = match part.split_at(1) {
            ("m", levels) => (Backend::MinizOxide, levels),
            ("z", levels) => (Backend::ZlibRs, levels),
            _ => return Err(io::Error::other(format!("unknown way {part}"))),
        };
        for level in numbers(levels)? {
            let level = u8::try_from(level).map_err(io::Error::other)?;
            found.push(Way { backend, level });
        }
    }
    Ok(found)
}

#[cfg(feature = "zlib-rs")]
fn way_name(way: Way) -> String {
    match way.backend {
        Backend::MinizOxide => format!("miniz_oxide {}", way.level),
        Backend::ZlibRs => format!("zlib-rs {}", way.level),
    }
}

/// Raw Deflate of `data` in one write, as `deflate` does for flate2.
#[cfg(feature = "zlib-rs")]
fn deflate_way(data: &[u8], way: Way) -> Vec<u8> {
    match way.backend {
        Backend::MinizOxide => {
            let mut writer = MinizWriter::new(Vec::new(), miniz_oxide::DataFormat::Raw, way.level);
            writer.write_all(data).expect("memory");
            writer.finish().expect("memory")
        }
        Backend::ZlibRs => deflate(data, u32::from(way.level)),
    }
}

/// gzip of `data` on one thread, in writes of [`WRITE`] bytes, as ArcForge
/// wrote a TAR before the parallel writer.
#[cfg(feature = "zlib-rs")]
fn gzip_way(data: &[u8], way: Way) -> Vec<u8> {
    match way.backend {
        Backend::MinizOxide => {
            let extra = match way.level {
                9.. => 2,
                0 | 1 => 4,
                _ => 0,
            };
            let mut stream = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, extra, 255];
            let mut writer = MinizWriter::new(stream, miniz_oxide::DataFormat::Raw, way.level);
            for chunk in data.chunks(WRITE) {
                writer.write_all(chunk).expect("memory");
            }
            stream = writer.finish().expect("memory");
            stream.extend_from_slice(&crc32fast::hash(data).to_le_bytes());
            stream.extend_from_slice(&(data.len() as u32).to_le_bytes());
            stream
        }
        Backend::ZlibRs => gzip(data, u32::from(way.level)),
    }
}

/// ArcForge's block writer at `way`, with its header and trailer.
#[cfg(feature = "zlib-rs")]
fn blocks_gzip_way(data: &[u8], way: Way, threads: usize) -> Vec<u8> {
    let extra = match way.level {
        9.. => 2,
        0 | 1 => 4,
        _ => 0,
    };
    let mut writer =
        parallel::ParallelDeflate::with_threads(Vec::new(), way, threads, parallel::BLOCK);
    writer
        .sink_mut()
        .extend_from_slice(&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, extra, 255]);
    for chunk in data.chunks(WRITE) {
        writer.write_all(chunk).expect("memory");
    }
    let (mut stream, crc, size) = writer.finish().expect("memory");
    stream.extend_from_slice(&crc.to_le_bytes());
    stream.extend_from_slice(&size.to_le_bytes());
    stream
}

/// Each way on each file alone, on a TAR on one thread, and on a TAR
/// through the parallel writer; then decoding each by zlib-rs.
#[cfg(feature = "zlib-rs")]
fn ways(arguments: &[String]) -> io::Result<Value> {
    let [folder, tar_path, ..] = arguments else {
        return Err(usage());
    };
    let ways = parse_ways(option(arguments, "--ways").unwrap_or("m1-9,z1-9"))?;
    let runs: usize = option(arguments, "--runs")
        .unwrap_or("3")
        .parse()
        .map_err(io::Error::other)?;
    let most = parallel::default_threads();
    let threads: usize = match option(arguments, "--threads") {
        Some(text) => text.parse().map_err(io::Error::other)?,
        None => most,
    };
    let files = files(Path::new(folder))?;
    let tar = fs::read(tar_path)?;
    let file_bytes: usize = files.iter().map(|(_, data)| data.len()).sum();
    let mut rows = Vec::new();
    for &way in &ways {
        let (compress, streams) = measure(runs, || {
            files
                .iter()
                .map(|(_, data)| deflate_way(data, way))
                .collect::<Vec<_>>()
        });
        let (decompress, decoded) = measure(runs, || {
            streams
                .iter()
                .zip(&files)
                .map(|(stream, (_, data))| inflate(stream, data.len()))
                .collect::<Vec<_>>()
        });
        for ((path, data), back) in files.iter().zip(&decoded) {
            assert!(data == back, "{} did not round-trip", path.display());
        }
        rows.push(json!({
            "input": "files",
            "way": way_name(way),
            "compressed_bytes": streams.iter().map(Vec::len).sum::<usize>(),
            "compress": compress,
            "decompress": decompress,
        }));
        let (compress, stream) = measure(runs, || gzip_way(&tar, way));
        assert!(
            gunzip(&stream, tar.len()) == tar,
            "the TAR did not round-trip"
        );
        rows.push(json!({
            "input": "tar-one-thread",
            "way": way_name(way),
            "compressed_bytes": stream.len(),
            "compress": compress,
        }));
        let (compress, stream) = measure(runs, || blocks_gzip_way(&tar, way, threads));
        let (decompress, decoded) = measure(runs, || gunzip(&stream, tar.len()));
        assert!(decoded == tar, "the TAR did not round-trip");
        rows.push(json!({
            "input": "tar-blocks",
            "way": way_name(way),
            "compressed_bytes": stream.len(),
            "compress": compress,
            "decompress": decompress,
        }));
    }
    Ok(json!({
        "backend": backend(),
        "runs": runs,
        "threads": threads,
        "files": { "path": folder, "count": files.len(), "bytes": file_bytes },
        "tar": { "path": tar_path, "bytes": tar.len() },
        "results": rows,
    }))
}

/// Each way on each file alone, file by file.
#[cfg(feature = "zlib-rs")]
fn each_file(arguments: &[String]) -> io::Result<Value> {
    let [folder, ..] = arguments else {
        return Err(usage());
    };
    let ways = parse_ways(option(arguments, "--ways").unwrap_or("m1,z1,z2"))?;
    let runs: usize = option(arguments, "--runs")
        .unwrap_or("5")
        .parse()
        .map_err(io::Error::other)?;
    let root = Path::new(folder);
    let files = files(root)?;
    let mut rows = Vec::new();
    for (path, data) in &files {
        let mut row = serde_json::Map::new();
        let name = path.strip_prefix(root).unwrap_or(path);
        row.insert("file".into(), json!(name.to_string_lossy()));
        row.insert("bytes".into(), json!(data.len()));
        for &way in &ways {
            let (compress, stream) = measure(runs, || deflate_way(data, way));
            assert!(
                inflate(&stream, data.len()) == *data,
                "{} did not round-trip",
                path.display()
            );
            row.insert(
                way_name(way),
                json!({ "compressed_bytes": stream.len(), "compress": compress }),
            );
        }
        rows.push(Value::Object(row));
    }
    Ok(json!({
        "backend": backend(),
        "runs": runs,
        "files": { "path": folder, "count": files.len() },
        "results": rows,
    }))
}
