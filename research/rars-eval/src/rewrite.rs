//! Editing: rars deletes and renames by writing the archive again. Does the
//! result read back, does the source stay as it was, does encryption
//! survive, and does rars refuse what it cannot preserve?

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use rars::{ArchiveReadOptions, ArchiveReader, RewriteStaging};
use serde::Serialize;

use crate::corpus::{cache_dir, root};
use crate::read::describe;
use crate::util::{Result, fresh_dir, sha256_file};
use crate::{Outcome, Tools, Verdict, compare, source, write};

#[derive(Serialize)]
pub struct Row {
    pub id: &'static str,
    pub source: String,
    pub mode: &'static str,
    pub expectation: &'static str,
    /// edited, refused (before writing) or failed.
    pub outcome: &'static str,
    pub observed: String,
    /// Official UnRAR extracting the edited archive, against the source tree
    /// with the edit applied.
    pub verified_by_unrar: Option<Verdict>,
    /// For an encrypted source: does UnRAR still need the password?
    pub encryption_kept: Option<bool>,
    /// UnRAR's per-member fields other than packed size, ratio and
    /// compression, against the source's with the edit applied.
    pub members_kept: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub member_differences: Vec<String>,
    /// Archive properties as rars reads them: solid, recovery record,
    /// quick open, BLAKE2, encrypted headers, comment, lock.
    pub properties_before: BTreeSet<String>,
    pub properties_after: BTreeSet<String>,
    pub source_unchanged: bool,
    pub no_output_on_failure: bool,
    pub pass: bool,
    pub listed_as: Option<String>,
    pub ms: u128,
}

/// Archive-level properties, read with rars.
fn properties(path: &Path, password: Option<&str>) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let options = ArchiveReadOptions::with_optional_password(password.map(str::as_bytes));
    let Ok(archive) = ArchiveReader::read_path_with_options(path, options) else {
        found.insert("unreadable".into());
        return found;
    };
    if let rars::Archive::Rar50Plus(indexed) = &archive {
        let main = &indexed.main;
        let mut add = |present: bool, name: &str| {
            if present {
                found.insert(name.to_string());
            }
        };
        add(main.is_solid(), "solid");
        add(main.is_locked(), "locked");
        add(main.encrypted_headers, "encrypted headers");
        add(main.has_recovery_record(), "recovery record");
        add(
            main.locator()
                .is_some_and(|locator| locator.quick_open_offset.is_some_and(|offset| offset != 0)),
            "quick open",
        );
        add(indexed.files().any(|file| file.hash.is_some()), "BLAKE2");
        add(
            indexed.blocks.iter().any(|block| matches!(block, rars::rar50::Block::Service(service) if service.name == b"CMT")),
            "comment",
        );
    }
    found
}

/// UnRAR's technical listing of each member, without the fields a new
/// compression run changes.
fn members(
    unrar: &crate::util::Tool,
    path: &Path,
    password: Option<&str>,
) -> Result<BTreeMap<String, Vec<String>>> {
    let password = match password {
        Some(password) => format!("-p{password}"),
        None => "-p-".into(),
    };
    let run = unrar.run(
        &[OsStr::new("lta"), OsStr::new(&password), path.as_os_str()],
        None,
    )?;
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut current = None;
    for line in run.stdout.lines().map(str::trim) {
        let Some((key, value)) = line.split_once(": ") else {
            continue;
        };
        match key {
            "Name" => {
                current = Some(value.to_string());
                found.entry(value.to_string()).or_default();
            }
            "Packed size" | "Ratio" | "Compression" => {}
            "Type" | "Target" | "Size" | "mtime" | "ctime" | "atime" | "Attributes" | "CRC32"
            | "BLAKE2" | "Host OS" => {
                if let Some(name) = &current {
                    found
                        .get_mut(name)
                        .expect("entry")
                        .push(format!("{key}: {value}"));
                }
            }
            _ => {}
        }
    }
    // Service records are archive properties, compared separately. A
    // directory's or link's checksum is that of no data, which RAR and rars
    // write or omit differently; it carries no information.
    found.retain(|_, fields| !fields.iter().any(|field| field == "Type: Service"));
    for fields in found.values_mut() {
        if !fields.iter().any(|field| field == "Type: File") {
            fields.retain(|field| !field.starts_with("CRC32: ") && !field.starts_with("BLAKE2: "));
        }
    }
    Ok(found)
}

const REMOVED: &str = "bin/random.bin";
const RENAMED_FROM: &str = "empty.txt";
const RENAMED_TO: &str = "renamed.txt";

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Keep the source's format, settings and encryption.
    Preserve,
    /// Write RAR 5 at level 3, as rars does without preservation.
    Convert,
    /// Convert, and set the password again on the new builder.
    ConvertWithPassword,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::Preserve => "preserve",
            Mode::Convert => "convert",
            Mode::ConvertWithPassword => "convert, password set again",
        }
    }
}

/// Delete one member and rename another.
fn edit(
    source: &Path,
    output: &Path,
    password: Option<&[u8]>,
    mode: Mode,
    work: &Path,
) -> std::result::Result<(), rars::Error> {
    let options = || ArchiveReadOptions::with_optional_password(password);
    let archive = ArchiveReader::read_path_with_options(source, options())?;
    if mode == Mode::Preserve {
        let issues = archive.rewrite_preservation_issues();
        if !issues.is_empty() {
            return Err(rars::Error::InvalidArgument(Box::leak(
                format!("cannot preserve: {}", issues.join("; ")).into_boxed_str(),
            )));
        }
    }
    let (mut builder, mut payloads) =
        archive.rewrite_builder(&[], options(), mode == Mode::Preserve)?;
    if mode == Mode::ConvertWithPassword {
        builder = builder.password(password.map(<[u8]>::to_vec));
    }
    let removed = builder.entry_id(REMOVED.as_bytes())?;
    payloads.retain(|payload| payload.id != removed);
    builder.remove(REMOVED.as_bytes())?;
    builder.rename(RENAMED_FROM.as_bytes(), RENAMED_TO.as_bytes().to_vec())?;
    let staging = RewriteStaging {
        directory: work.to_path_buf(),
        max_staged_bytes: rars::rewrite_payload_bytes(&payloads)?,
    };
    archive.with_rewrite_payloads(
        &[],
        &payloads,
        options(),
        &staging,
        None,
        &mut builder,
        |builder| builder.write_to_path(output, None),
    )
}

fn expected_after_edit(link: bool) -> Outcome {
    let (mut entries, _) = source::expected(link);
    entries.remove(REMOVED);
    if let Some(entry) = entries.remove(RENAMED_FROM) {
        entries.insert(RENAMED_TO.to_string(), entry);
    }
    Outcome {
        ok: true,
        error: None,
        entries,
    }
}

struct Case {
    id: &'static str,
    source: String,
    path: PathBuf,
    password: Option<&'static str>,
    mode: Mode,
    /// Whether the source holds the symlink, for the expected tree.
    link: bool,
    expectation: &'static str,
    /// Refusing before writing counts as the expected result.
    refusal_expected: bool,
}

pub fn run(tools: &Tools, out: &Path) -> Result<Vec<Row>> {
    let work = fresh_dir(&out.join("rewrite"))?;
    let tree = work.join("tree");
    source::materialize(&tree)?;
    let made = work.join("made");
    fs::create_dir_all(&made)?;
    let plans = write::plans();
    let rars_made = |id: &str| -> Result<(PathBuf, bool)> {
        let plan = plans.iter().find(|plan| plan.id == id).expect("known plan");
        let paths = write::build(plan, &tree, &made)?;
        Ok((paths[0].clone(), write::links(plan)))
    };
    let reference = |name: &str| root().join("corpus/reference").join(name);

    let mut cases = Vec::new();
    for (id, plan, password) in [
        ("edit-rars-rar50", "w-rar50-compressed", None),
        ("edit-rars-rar50-solid", "w-rar50-solid", None),
        (
            "edit-rars-rar50-encrypted",
            "w-rar50-password",
            Some(write::PASSWORD),
        ),
        ("edit-rars-rar29", "w-rar29-compressed", None),
        (
            "edit-rars-rar29-encrypted",
            "w-rar29-password",
            Some(write::PASSWORD),
        ),
    ] {
        let (path, link) = rars_made(plan)?;
        cases.push(Case {
            id,
            source: format!("rars {plan}"),
            path,
            password,
            mode: Mode::Preserve,
            link: link && cfg!(unix),
            expectation: "edited in the source's format; UnRAR reads it; encryption kept",
            refusal_expected: false,
        });
    }
    let preserved = "edited in the source's format; members, times and archive properties kept";
    let password = Some(crate::corpus::REFERENCE_PASSWORD);
    for (id, name, password, mode, expectation, refusal_expected) in [
        (
            "edit-rar723",
            "ref-m3.rar",
            None,
            Mode::Preserve,
            preserved,
            false,
        ),
        (
            "edit-rar723-stored",
            "ref-m0.rar",
            None,
            Mode::Preserve,
            preserved,
            false,
        ),
        (
            "edit-rar723-solid",
            "ref-solid.rar",
            None,
            Mode::Preserve,
            preserved,
            false,
        ),
        (
            "edit-rar723-encrypted",
            "ref-password.rar",
            password,
            Mode::Preserve,
            preserved,
            false,
        ),
        (
            "edit-rar723-encrypted-headers",
            "ref-header-encrypted.rar",
            password,
            Mode::Preserve,
            "edited in the source's format, or refused before writing",
            true,
        ),
        (
            "edit-rar723-blake2",
            "ref-blake2.rar",
            None,
            Mode::Preserve,
            preserved,
            false,
        ),
        (
            "edit-rar723-comment",
            "ref-comment.rar",
            None,
            Mode::Preserve,
            preserved,
            false,
        ),
        (
            "edit-rar723-recovery",
            "ref-recovery.rar",
            None,
            Mode::Preserve,
            preserved,
            false,
        ),
        (
            "edit-rar723-quick-open",
            "ref-quick-open.rar",
            None,
            Mode::Preserve,
            preserved,
            false,
        ),
        (
            "edit-rar723-times",
            "ref-times.rar",
            None,
            Mode::Preserve,
            preserved,
            false,
        ),
        (
            "edit-rar723-dictionary",
            "ref-dict-128k.rar",
            None,
            Mode::Preserve,
            preserved,
            false,
        ),
        (
            "convert-rar723",
            "ref-m3.rar",
            None,
            Mode::Convert,
            "written again as RAR 5; UnRAR reads it",
            false,
        ),
        (
            "convert-rar723-encrypted",
            "ref-password.rar",
            Some(crate::corpus::REFERENCE_PASSWORD),
            Mode::Convert,
            "written again as RAR 5; UnRAR reads it; records whether encryption survives",
            false,
        ),
        (
            "convert-rar723-encrypted-password-set",
            "ref-password.rar",
            Some(crate::corpus::REFERENCE_PASSWORD),
            Mode::ConvertWithPassword,
            "written again as RAR 5 with the password set again; UnRAR needs it",
            false,
        ),
    ] {
        cases.push(Case {
            id,
            source: format!("RAR 7.23 {name}"),
            path: reference(name),
            password,
            mode,
            link: cfg!(unix),
            expectation,
            refusal_expected,
        });
    }

    let mut rows = Vec::new();
    for case in cases {
        let copy = work.join(format!("{}-source.rar", case.id));
        fs::copy(&case.path, &copy)?;
        let before = sha256_file(&copy)?;
        let output = work.join(format!("{}.rar", case.id));
        let started = Instant::now();
        let result = edit(
            &copy,
            &output,
            case.password.map(str::as_bytes),
            case.mode,
            &work,
        );
        let ms = started.elapsed().as_millis();
        let source_unchanged = sha256_file(&copy)? == before;
        let no_output_on_failure = result.is_ok() || !output.exists();
        let refused = result
            .as_ref()
            .is_err_and(|error| describe(error).contains("cannot preserve"));
        let mut verified = None;
        let mut listed_as = None;
        let mut encryption_kept = None;
        let mut members_kept = None;
        let mut member_differences = Vec::new();
        let properties_before = properties(&copy, case.password);
        let properties_after = if result.is_ok() {
            properties(&output, case.password)
        } else {
            BTreeSet::new()
        };
        if result.is_ok()
            && let Some(unrar) = &tools.unrar
        {
            let mut expected = members(unrar, &copy, case.password)?;
            expected.remove(REMOVED);
            if let Some(fields) = expected.remove(RENAMED_FROM) {
                expected.insert(RENAMED_TO.to_string(), fields);
            }
            let found = members(unrar, &output, case.password)?;
            for name in expected.keys().chain(found.keys()).collect::<BTreeSet<_>>() {
                let (before, after) = (expected.get(name), found.get(name));
                if before != after {
                    member_differences.push(format!("{name}: {before:?} -> {after:?}"));
                }
            }
            members_kept = Some(member_differences.is_empty());
            let (outcome, _) = write::extract(unrar, &output, case.password, &work.join("verify"))?;
            verified = Some(compare(&outcome, &expected_after_edit(case.link)).0);
            listed_as = write::listing(unrar, &output, case.password)?.compression;
            if case.password.is_some() {
                let run = unrar.run(
                    &[
                        OsStr::new("t"),
                        OsStr::new("-p-"),
                        OsStr::new("-idq"),
                        output.as_os_str(),
                    ],
                    None,
                )?;
                encryption_kept = Some(!run.ok());
            }
        }
        let outcome = match (&result, refused) {
            (Ok(()), _) => "edited",
            (Err(_), true) => "refused",
            (Err(_), false) => "failed",
        };
        let safe = source_unchanged && no_output_on_failure;
        let properties_kept = case.mode != Mode::Preserve || properties_before == properties_after;
        let pass = safe
            && match outcome {
                "edited" => {
                    verified.as_ref().is_none_or(|v| *v == Verdict::Agree)
                        && (case.mode != Mode::Preserve || members_kept != Some(false))
                        && properties_kept
                }
                "refused" => case.refusal_expected,
                _ => false,
            };
        println!(
            "{:<38} {:<8} {}",
            case.id,
            outcome,
            if pass { "pass" } else { "FAIL" }
        );
        rows.push(Row {
            id: case.id,
            source: case.source,
            mode: case.mode.name(),
            expectation: case.expectation,
            outcome,
            observed: match &result {
                Ok(()) => format!("written, {} bytes", fs::metadata(&output)?.len()),
                Err(error) => describe(error),
            },
            verified_by_unrar: verified,
            encryption_kept,
            members_kept,
            member_differences,
            properties_before,
            properties_after,
            source_unchanged,
            no_output_on_failure,
            pass,
            listed_as,
            ms,
        });
    }

    // Archives rars must refuse to edit rather than lose data from.
    for (id, name, expectation) in [
        (
            "refuse-unknown-extra-record",
            "test_read_format_rar5_unsupported_exfld.rar",
            "refused before writing: an extra record rars cannot carry over",
        ),
        (
            "refuse-sfx-prefix",
            "test_read_format_rar5_sfx.exe",
            "refused before writing: the self-extracting prefix would be lost",
        ),
    ] {
        let copy = work.join(format!("{id}-source.rar"));
        fs::copy(cache_dir().join("libarchive").join(name), &copy)?;
        let before = sha256_file(&copy)?;
        let output = work.join(format!("{id}.rar"));
        let result = edit(&copy, &output, None, Mode::Preserve, &work);
        let source_unchanged = sha256_file(&copy)? == before;
        let refused = result
            .as_ref()
            .is_err_and(|error| describe(error).contains("cannot preserve"));
        let pass = refused && source_unchanged && !output.exists();
        println!(
            "{id:<38} {:<8} {}",
            if refused { "refused" } else { "other" },
            if pass { "pass" } else { "FAIL" }
        );
        rows.push(Row {
            id,
            source: format!("libarchive {name}"),
            mode: Mode::Preserve.name(),
            expectation,
            outcome: if refused {
                "refused"
            } else if result.is_ok() {
                "edited"
            } else {
                "failed"
            },
            observed: match &result {
                Ok(()) => "edited".into(),
                Err(error) => describe(error),
            },
            verified_by_unrar: None,
            encryption_kept: None,
            members_kept: None,
            member_differences: Vec::new(),
            properties_before: properties(&copy, None),
            properties_after: BTreeSet::new(),
            source_unchanged,
            no_output_on_failure: result.is_ok() || !output.exists(),
            pass,
            listed_as: None,
            ms: 0,
        });
    }

    // The source changes between planning and staging.
    let (original, _) = rars_made("w-rar50-compressed")?;
    let copy = work.join("changed-source.rar");
    fs::copy(&original, &copy)?;
    let output = work.join("changed.rar");
    let result = (|| -> std::result::Result<(), rars::Error> {
        let archive = ArchiveReader::read_path(&copy)?;
        let (mut builder, payloads) =
            archive.rewrite_builder(&[], ArchiveReadOptions::new(), true)?;
        let mut bytes = fs::read(&copy)?;
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0xff;
        fs::write(&copy, &bytes)?;
        let staging = RewriteStaging {
            directory: work.clone(),
            max_staged_bytes: rars::rewrite_payload_bytes(&payloads)?,
        };
        archive.with_rewrite_payloads(
            &[],
            &payloads,
            ArchiveReadOptions::new(),
            &staging,
            None,
            &mut builder,
            |builder| builder.write_to_path(&output, None),
        )
    })();
    // The flipped byte lands in compressed data, so any decoding or
    // checksum error is a detection; writing an archive is not.
    let detected = result.is_err();
    let pass = detected && !output.exists();
    println!(
        "{:<38} {:<8} {}",
        "source-changed-during-edit",
        if detected { "detected" } else { "missed" },
        if pass { "pass" } else { "FAIL" }
    );
    rows.push(Row {
        id: "source-changed-during-edit",
        source: "rars w-rar50-compressed, one byte flipped after planning".into(),
        mode: Mode::Preserve.name(),
        expectation: "an error (SourceChanged, ChecksumMismatch or a decoding error) and no output",
        outcome: if result.is_ok() { "edited" } else { "failed" },
        observed: match &result {
            Ok(()) => "wrote an archive from the changed source".into(),
            Err(error) => describe(error),
        },
        verified_by_unrar: None,
        encryption_kept: None,
        members_kept: None,
        member_differences: Vec::new(),
        properties_before: BTreeSet::new(),
        properties_after: BTreeSet::new(),
        source_unchanged: true,
        no_output_on_failure: !output.exists(),
        pass,
        listed_as: None,
        ms: 0,
    });
    Ok(rows)
}
