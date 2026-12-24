//! Readers ArcForge did not write, for what ArcForge writes: CPython's
//! `zipfile`, `tarfile`, `gzip`, `zlib`, `bz2`, `lzma` and
//! `compression.zstd`, its `json` for the list of an ASAR archive, the `zstd`,
//! `brotli` and `lzip` programs, 7-Zip (`7zz` or `7z`) where it is installed,
//! and the UnRAR program that `ARCFORGE_UNRAR` names. Each runs as a separate
//! process.
//!
//! A missing reader is reported as `unavailable`, and the case's own
//! outcome stays what ArcForge's reading gave, so the harness runs without
//! the programs on a developer's machine. A report is held to more: in CI
//! the run that writes one fails, and `verify-release` refuses it, unless
//! the manifest's `reader_exceptions` names the format and the target.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

use serde::Deserialize;

use super::manifest::sha256;

/// What an independent reader found.
#[derive(Clone, Debug, Deserialize)]
pub(super) struct Reading {
    pub name: String,
    pub version: String,
    pub entries: Vec<ReadEntry>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Ord, PartialOrd)]
pub(super) struct ReadEntry {
    pub path: String,
    pub kind: String,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub sha256: Option<String>,
}

/// How a reader's attempt ended.
#[derive(Clone, Debug)]
pub(super) enum Attempt {
    Read(Reading),
    /// The reader is not on this machine, with what is missing.
    Unavailable(String),
    /// The reader ran and refused the output.
    Refused {
        name: String,
        version: String,
        reason: String,
    },
}

/// Try `readers` in order on `path`, which `password` encrypts. The first
/// one that reads or refuses decides; unavailable ones are skipped and their
/// reasons kept.
pub(super) fn read_with(
    readers: &[String],
    path: &Path,
    password: Option<&str>,
    scratch: &Path,
) -> Attempt {
    let mut missing = Vec::new();
    for reader in readers {
        let attempt = match reader.split_once(':') {
            // CPython's zipfile reads no AES.
            Some(("python", module)) if password.is_none() => python_reader(module, path),
            Some(("tool", program)) => tool_reader(program, path, password, scratch),
            _ => panic!("unknown reader {reader}"),
        };
        match attempt {
            Attempt::Unavailable(reason) => missing.push(reason),
            other => return other,
        }
    }
    Attempt::Unavailable(missing.join("; "))
}

pub(super) fn in_ci() -> bool {
    std::env::var_os("CI").is_some()
}

/// CPython 3: its path and version.
pub(super) fn python() -> Option<&'static (PathBuf, String)> {
    static FOUND: OnceLock<Option<(PathBuf, String)>> = OnceLock::new();
    let found = FOUND.get_or_init(|| {
        ["python3", "python"].iter().find_map(|candidate| {
            let output = Command::new(candidate).arg("--version").output().ok()?;
            let text = String::from_utf8_lossy(&output.stdout).into_owned()
                + &String::from_utf8_lossy(&output.stderr);
            let version = text.trim().strip_prefix("Python 3")?;
            Some((PathBuf::from(candidate), format!("3{version}")))
        })
    });
    if found.is_none() && in_ci() {
        panic!("CPython 3 is required in CI: install it so the independent readers run");
    }
    found.as_ref()
}

/// The variable that names the UnRAR program. It is never looked up on
/// `PATH`, where `unrar` may be another program.
const UNRAR_VARIABLE: &str = "ARCFORGE_UNRAR";

fn unrar() -> Option<PathBuf> {
    std::env::var_os(UNRAR_VARIABLE)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

/// Where a program runs from: its name on `PATH`, for 7-Zip also its
/// usual Windows folder, which the hosted runners do not put on `PATH`,
/// and for UnRAR only [`UNRAR_VARIABLE`].
fn program_path(program: &str) -> Vec<PathBuf> {
    if program == "unrar" {
        return unrar().into_iter().collect();
    }
    let mut candidates = vec![PathBuf::from(program)];
    if program == "7zz" {
        candidates.push(PathBuf::from("7z"));
        if let Some(folder) = std::env::var_os("ProgramFiles") {
            candidates.push(PathBuf::from(folder).join("7-Zip").join("7z.exe"));
        }
    }
    candidates
}

/// A program's path and version, or `None` when it does not run. A path
/// that was set by hand must run: it is a mistake, not a missing program.
pub(super) fn tool(program: &str) -> Option<(PathBuf, String)> {
    let found = program_path(program)
        .into_iter()
        .find_map(|path| Some((path.clone(), version_of(program, &path)?)));
    if let (None, "unrar", Some(path)) = (&found, program, unrar()) {
        panic!(
            "{UNRAR_VARIABLE} names {}, which is not UnRAR",
            path.display()
        );
    }
    found
}

fn version_of(program: &str, path: &Path) -> Option<String> {
    let arguments: &[&str] = match program {
        "7zz" | "unrar" => &[],
        _ => &["--version"],
    };
    let output = Command::new(path).args(arguments).output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    let marker = match program {
        "7zz" => "7-Zip",
        "zstd" => "Zstandard",
        "brotli" => "brotli",
        "lzip" => "lzip",
        "unrar" => "UNRAR",
        _ => "",
    };
    // The first dotted number on the program's banner line.
    let line = text.lines().find(|line| line.contains(marker))?;
    line.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .find(|word| word.contains('.') && word.starts_with(|c: char| c.is_ascii_digit()))
        .map(|word| word.trim_end_matches('.').to_owned())
}

fn run_python(script: &str, arguments: &[&str]) -> Result<Output, Attempt> {
    let Some((python, _)) = python() else {
        return Err(Attempt::Unavailable("CPython 3 is not installed".into()));
    };
    Command::new(python)
        .args(["-I", "-c", script])
        .args(arguments)
        .output()
        .map_err(|error| Attempt::Unavailable(format!("CPython did not start: {error}")))
}

/// Parse a script's report: a reading, or `{"unavailable": reason}`.
fn reading(what: &str, output: &Output) -> Attempt {
    let version = python().map(|found| found.1.clone()).unwrap_or_default();
    if !output.status.success() {
        return Attempt::Refused {
            name: what.into(),
            version,
            reason: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        };
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{what} printed no JSON: {error}"));
    if let Some(reason) = value.get("unavailable").and_then(|value| value.as_str()) {
        return Attempt::Unavailable(format!("{what}: {reason}"));
    }
    Attempt::Read(serde_json::from_value(value).unwrap())
}

/// An lzip decoder in CPython: lzip's framing around a raw LZMA stream,
/// which CPython's `lzma` (liblzma) decodes, with all three fields of the
/// trailer checked: the data's CRC32 and size, and the member's size. Lzip
/// itself is rarely installed.
const LZIP: &str = r#"
def lzip_decompress(data):
    import lzma, struct, zlib
    out, at = bytearray(), 0
    while at < len(data):
        if data[at:at + 4] != b"LZIP" or data[at + 4] != 1:
            raise ValueError("not an lzip member")
        code = data[at + 5]
        size = 1 << (code & 0x1f)
        size -= (size // 16) * ((code >> 5) & 7)
        decoder = lzma.LZMADecompressor(lzma.FORMAT_RAW, filters=[
            {"id": lzma.FILTER_LZMA1, "dict_size": size, "lc": 3, "lp": 0, "pb": 2}])
        chunk = decoder.decompress(data[at + 6:])
        rest = decoder.unused_data
        if not decoder.eof or len(rest) < 20:
            raise ValueError("the lzip member is cut short")
        crc, length, member = struct.unpack("<IQQ", rest[:20])
        end = len(data) - len(rest) + 20
        if zlib.crc32(chunk) != crc or len(chunk) != length or member != end - at:
            raise ValueError("the lzip check failed")
        out += chunk
        at = end
    return bytes(out)
"#;

const ZIPFILE: &str = r#"
import hashlib, json, sys, zipfile
entries = []
with zipfile.ZipFile(sys.argv[1]) as archive:
    damaged = archive.testzip()
    if damaged is not None:
        sys.exit("zipfile: damaged member " + damaged)
    for info in archive.infolist():
        if info.is_dir():
            entries.append({"path": info.filename.rstrip("/"), "kind": "directory"})
        else:
            data = archive.read(info)
            entries.append({"path": info.filename, "kind": "file", "size": len(data),
                            "sha256": hashlib.sha256(data).hexdigest()})
print(json.dumps({"name": "CPython zipfile", "version": sys.version.split()[0], "entries": entries}))
"#;

const TARFILE: &str = r#"
import hashlib, io, json, sys, tarfile
path, wrapper = sys.argv[1], sys.argv[2]
with open(path, "rb") as source:
    data = source.read()
name = "CPython tarfile"
try:
    if wrapper == "zlib":
        import zlib
        data, name = zlib.decompress(data), "CPython zlib and tarfile"
    elif wrapper == "zstd":
        from compression import zstd
        data, name = zstd.decompress(data), "CPython compression.zstd and tarfile"
    elif wrapper == "lzip":
        data, name = lzip_decompress(data), "CPython lzma (lzip framing) and tarfile"
except ImportError as error:
    print(json.dumps({"unavailable": str(error)}))
    sys.exit(0)
modes = {"gzip": "r:gz", "bzip2": "r:bz2", "xz": "r:xz"}
if wrapper in modes:
    name = "CPython " + {"gzip": "gzip", "bzip2": "bz2", "xz": "lzma"}[wrapper] + " and tarfile"
entries = []
with tarfile.open(fileobj=io.BytesIO(data), mode=modes.get(wrapper, "r:")) as archive:
    for member in archive.getmembers():
        path = member.name
        while path.startswith("./"):
            path = path[2:]
        path = path.rstrip("/")
        if path in ("", "."):
            continue
        if member.isdir():
            entries.append({"path": path, "kind": "directory"})
        elif member.issym():
            entries.append({"path": path, "kind": "symlink"})
        elif member.isfile() or member.islnk():
            payload = archive.extractfile(member).read()
            entries.append({"path": path, "kind": "file", "size": len(payload),
                            "sha256": hashlib.sha256(payload).hexdigest()})
        else:
            entries.append({"path": path, "kind": "special"})
print(json.dumps({"name": name, "version": sys.version.split()[0], "entries": entries}))
"#;

const STREAM: &str = r#"
import hashlib, json, sys
path, codec = sys.argv[1], sys.argv[2]
with open(path, "rb") as source:
    data = source.read()
try:
    if codec == "gzip":
        import gzip
        out, name = gzip.decompress(data), "CPython gzip"
    elif codec == "zlib":
        import zlib
        out, name = zlib.decompress(data), "CPython zlib"
    elif codec == "bzip2":
        import bz2
        out, name = bz2.decompress(data), "CPython bz2"
    elif codec == "xz":
        import lzma
        out, name = lzma.decompress(data, format=lzma.FORMAT_XZ), "CPython lzma"
    elif codec == "zstd":
        from compression import zstd
        out, name = zstd.decompress(data), "CPython compression.zstd"
    elif codec == "lzip":
        out, name = lzip_decompress(data), "CPython lzma (lzip framing)"
    else:
        sys.exit("unknown codec " + codec)
except ImportError as error:
    print(json.dumps({"unavailable": str(error)}))
    sys.exit(0)
print(json.dumps({"name": name, "version": sys.version.split()[0], "entries": [
    {"path": "", "kind": "file", "size": len(out), "sha256": hashlib.sha256(out).hexdigest()}]}))
"#;

/// An ASAR reader in CPython: its `json` reads the list, and `hashlib`
/// compares each checksum. `@electron/asar` needs Node.js, which not every
/// machine has; docs/asar.md says what was compared with it.
const ASAR: &str = r#"
import hashlib, json, struct, sys
with open(sys.argv[1], "rb") as source:
    data = source.read()
four, inner, payload, length = struct.unpack("<4I", data[:16])
if four != 4 or payload != inner - 4 or not length <= inner - 8 < length + 4:
    sys.exit("the four lengths do not fit")
if any(data[16 + length:8 + inner]):
    sys.exit("the bytes after the list are not zero")
base, entries = 8 + inner, []
def walk(folder, prefix):
    for name, item in folder["files"].items():
        path = prefix + name
        if "link" in item:
            entries.append({"path": path, "kind": "symlink"})
        elif "files" in item:
            entries.append({"path": path, "kind": "directory"})
            walk(item, path + "/")
        else:
            start = base + int(item["offset"])
            chunk = data[start:start + item["size"]]
            if len(chunk) != item["size"]:
                sys.exit(path + ": the data is cut")
            known = item["integrity"]
            size = known["blockSize"]
            blocks = [chunk[at:at + size] for at in range(0, len(chunk), size)] or [b""]
            if known["algorithm"] != "SHA256" or known["hash"] != hashlib.sha256(chunk).hexdigest() \
                    or known["blocks"] != [hashlib.sha256(block).hexdigest() for block in blocks]:
                sys.exit(path + ": a checksum does not match")
            entries.append({"path": path, "kind": "file", "size": len(chunk), "sha256": known["hash"]})
walk(json.loads(data[16:16 + length]), "")
print(json.dumps({"name": "CPython json (ASAR layout)", "version": sys.version.split()[0], "entries": entries}))
"#;

/// `python:<module>` on `path`. For `tarfile`, the stream around the TAR
/// comes from the file's suffix.
fn python_reader(module: &str, path: &Path) -> Attempt {
    let file = path.to_str().expect("scratch paths are UTF-8");
    let (script, argument, what) = match module {
        "zipfile" => (ZIPFILE, "", "CPython zipfile"),
        "tarfile" => (TARFILE, wrapper_of(path), "CPython tarfile"),
        "asar" => (ASAR, "", "CPython json (ASAR layout)"),
        "gzip" => (STREAM, "gzip", "CPython gzip"),
        "zlib" => (STREAM, "zlib", "CPython zlib"),
        "bz2" => (STREAM, "bzip2", "CPython bz2"),
        "lzma" => (STREAM, "xz", "CPython lzma"),
        "compression.zstd" => (STREAM, "zstd", "CPython compression.zstd"),
        "lzip" => (STREAM, "lzip", "CPython lzma (lzip framing)"),
        other => panic!("unknown CPython reader {other}"),
    };
    let script = format!("{LZIP}{script}");
    match run_python(&script, &[file, argument]) {
        Ok(output) => reading(what, &output),
        Err(attempt) => attempt,
    }
}

/// The stream around a TAR, by suffix.
fn wrapper_of(path: &Path) -> &'static str {
    let name = path.file_name().unwrap().to_string_lossy();
    let suffixes = [
        (".gz", "gzip"),
        (".tgz", "gzip"),
        (".bz2", "bzip2"),
        (".xz", "xz"),
        (".zz", "zlib"),
        (".zst", "zstd"),
        (".br", "brotli"),
        (".lz", "lzip"),
    ];
    suffixes
        .iter()
        .find(|(suffix, _)| name.ends_with(suffix))
        .map_or("none", |(_, wrapper)| wrapper)
}

/// The name a program's reading is reported under.
fn label(program: &str) -> &str {
    match program {
        "7zz" => "7-Zip",
        "zstd" => "Zstandard",
        "unrar" => "UnRAR",
        other => other,
    }
}

/// `tool:<program>`: a stream decoder, or 7-Zip or UnRAR extracting into
/// `scratch`.
fn tool_reader(program: &str, path: &Path, password: Option<&str>, scratch: &Path) -> Attempt {
    let Some((executable, version)) = tool(program) else {
        return Attempt::Unavailable(match program {
            "unrar" => format!("{UNRAR_VARIABLE} names no UnRAR"),
            _ => format!("{program} is not installed"),
        });
    };
    match program {
        "zstd" | "brotli" | "lzip" => {
            let output = Command::new(&executable)
                .args(["-d", "-c"])
                .arg(path)
                .output()
                .expect("the decoder ran a moment ago");
            if !output.status.success() {
                return Attempt::Refused {
                    name: label(program).into(),
                    version,
                    reason: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
                };
            }
            // A TAR inside the stream is read by tarfile after the program
            // decodes it.
            let name = path.file_name().unwrap().to_string_lossy();
            if name.contains(".tar.") {
                let decoded = scratch.join("decoded.tar");
                fs::write(&decoded, &output.stdout).unwrap();
                return match python_reader("tarfile", &decoded) {
                    Attempt::Read(mut reading) => {
                        reading.name = format!("{} and {}", label(program), reading.name);
                        reading.version = format!("{version}; CPython {}", reading.version);
                        Attempt::Read(reading)
                    }
                    other => other,
                };
            }
            Attempt::Read(Reading {
                name: label(program).into(),
                version,
                entries: vec![ReadEntry {
                    path: String::new(),
                    kind: "file".into(),
                    size: Some(output.stdout.len() as u64),
                    sha256: Some(sha256(&output.stdout)),
                }],
            })
        }
        "7zz" => {
            let output_dir = scratch.join("7-zip");
            let output = Command::new(&executable)
                .args(["x", "-y", "-bd", "-bso0"])
                // An empty one answers a password prompt with none.
                .arg(format!("-p{}", password.unwrap_or_default()))
                .arg(format!("-o{}", output_dir.display()))
                .arg(path)
                .output()
                .expect("7-Zip ran a moment ago");
            if !output.status.success() {
                return Attempt::Refused {
                    name: label(program).into(),
                    version,
                    reason: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
                };
            }
            Attempt::Read(Reading {
                name: label(program).into(),
                version,
                entries: tree(&output_dir),
            })
        }
        "unrar" => {
            let output_dir = scratch.join("unrar");
            fs::create_dir(&output_dir).unwrap();
            // `-p-` answers a password prompt with none, and the trailing
            // separator marks the destination as a folder.
            let output = Command::new(&executable)
                .args(["x", "-idq", "-y"])
                .arg(format!("-p{}", password.unwrap_or("-")))
                .arg(path)
                .arg(output_dir.join(""))
                .output()
                .expect("UnRAR ran a moment ago");
            if !output.status.success() {
                return Attempt::Refused {
                    name: label(program).into(),
                    version,
                    reason: format!(
                        "{}: {}",
                        output.status,
                        String::from_utf8_lossy(&output.stderr).trim()
                    ),
                };
            }
            Attempt::Read(Reading {
                name: label(program).into(),
                version,
                entries: tree(&output_dir),
            })
        }
        other => panic!("unknown reader program {other}"),
    }
}

/// Every item under `root`, folders included, with `/` between components.
pub(super) fn tree(root: &Path) -> Vec<ReadEntry> {
    let mut found = Vec::new();
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((folder, prefix)) = stack.pop() {
        let Ok(items) = fs::read_dir(&folder) else {
            continue;
        };
        for item in items {
            let item = item.unwrap();
            let name = format!("{prefix}{}", item.file_name().to_string_lossy());
            let kind = item.file_type().unwrap();
            if kind.is_symlink() {
                found.push(ReadEntry {
                    path: name,
                    kind: "symlink".into(),
                    size: None,
                    sha256: None,
                });
            } else if kind.is_dir() {
                found.push(ReadEntry {
                    path: name.clone(),
                    kind: "directory".into(),
                    size: None,
                    sha256: None,
                });
                stack.push((item.path(), format!("{name}/")));
            } else {
                let bytes = fs::read(item.path()).unwrap();
                found.push(ReadEntry {
                    path: name,
                    kind: "file".into(),
                    size: Some(bytes.len() as u64),
                    sha256: Some(sha256(&bytes)),
                });
            }
        }
    }
    found.sort();
    found
}
