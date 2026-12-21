//! Three independent readers check what ArcForge writes, and ArcForge reads
//! what they write: GNU tar, bsdtar and Python's `tarfile`. Each runs where
//! it is installed; in CI a missing reader fails the test.

#![cfg(unix)]

use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use super::super::super::{
    CancellationToken, ExtractionLimits, ExtractionSelection, ExtractionStatus, extract_archive,
};
use super::fixtures::{Folder, bsdtar, gnu_tar, open, tree};

/// GNU tar and bsdtar, each where installed, with whether it is GNU tar.
fn tars() -> Vec<(std::path::PathBuf, bool)> {
    let mut found = Vec::new();
    if let Some(tar) = gnu_tar() {
        found.push((tar, true));
    }
    if let Some(tar) = bsdtar() {
        found.push((tar, false));
    }
    found
}

/// A tree with what TAR variants differ on: long and non-ASCII names, a
/// symbolic link, a hard link, an empty folder and a sparse file.
pub(super) fn source_tree(root: &Path) {
    let long = root.join(format!("{}/{}", "deep".repeat(30), "n".repeat(120)));
    fs::create_dir_all(long.parent().unwrap()).unwrap();
    fs::write(&long, b"long name").unwrap();
    fs::write(root.join("plain.txt"), b"plain\n").unwrap();
    fs::write(root.join("Привет – ünïcode.txt"), b"unicode").unwrap();
    fs::create_dir(root.join("empty")).unwrap();
    std::os::unix::fs::symlink("plain.txt", root.join("link")).unwrap();
    fs::hard_link(root.join("plain.txt"), root.join("hard.txt")).unwrap();
    let mut sparse = fs::File::create(root.join("sparse.bin")).unwrap();
    sparse.seek(SeekFrom::Start(1 << 20)).unwrap();
    sparse.write_all(b"middle").unwrap();
    sparse.set_len(4 << 20).unwrap();
}

/// Check that `file` under `root` came out with mode 0640, `days` with 0750,
/// and `file` with the sample's time: 1,700,000,000 seconds and `micros`
/// microseconds. Microseconds, since not every file system keeps more.
fn assert_promised(root: &Path, file: &str, micros: u32, name: &str) {
    let metadata = fs::metadata(root.join(file)).unwrap();
    assert_eq!(metadata.permissions().mode() & 0o7777, 0o640, "{name}");
    let days = fs::metadata(root.join("days")).unwrap();
    assert_eq!(days.permissions().mode() & 0o7777, 0o750, "{name}");
    let modified = metadata
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    assert_eq!(modified.as_secs(), 1_700_000_000, "{name}");
    assert_eq!(modified.subsec_micros(), micros, "{name}");
}

/// The name in `sample()` that USTAR cannot hold, so a PAX member has an
/// extended header with the exact time.
const UNICODE: &str = "Привет, мир.txt";

/// A file's modification time since 1970, at the source filesystem's precision.
fn modified_since_epoch(path: &Path) -> std::time::Duration {
    fs::metadata(path)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
}

/// A command for GNU tar or bsdtar. bsdtar converts names and owner names
/// to the locale's character set and refuses UTF-8 in the POSIX locale,
/// which a bare container or CI step may have; on macOS it would add
/// AppleDouble `._` members for metadata.
fn tar_command(tar: &Path) -> Command {
    let mut command = Command::new(tar);
    command.env("COPYFILE_DISABLE", "1").env(
        "LC_ALL",
        if cfg!(target_os = "macos") {
            "en_US.UTF-8"
        } else {
            "C.UTF-8"
        },
    );
    command
}

fn run(command: &mut Command) -> bool {
    match command.output() {
        Ok(output) if output.status.success() => true,
        Ok(output) => {
            eprintln!(
                "{command:?} failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            false
        }
        Err(error) => {
            eprintln!("{command:?} did not start: {error}");
            false
        }
    }
}

#[test]
fn archives_from_gnu_tar_and_bsdtar_extract_to_the_same_tree() {
    for (tar, gnu) in tars() {
        archives_from_the_tar_extract_to_the_same_tree(&tar, gnu);
    }
}

fn archives_from_the_tar_extract_to_the_same_tree(tar: &Path, gnu: bool) {
    let folder = Folder::new();
    let source = folder.path("source");
    fs::create_dir(&source).unwrap();
    source_tree(&source);
    let expected = tree(&source);
    let mut cases: Vec<(&str, Vec<&str>, &str)> = if gnu {
        vec![
            ("gnu.tar", vec!["--format=gnu", "-S"], "tar-gnu"),
            ("posix.tar", vec!["--format=posix", "-S"], "tar-pax"),
            (
                "posix10.tar",
                vec!["--format=posix", "-S", "--sparse-version=1.0"],
                "tar-pax",
            ),
            ("posix.tar.gz", vec!["--format=posix", "-z"], "tar-pax"),
            ("gnu.tar.xz", vec!["--format=gnu", "-J"], "tar-gnu"),
            ("gnu.tar.bz2", vec!["--format=gnu", "-j"], "tar-gnu"),
        ]
    } else {
        vec![
            ("pax.tar", vec!["--format=pax"], "tar-pax"),
            ("gnutar.tar", vec!["--format=gnutar"], "tar-gnu"),
            ("pax.tgz", vec!["--format=pax", "-z"], "tar-pax"),
            ("pax.tar.xz", vec!["--format=pax", "-J"], "tar-pax"),
        ]
    };
    // GNU tar runs the zstd program; bsdtar decodes Zstandard itself.
    if !gnu || run(Command::new("zstd").arg("--version")) {
        cases.push(if gnu {
            ("posix.tar.zst", vec!["--format=posix", "--zstd"], "tar-pax")
        } else {
            ("pax.tar.zst", vec!["--format=pax", "--zstd"], "tar-pax")
        });
    }
    for (name, options, format) in cases {
        let archive = folder.path(name);
        let mut command = tar_command(tar);
        command
            .arg("-cf")
            .arg(&archive)
            .args(&options)
            .arg("-C")
            .arg(&source)
            .arg(".");
        assert!(run(&mut command), "{tar:?} {name}");
        let snapshot = open(&archive).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(snapshot.capabilities().format.id, format, "{name}");
        let output = folder.path(&format!("{name}-out"));
        let report = extract_archive(
            &snapshot,
            &ExtractionSelection::All,
            &output,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(report.status, ExtractionStatus::Completed, "{name}");
        assert_eq!(tree(&output), expected, "{name}");
    }
}

/// Warnings a reader may print about records it does not interpret, which
/// a save keeps on purpose.
fn allowed_warning(line: &str) -> bool {
    line.is_empty() || line.contains("Ignoring unknown extended header keyword")
}

/// List `archive` with `tar` and extract it into `output` with `extra`
/// options; the reader must succeed and warn about nothing but unknown
/// records.
fn read_with(tar: &Path, archive: &Path, output: &Path, extra: &[&str]) {
    let name = archive.display();
    let listed = tar_command(tar).arg("-tvf").arg(archive).output().unwrap();
    let stderr = String::from_utf8_lossy(&listed.stderr);
    assert!(listed.status.success(), "{tar:?} -tvf {name}: {stderr}");
    assert!(
        stderr.lines().all(allowed_warning),
        "{tar:?} -tvf {name}: {stderr}"
    );
    fs::create_dir_all(output).unwrap();
    let extracted = tar_command(tar)
        .args(extra)
        .arg("-xpf")
        .arg(archive)
        .arg("-C")
        .arg(output)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&extracted.stderr);
    assert!(extracted.status.success(), "{tar:?} -xpf {name}: {stderr}");
    assert!(
        stderr.lines().all(allowed_warning),
        "{tar:?} -xpf {name}: {stderr}"
    );
}

/// Python's reading of a TAR: the global PAX records, and each member's
/// name, type, sizes, owners, PAX records, sparse map and the SHA-256 of
/// its data, sparse holes included.
const TARFILE: &str = r#"
import hashlib, json, sys, tarfile

def text(value):
    # Binary PAX values (extended attributes) come as surrogate escapes.
    return value.encode("utf-8", "surrogateescape").decode("utf-8", "backslashreplace")

with tarfile.open(sys.argv[1]) as archive:
    members = []
    for member in archive.getmembers():
        digest = None
        if member.isfile():
            digest = hashlib.sha256(archive.extractfile(member).read()).hexdigest()
        members.append({
            "name": text(member.name),
            "type": member.type.decode("latin-1"),
            "size": member.size,
            "uid": member.uid,
            "gid": member.gid,
            "uname": member.uname,
            "gname": member.gname,
            "pax": {key: text(value) for key, value in member.pax_headers.items()},
            # An old GNU header's unused map slots read as (0, 0).
            "sparse": member.sparse and [s for s in member.sparse if s != (0, 0)],
            "sha256": digest,
            "mtime": member.mtime,
        })
    pax = {key: text(value) for key, value in archive.pax_headers.items()}
    print(json.dumps({"global": pax, "members": members}))
"#;

/// The TAR in `archive`, read by Python. Python reads gzip, bzip2 and XZ
/// itself; a Zstandard or other stream is decoded first, as only Python
/// 3.14 reads Zstandard and the stream is checked by both tars anyway.
fn tarfile(archive: &Path) -> Option<serde_json::Value> {
    let python = super::fixtures::python3()?;
    let name = archive.to_string_lossy();
    let path = if name.ends_with(".zst") {
        use super::super::super::stream::{DecodeBudget, StreamFormat, decode};
        let bytes = fs::read(archive).unwrap();
        let cancel = CancellationToken::new();
        let mut tar = Vec::new();
        decode(
            StreamFormat::Zstd,
            &mut bytes.as_slice(),
            &mut tar,
            &DecodeBudget {
                max_output: u64::MAX,
                output_limit: "test output",
                max_input: bytes.len() as u64,
                input_limit: "test input",
                deadline: None,
                time_limit: "test time",
                cancel: &cancel,
                memory: crate::archive::DecoderMemory::Available,
                recorded_size: None,
            },
            &mut |_| {},
        )
        .unwrap();
        let decoded = archive.with_extension("decoded.tar");
        fs::write(&decoded, tar).unwrap();
        decoded
    } else {
        archive.to_path_buf()
    };
    let output = Command::new(python)
        .args(["-I", "-c", TARFILE])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "tarfile {name}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Some(serde_json::from_slice(&output.stdout).unwrap())
}

/// Two trees: first their names, so a difference reads, then their data.
fn assert_same_tree(found: &[(String, Vec<u8>)], expected: &[(String, Vec<u8>)], label: &str) {
    let names =
        |tree: &[(String, Vec<u8>)]| tree.iter().map(|item| item.0.clone()).collect::<Vec<_>>();
    assert_eq!(names(found), names(expected), "{label}");
    for (found, expected) in found.iter().zip(expected) {
        assert!(found.1 == expected.1, "{label}: {} differs", found.0);
    }
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Python must find each file of `expected`, under `prefix`, with its data.
fn assert_tarfile_files(archive: &Path, prefix: &str, expected: &[(String, Vec<u8>)]) {
    let Some(read) = tarfile(archive) else {
        return;
    };
    let members = read["members"].as_array().unwrap();
    for (name, data) in expected {
        if name.ends_with('/') || name.ends_with(" ->") {
            continue;
        }
        let path = format!("{prefix}{name}");
        let member = members
            .iter()
            .find(|member| member["name"] == path.as_str())
            .unwrap_or_else(|| panic!("tarfile {}: no {path}", archive.display()));
        assert_eq!(member["sha256"], sha256(data).as_str(), "tarfile {path}");
    }
}

/// A TAR.GZ of many Deflate blocks, which the gzip writer compresses on
/// several threads and joins into one member: `gzip -t`, Python's `gzip`
/// module and both tars must read it, and each must find the TAR that
/// flate2 decodes from it.
#[test]
fn a_tar_gz_compressed_in_blocks_reads_with_gzip_python_and_both_tars() {
    use super::super::super::StreamLimits;
    use super::super::super::create_archive;
    use super::super::super::stream::StreamFormat;
    use super::super::TarVariant;
    use super::write::{plan, tar_options};

    let source = Folder::new();
    let root = source.path("blocks");
    fs::create_dir_all(&root).unwrap();
    // Text that repeats within and across files, and a file that does not
    // compress: about 1.5 MiB, twelve blocks of 128 KiB.
    for index in 0..12_u32 {
        let text: String = (0..4_000_u32)
            .map(|line| format!("{index}: line {} of the notes\n", line * 7 % 991))
            .collect();
        fs::write(root.join(format!("notes{index}.txt")), text).unwrap();
    }
    let noise: Vec<u8> = (0..300_000_u32)
        .map(|value| (value.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    fs::write(root.join("noise.bin"), noise).unwrap();
    let folder = Folder::new();
    let archive = folder.path("blocks.tar.gz");
    create_archive(
        &plan(std::slice::from_ref(&root)),
        &archive,
        &tar_options(TarVariant::Pax, Some(StreamFormat::Gzip)),
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let mut tar = Vec::new();
    std::io::Read::read_to_end(
        &mut flate2::read::GzDecoder::new(fs::File::open(&archive).unwrap()),
        &mut tar,
    )
    .unwrap();
    assert!(tar.len() > 11 * 128 * 1024, "{}", tar.len());

    if let Some(gzip) = super::fixtures::gzip() {
        assert!(run(Command::new(gzip).arg("-t").arg(&archive)), "gzip -t");
    }
    if let Some(python) = super::fixtures::python3() {
        let output = Command::new(python)
            .args([
                "-I",
                "-c",
                "import gzip, hashlib, sys\n\
                 data = gzip.decompress(open(sys.argv[1], 'rb').read())\n\
                 print(len(data), hashlib.sha256(data).hexdigest())",
            ])
            .arg(&archive)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            format!("{} {}", tar.len(), sha256(&tar))
        );
    }
    for (reader, gnu) in tars() {
        let output = folder.path(if gnu { "gnu" } else { "bsd" });
        read_with(&reader, &archive, &output, &[]);
        assert_same_tree(
            &tree(&output.join("blocks")),
            &tree(&root),
            &format!("{reader:?}"),
        );
    }
}

#[test]
fn archives_arcforge_writes_and_saves_extract_with_gnu_tar_and_bsdtar() {
    use std::collections::BTreeSet;
    use std::sync::Arc;

    use super::super::super::stream::StreamFormat;
    use super::super::super::{
        ArchiveEdits, NO_STAGED_FILES, Renames, SaveTarget, StreamLimits, Utf8Conversions,
        create_archive, save_archive,
    };
    use super::super::TarVariant;
    use super::write::{plan, sample, tar_options};

    let tars = tars();
    let short_folder = Folder::new();
    let short = sample(&short_folder, false);
    let long_folder = Folder::new();
    let long = sample(&long_folder, true);
    // Modes the reader must restore with -p; sample() gives readings.csv a
    // time with a fraction of a second, which its USTAR header drops.
    for root in [&short, &long] {
        fs::set_permissions(root.join("readings.csv"), fs::Permissions::from_mode(0o640)).unwrap();
        fs::set_permissions(root.join("days"), fs::Permissions::from_mode(0o750)).unwrap();
        // Just below a microsecond boundary. Python's tarfile rounds this
        // PAX timestamp up to the next microsecond in its floating-point view.
        fs::File::options()
            .write(true)
            .open(root.join(UNICODE))
            .unwrap()
            .set_modified(
                std::time::UNIX_EPOCH + std::time::Duration::new(1_797_768_836, 218_855_999),
            )
            .unwrap();
    }
    let folder = Folder::new();
    let conversions = Utf8Conversions::new();
    // Each writer path: a new archive, then a rename saved into a copy. The
    // rename takes each variant's way of storing a long name: the USTAR
    // prefix field, a GNU long-name record, a PAX path record. The
    // compressed saves write their stream again.
    // No character with a decomposed form: bsdtar on macOS writes names
    // in NFD.
    let ustar_name = format!("{}.csv", "u".repeat(90));
    let gnu_name = format!("{}.csv", "g".repeat(150));
    let pax_name = format!("Отчет – {}.csv", "ж".repeat(80));
    let cases = [
        (TarVariant::Ustar, None, &short, &ustar_name),
        (TarVariant::Pax, None, &long, &pax_name),
        (TarVariant::Gnu, None, &long, &gnu_name),
        (TarVariant::Pax, Some(StreamFormat::Gzip), &long, &pax_name),
        (TarVariant::Gnu, Some(StreamFormat::Xz), &long, &gnu_name),
        (TarVariant::Pax, Some(StreamFormat::Bzip2), &long, &pax_name),
        (TarVariant::Pax, Some(StreamFormat::Zstd), &long, &pax_name),
    ];
    for (variant, compression, source, renamed_to) in cases {
        let options = tar_options(variant, compression);
        let name = format!("{}.{}", variant.id(), options.format.extension());
        let archive = folder.path(&name);
        create_archive(
            &plan(std::slice::from_ref(source)),
            &archive,
            &options,
            &StreamLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_or_else(|_| panic!("{name}: failed to create the interoperable archive"));
        let created = open(&archive).unwrap();
        let id = created
            .entries
            .iter()
            .find(|entry| entry.name.display == "Field Notes/readings.csv")
            .unwrap()
            .id;
        let saved = folder.path(&format!("saved-{name}"));
        save_archive(
            &created,
            ArchiveEdits {
                removed: &BTreeSet::new(),
                renamed: &Renames::from([(
                    id,
                    Arc::<str>::from(format!("Field Notes/{renamed_to}")),
                )]),
                utf8: &conversions,
                archive_comment: None,
                new_folders: &super::super::super::editing::NO_NEW_FOLDERS,
                files: &NO_STAGED_FILES,
            },
            SaveTarget::NewFile(&saved),
            &StreamLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap_or_else(|error| panic!("{name}: saving a rename: {error}"));
        let mut renamed_tree = tree(source);
        for item in &mut renamed_tree {
            if item.0 == "readings.csv" {
                item.0.clone_from(renamed_to);
            }
        }
        renamed_tree.sort();
        for (written, expected, file) in [
            (&archive, tree(source), "readings.csv"),
            (&saved, renamed_tree, renamed_to.as_str()),
        ] {
            let label = written.file_name().unwrap().to_string_lossy().into_owned();
            assert_tarfile_files(written, "Field Notes/", &expected);
            for (tar, gnu) in &tars {
                // GNU tar runs the zstd program; bsdtar decodes it itself.
                if *gnu
                    && compression == Some(StreamFormat::Zstd)
                    && !run(Command::new("zstd").arg("--version"))
                {
                    assert!(std::env::var_os("CI").is_none(), "zstd is required in CI");
                    continue;
                }
                let output = folder.path(&format!("{label}-{}", if *gnu { "gnu" } else { "bsd" }));
                read_with(tar, written, &output, &[]);
                let root = output.join("Field Notes");
                assert_same_tree(&tree(&root), &expected, &format!("{tar:?} {label}"));
                // The promised metadata: modes, and the time to the second
                // where USTAR holds the member.
                assert_promised(&root, file, 0, &label);
                // PAX keeps the exact time in the extended header that a
                // name outside ASCII needs.
                if variant == TarVariant::Pax {
                    assert_eq!(
                        modified_since_epoch(&root.join(UNICODE)).as_micros(),
                        modified_since_epoch(&source.join(UNICODE)).as_micros(),
                        "{label}"
                    );
                }
            }
            if variant == TarVariant::Pax
                && let Some(read) = tarfile(written)
            {
                let member = |name: &str| {
                    read["members"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|member| member["name"] == format!("Field Notes/{name}").as_str())
                        .unwrap_or_else(|| panic!("tarfile {label}: no {name}"))
                };
                let mtime = |name: &str| member(name)["mtime"].as_f64().unwrap();
                assert_eq!(mtime(file), 1_700_000_000.0, "tarfile {label}");
                let time = modified_since_epoch(&source.join(UNICODE));
                // Check the exact decimal PAX field separately. For Python's
                // float, compare full seconds without truncating to micros first.
                let exact = format!("{}.{:09}", time.as_secs(), time.subsec_nanos());
                assert_eq!(
                    member(UNICODE)["pax"]["mtime"],
                    exact.trim_end_matches('0').trim_end_matches('.'),
                    "tarfile {label}"
                );
                assert!(
                    (mtime(UNICODE) - time.as_secs_f64()).abs() < 1e-6,
                    "tarfile {label}: {} against {exact}",
                    mtime(UNICODE)
                );
            }
        }
    }

    // An archive each tar wrote, saved with a rename and a deletion.
    for (tar, gnu) in &tars {
        let written = folder.path(&format!("system-{gnu}.tar.gz"));
        let mut command = tar_command(tar);
        command.arg("-czf").arg(&written);
        if *gnu {
            command.args(["--format=posix", "--pax-option=ARCFORGE.note=kept"]);
        } else {
            command.arg("--format=pax");
        }
        command
            .arg("-C")
            .arg(long.parent().unwrap())
            .arg("Field Notes");
        assert!(run(&mut command));
        let source = open(&written).unwrap();
        let find = |name: &str| {
            source
                .entries
                .iter()
                .find(|entry| entry.name.display == name)
                .unwrap_or_else(|| panic!("no {name}"))
                .id
        };
        let removed = BTreeSet::from([find("Field Notes/days/noise.bin")]);
        let renamed = Renames::from([(
            find("Field Notes/readings.csv"),
            Arc::<str>::from("Field Notes/renamed readings.csv"),
        )]);
        let saved_path = folder.path(&format!("saved-system-{gnu}.tar.gz"));
        let saved = save_archive(
            &source,
            ArchiveEdits {
                removed: &removed,
                renamed: &renamed,
                utf8: &conversions,
                archive_comment: None,
                new_folders: &super::super::super::editing::NO_NEW_FOLDERS,
                files: &NO_STAGED_FILES,
            },
            SaveTarget::NewFile(&saved_path),
            &StreamLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        if *gnu {
            let entry = saved
                .snapshot
                .entries
                .iter()
                .find(|entry| entry.name.display == "Field Notes/renamed readings.csv")
                .unwrap();
            // GNU tar writes the option as a global record: the save keeps
            // the global header, which still applies to the member.
            let details =
                super::super::super::entry_properties(&saved.snapshot, entry).format_details;
            assert!(
                details
                    .iter()
                    .any(|detail| detail.label == "PAX global records"),
                "{details:?}"
            );
            if let Some(read) = tarfile(&saved_path) {
                assert_eq!(read["global"]["ARCFORGE.note"], "kept");
            }
        }
        let mut expected = tree(&long);
        expected.retain(|(name, _)| name != "days/noise.bin");
        for item in &mut expected {
            if item.0 == "readings.csv" {
                item.0 = "renamed readings.csv".into();
            }
        }
        expected.sort();
        for (reader, reader_gnu) in &tars {
            let output = folder.path(&format!("saved-system-{gnu}-{reader_gnu}"));
            read_with(reader, &saved_path, &output, &[]);
            // The tar wrote PAX, so the renamed file keeps its fraction.
            assert_promised(
                &output.join("Field Notes"),
                "renamed readings.csv",
                123_456,
                "saved",
            );
            assert_eq!(tree(&output.join("Field Notes")), expected, "{reader:?}");
        }
        assert_tarfile_files(&saved_path, "Field Notes/", &expected);
    }
}

/// A PAX archive with everything a save promises to keep, and an old GNU
/// sparse member: a global header with a record nobody interprets, owner
/// names and IDs, extended attributes, ACLs, access and change times, a
/// private record, and sparse files in PAX 0.1 and 1.0 form. Each sparse
/// map ends with an empty segment at the file's size, as GNU tar writes
/// it: GNU tar extends a file to its last segment only.
fn promised_archives() -> (Vec<u8>, Vec<u8>) {
    use super::super::pax::PaxRecord;
    use super::fixtures::{Header, Magic, Raw};

    let stored = [vec![b'a'; 512], vec![b'b'; 512]].concat();
    let mut raw = Raw::default();
    raw.pax(b'g', &[PaxRecord::new("ARCFORGE.global", "kept")]);
    raw.pax(
        b'x',
        &[
            PaxRecord::new("uname", "алиса"),
            PaxRecord::new("gname", "staff"),
            PaxRecord::new("uid", "4242"),
            PaxRecord::new("gid", "2424"),
            PaxRecord::new("SCHILY.xattr.user.tag", "blue"),
            PaxRecord::new(
                "SCHILY.acl.access",
                "user::rw-,user:1001:r--,group::r--,mask::r--,other::---",
            ),
            PaxRecord::new("atime", "1700000001.25"),
            PaxRecord::new("ctime", "1700000002.5"),
            PaxRecord::new("VENDOR.private", "kept as is"),
        ],
    )
    .file(Magic::Ustar, "attrs.txt", b"attributes\n");
    raw.pax(
        b'x',
        &[
            PaxRecord::new("GNU.sparse.size", "8192"),
            PaxRecord::new("GNU.sparse.numblocks", "3"),
            PaxRecord::new("GNU.sparse.map", "1024,512,4096,512,8192,0"),
            PaxRecord::new("GNU.sparse.name", "pax01.bin"),
        ],
    )
    .file(Magic::Ustar, "GNUSparseFile.1/pax01.bin", &stored);
    let mut data = b"3\n1024\n512\n4096\n512\n8192\n0\n".to_vec();
    data.resize(512, 0);
    data.extend(&stored);
    raw.pax(
        b'x',
        &[
            PaxRecord::new("GNU.sparse.major", "1"),
            PaxRecord::new("GNU.sparse.minor", "0"),
            PaxRecord::new("GNU.sparse.name", "pax10.bin"),
            PaxRecord::new("GNU.sparse.realsize", "8192"),
        ],
    )
    .file(Magic::Ustar, "GNUSparseFile.1/pax10.bin", &data);
    raw.file(Magic::Ustar, "plain.txt", b"plain\n");
    let pax = raw.end();

    let sparse = Header::new(Magic::Gnu, b"sparse.bin", b'S', 1024)
        .octal(386, 12, 1024)
        .octal(398, 12, 512)
        .octal(410, 12, 4096)
        .octal(422, 12, 512)
        .octal(434, 12, 8192)
        .octal(446, 12, 0)
        .octal(483, 12, 8192);
    let mut raw = Raw::default();
    raw.header(&sparse).data(&stored);
    raw.file(Magic::Gnu, "plain.txt", b"plain\n");
    (pax, raw.end())
}

fn expanded_sparse() -> Vec<u8> {
    let mut expected = vec![0_u8; 8192];
    expected[1024..1536].fill(b'a');
    expected[4096..4608].fill(b'b');
    expected
}

/// Python's account of the member `name` in `read`.
fn member<'a>(read: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    read["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|member| member["name"] == name)
        .unwrap_or_else(|| panic!("tarfile: no {name} in {read}"))
}

#[test]
fn promised_metadata_reads_back_after_a_save_with_every_reader() {
    use std::collections::BTreeSet;
    use std::sync::Arc;

    use super::super::super::{
        ArchiveEdits, NO_STAGED_FILES, Renames, SaveTarget, StreamLimits, Utf8Conversions,
        save_archive,
    };

    let tars = tars();
    let (pax, gnu) = promised_archives();
    let folder = Folder::new();
    let conversions = Utf8Conversions::new();
    let sparse_map = serde_json::json!([[1024, 512], [4096, 512], [8192, 0]]);
    let expanded = sha256(&expanded_sparse());
    let gzip = {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&pax).unwrap();
        encoder.finish().unwrap()
    };
    for (name, bytes) in [
        ("promised.tar", pax.clone()),
        ("promised.tar.gz", gzip),
        ("old-gnu.tar", gnu),
    ] {
        let path = folder.write(name, &bytes);
        let source = open(&path).unwrap();
        // The plain file is renamed, so every promised member is copied
        // through a save that rewrote another member's header.
        let plain = source
            .entries
            .iter()
            .find(|entry| entry.name.display == "plain.txt")
            .unwrap()
            .id;
        let saved = folder.path(&format!("saved-{name}"));
        save_archive(
            &source,
            ArchiveEdits {
                removed: &BTreeSet::new(),
                renamed: &Renames::from([(plain, Arc::<str>::from("renamed plain.txt"))]),
                utf8: &conversions,
                archive_comment: None,
                new_folders: &super::super::super::editing::NO_NEW_FOLDERS,
                files: &NO_STAGED_FILES,
            },
            SaveTarget::NewFile(&saved),
            &StreamLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        if let Some(read) = tarfile(&saved) {
            assert_eq!(
                member(&read, "renamed plain.txt")["sha256"],
                sha256(b"plain\n")
            );
            if name.starts_with("old-gnu") {
                let sparse = member(&read, "sparse.bin");
                assert_eq!(sparse["sparse"], sparse_map, "{name}");
                assert_eq!(sparse["sha256"], expanded.as_str(), "{name}");
            } else {
                assert_eq!(read["global"]["ARCFORGE.global"], "kept", "{name}");
                let attrs = member(&read, "attrs.txt");
                for (key, value) in [
                    ("SCHILY.xattr.user.tag", "blue"),
                    (
                        "SCHILY.acl.access",
                        "user::rw-,user:1001:r--,group::r--,mask::r--,other::---",
                    ),
                    ("atime", "1700000001.25"),
                    ("ctime", "1700000002.5"),
                    ("VENDOR.private", "kept as is"),
                    ("ARCFORGE.global", "kept"),
                ] {
                    assert_eq!(attrs["pax"][key], value, "{name}: {key}");
                }
                assert_eq!(
                    (
                        &attrs["uid"],
                        &attrs["gid"],
                        &attrs["uname"],
                        &attrs["gname"]
                    ),
                    (
                        &serde_json::json!(4242),
                        &serde_json::json!(2424),
                        &serde_json::json!("алиса"),
                        &serde_json::json!("staff")
                    ),
                    "{name}"
                );
                for sparse in ["pax01.bin", "pax10.bin"] {
                    let sparse = member(&read, sparse);
                    assert_eq!(sparse["sparse"], sparse_map, "{name}");
                    assert_eq!(sparse["sha256"], expanded.as_str(), "{name}");
                }
            }
        }
        for (tar, gnu) in &tars {
            let output = folder.path(&format!("{name}-{gnu}"));
            // Restore extended attributes and ACLs where the system keeps
            // POSIX ACLs; macOS has neither user.* namespaces nor POSIX
            // ACLs, so there the files and sparse holes are checked.
            let extra: &[&str] = if cfg!(target_os = "linux") {
                if *gnu {
                    &["--xattrs", "--xattrs-include=*", "--acls"]
                } else {
                    &["--xattrs", "--acls"]
                }
            } else {
                &[]
            };
            read_with(tar, &saved, &output, extra);
            assert_eq!(
                fs::read(output.join("renamed plain.txt")).unwrap(),
                b"plain\n"
            );
            let sparse: &[&str] = if name.starts_with("old-gnu") {
                &["sparse.bin"]
            } else {
                &["pax01.bin", "pax10.bin"]
            };
            for file in sparse {
                assert_eq!(
                    fs::read(output.join(file)).unwrap(),
                    expanded_sparse(),
                    "{tar:?} {name}: {file}"
                );
            }
            #[cfg(target_os = "linux")]
            if !name.starts_with("old-gnu") {
                linux::assert_xattr_and_acl(&output.join("attrs.txt"), &format!("{tar:?} {name}"));
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::path::Path;
    use std::process::Command;

    /// The extended attribute and the named user's ACL entry the archive
    /// records, read from the extracted file. The ACL is the
    /// `system.posix_acl_access` attribute: a version, then entries of a
    /// tag, permissions and an ID.
    const READ: &str = r#"
import os, struct, sys
path = sys.argv[1]
print(os.getxattr(path, "user.tag").decode())
acl = os.getxattr(path, "system.posix_acl_access")
entries = []
for at in range(4, len(acl), 8):
    tag, perm, ident = struct.unpack("<HHI", acl[at:at + 8])
    if tag == 2:
        entries.append(f"user:{ident}:{perm}")
print(",".join(entries))
"#;

    pub(super) fn assert_xattr_and_acl(path: &Path, label: &str) {
        let Some(python) = super::super::fixtures::python3() else {
            return;
        };
        let output = Command::new(python)
            .args(["-I", "-c", READ])
            .arg(path)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{label}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        // The named user 1001 may read (4).
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "blue\nuser:1001:4\n",
            "{label}"
        );
    }
}
